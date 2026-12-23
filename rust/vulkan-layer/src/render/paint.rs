use super::{
    Result, err,
    pipeline::{Pipeline, STAGES},
    resources::{Allocator, Buffer, Image},
};
use crate::layer::Device;
use ash::vk;
use dk2b_overlay_wire::{Frame, Meshes, Textures};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

struct Slot {
    geometry: Buffer,
    index_offset: usize,
    meshes: Weak<Meshes>,
    ranges: Vec<(Weak<egui::Mesh>, usize, usize)>,
    staging: Buffer,
    // This submission's fence also covers all earlier uses on the same queue.
    retired: Vec<Image>,
    recorded: Option<[f32; 6]>,
}

impl Slot {
    unsafe fn write_geometry(&mut self, alloc: &Allocator, meshes: &Arc<Meshes>) -> Result<()> {
        let vertices = meshes
            .iter()
            .map(|(_, m)| std::mem::size_of_val(m.vertices.as_slice()))
            .sum::<usize>();
        let indices = meshes
            .iter()
            .map(|(_, m)| std::mem::size_of_val(m.indices.as_slice()))
            .sum::<usize>();
        let previous = self.geometry.handle;
        self.geometry.reserve(
            alloc,
            (vertices + indices).max(4),
            vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::INDEX_BUFFER,
        )?;
        if previous != self.geometry.handle {
            self.ranges.clear();
        }
        self.ranges.resize_with(meshes.len(), Default::default);
        self.index_offset = vertices;
        let (mut vertex, mut index) = (0, vertices);
        for ((_, m), range) in meshes.iter().zip(&mut self.ranges) {
            let v = bytemuck::cast_slice(&m.vertices);
            let i = bytemuck::cast_slice(&m.indices);
            let changed = range.0.as_ptr() != Arc::as_ptr(m);
            if changed || range.1 != vertex {
                self.geometry.write(vertex, v);
            }
            if changed || range.2 != index {
                self.geometry.write(index, i);
            }
            *range = (Arc::downgrade(m), vertex, index);
            vertex += v.len();
            index += i.len();
        }
        self.meshes = Arc::downgrade(meshes);
        Ok(())
    }
}

pub(super) struct Painter {
    // Drop descriptors (including retired ones) before their pool.
    slots: Vec<Slot>,
    images: HashMap<egui::TextureId, Image>,
    textures: Weak<Textures>,
    pipeline: Pipeline,
    alloc: Allocator,
    extent: vk::Extent2D,
    srgb: bool,
}

impl Painter {
    pub unsafe fn new(
        device: &Device,
        pass: vk::RenderPass,
        count: usize,
        extent: vk::Extent2D,
        format: vk::Format,
    ) -> Result<Self> {
        let alloc = Allocator {
            device: Arc::new(device.api.clone()),
            props: device
                .instance
                .get_physical_device_memory_properties(device.physical),
        };
        let slots = (0..count)
            .map(|_| Slot {
                geometry: Buffer::empty(&alloc),
                index_offset: 0,
                meshes: Weak::new(),
                ranges: Vec::new(),
                staging: Buffer::empty(&alloc),
                retired: Vec::new(),
                recorded: None,
            })
            .collect();
        Ok(Self {
            slots,
            images: HashMap::new(),
            textures: Weak::new(),
            pipeline: Pipeline::new(&device.api, pass)?,
            alloc,
            extent,
            srgb: matches!(
                format,
                vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB
            ),
        })
    }

    unsafe fn update_textures(
        &mut self,
        slot: usize,
        cmd: vk::CommandBuffer,
        textures: &Arc<Textures>,
    ) -> Result<()> {
        let s = &mut self.slots[slot];
        let mut bytes = 0;
        for t in textures.iter() {
            if self.images.get(&t.id).is_none_or(|i| i.size != t.size) {
                let image = Image::new(&self.alloc, &self.pipeline, t.size)?;
                if let Some(old) = self.images.insert(t.id, image) {
                    s.retired.push(old);
                }
            }
            let image = &self.images[&t.id];
            if image.source.as_ptr() != Arc::as_ptr(t) {
                bytes += t.upload(&image.source).rgba.len();
            }
        }
        s.retired.extend(
            self.images
                .extract_if(|id, _| !textures.iter().any(|t| t.id == *id))
                .map(|(_, image)| image),
        );
        s.staging
            .reserve(&self.alloc, bytes, vk::BufferUsageFlags::TRANSFER_SRC)?;
        let mut offset = 0;
        for t in textures.iter() {
            let image = self.images.get_mut(&t.id).unwrap();
            if image.source.as_ptr() != Arc::as_ptr(t) {
                offset = image.upload(cmd, &mut s.staging, offset, t);
            }
        }
        self.textures = Arc::downgrade(textures);
        // Old command buffers can reference replaced descriptor sets.
        for slot in &mut self.slots {
            slot.recorded = None;
        }
        Ok(())
    }

    pub unsafe fn record(
        &mut self,
        slot: usize,
        cmd: vk::CommandBuffer,
        pass: vk::RenderPass,
        target: vk::Framebuffer,
        frame: &Frame,
    ) -> Result<()> {
        let push = transform(self.extent, frame, self.srgb);
        let upload = self.textures.as_ptr() != Arc::as_ptr(&frame.textures);
        let s = &mut self.slots[slot];
        s.retired.clear();
        let geometry_changed = s.meshes.as_ptr() != Arc::as_ptr(&frame.meshes);
        if !upload && !geometry_changed && s.recorded == Some(push) {
            return Ok(());
        }
        self.alloc
            .device
            .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
            .map_err(err)?;
        self.alloc
            .device
            .begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default())
            .map_err(err)?;
        if geometry_changed {
            s.write_geometry(&self.alloc, &frame.meshes)?;
        }
        if upload {
            self.update_textures(slot, cmd, &frame.textures)?;
        }
        let api = &self.alloc.device;
        let s = &mut self.slots[slot];
        let p = &self.pipeline;
        api.cmd_begin_render_pass(
            cmd,
            &vk::RenderPassBeginInfo::default()
                .render_pass(pass)
                .framebuffer(target)
                .render_area(vk::Rect2D::default().extent(self.extent)),
            vk::SubpassContents::INLINE,
        );
        let bind = vk::PipelineBindPoint::GRAPHICS;
        api.cmd_bind_pipeline(cmd, bind, p.handle);
        api.cmd_set_viewport(
            cmd,
            0,
            &[vk::Viewport::default()
                .width(self.extent.width as f32)
                .height(self.extent.height as f32)
                .max_depth(1.)],
        );
        api.cmd_push_constants(cmd, p.layout, STAGES, 0, bytemuck::cast_slice(&push));
        api.cmd_bind_vertex_buffers(cmd, 0, &[s.geometry.handle], &[0]);
        api.cmd_bind_index_buffer(
            cmd,
            s.geometry.handle,
            s.index_offset as u64,
            vk::IndexType::UINT32,
        );
        let (mut first, mut base) = (0, 0);
        let mut bound = None;
        for (clip, mesh) in frame.meshes.iter() {
            let count = mesh.indices.len() as u32;
            if count > 0
                && let Some(rect) = scissor(*clip, frame, self.extent)
                && let Some(image) = self.images.get(&mesh.texture_id)
            {
                if bound != Some(image.set) {
                    api.cmd_bind_descriptor_sets(cmd, bind, p.layout, 0, &[image.set], &[]);
                    bound = Some(image.set);
                }
                api.cmd_set_scissor(cmd, 0, &[rect]);
                api.cmd_draw_indexed(cmd, count, 1, first, base, 0);
            }
            first += count;
            base += mesh.vertices.len() as i32;
        }
        api.cmd_end_render_pass(cmd);
        api.end_command_buffer(cmd).map_err(err)?;
        // A copy must execute exactly once, even if the paint data stays the same.
        s.recorded = (!upload).then_some(push);
        Ok(())
    }
}

fn transform(extent: vk::Extent2D, frame: &Frame, srgb: bool) -> [f32; 6] {
    let (x, y) = (2. / extent.width as f32, 2. / extent.height as f32);
    [
        frame.pixels_per_point * x,
        frame.pixels_per_point * y,
        frame.origin[0] * x - 1.,
        frame.origin[1] * y - 1.,
        frame.opacity.clamp(0., 1.),
        u8::from(srgb) as f32,
    ]
}

fn scissor(rect: egui::Rect, frame: &Frame, extent: vk::Extent2D) -> Option<vk::Rect2D> {
    let pixel = |v: f32, origin: f32, max: u32| {
        (v * frame.pixels_per_point + origin)
            .round()
            .clamp(0., max as f32) as i32
    };
    let x = pixel(rect.min.x, frame.origin[0], extent.width);
    let y = pixel(rect.min.y, frame.origin[1], extent.height);
    let w = pixel(rect.max.x, frame.origin[0], extent.width) - x;
    let h = pixel(rect.max.y, frame.origin[1], extent.height) - y;
    (w > 0 && h > 0).then_some(vk::Rect2D {
        offset: vk::Offset2D { x, y },
        extent: vk::Extent2D {
            width: w as u32,
            height: h as u32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shader_and_clipping_use_the_same_pixel_origin_and_zoom() {
        for (width, height) in [(640, 480), (3840, 2160)] {
            let extent = vk::Extent2D { width, height };
            let frame = Frame {
                origin: [40., 20.],
                pixels_per_point: 1.5,
                opacity: 0.6,
                ..Default::default()
            };
            let rect = egui::Rect::from_min_max(egui::pos2(10., -50.), egui::pos2(4096., 24.));
            let clip = scissor(rect, &frame, extent).unwrap();
            assert_eq!(clip.offset, vk::Offset2D { x: 55, y: 0 });
            assert_eq!(
                clip.extent,
                vk::Extent2D {
                    width: width - 55,
                    height: 56
                }
            );
            let [sx, sy, ox, oy, alpha, srgb] = transform(extent, &frame, false);
            assert!(((10. * sx + ox + 1.) * width as f32 / 2. - 55.).abs() < 0.001);
            assert!(((24. * sy + oy + 1.) * height as f32 / 2. - 56.).abs() < 0.001);
            assert_eq!((alpha, srgb), (0.6, 0.));
            assert!(scissor(egui::Rect::NOTHING, &frame, extent).is_none());
            assert_eq!(
                scissor(egui::Rect::EVERYTHING, &frame, extent)
                    .unwrap()
                    .extent,
                extent
            );
        }
    }
}
