//! Load/store render pass over the presented image. Never clears the game's color buffer.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::layer::Device;
use ash::vk;
use egui_ash_renderer::{Options, Renderer};

pub struct Swapchain {
    pub extent: vk::Extent2D,
    format: vk::Format,
    disabled: bool,
    gpu: Option<Gpu>,
}
struct Gpu {
    api: ash::Device,
    renderer: Option<Renderer>,
    pass: vk::RenderPass,
    pool: vk::CommandPool,
    views: Vec<vk::ImageView>,
    buffers: Vec<vk::Framebuffer>,
    commands: Vec<vk::CommandBuffer>,
    fences: Vec<vk::Fence>,
    signals: Vec<vk::Semaphore>,
    texture_ids: Vec<egui::TextureId>,
    textures: std::sync::Arc<Vec<dk2b_overlay_wire::Texture>>,
    texture_version: u64,
    slot: usize,
    family: u32,
}
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    format!("Vulkan overlay: {e}")
}

impl Swapchain {
    pub fn pending(extent: vk::Extent2D, format: vk::Format) -> Self {
        Self {
            extent,
            format,
            disabled: false,
            gpu: None,
        }
    }
    pub fn disable(&mut self) {
        self.disabled = true;
    }
    pub unsafe fn draw(
        &mut self,
        d: &Device,
        queue: vk::Queue,
        family: u32,
        swap: vk::SwapchainKHR,
        image: u32,
        present: &vk::PresentInfoKHR<'_>,
    ) -> Result<Option<vk::Semaphore>> {
        crate::bridge::extent([self.extent.width, self.extent.height]);
        let Some(frame) = crate::bridge::frame() else {
            return Ok(None);
        };
        if self.disabled || !frame.visible || frame.meshes.is_empty() {
            return Ok(None);
        }
        if !matches!(
            self.format,
            vk::Format::B8G8R8A8_UNORM
                | vk::Format::B8G8R8A8_SRGB
                | vk::Format::R8G8B8A8_UNORM
                | vk::Format::R8G8B8A8_SRGB
        ) {
            return Err("Unsupported swapchain color format (use SDR)".into());
        }
        // Queue-family ownership remains with the game's presenting graphics family.
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(d, family, swap, self.extent, self.format)?);
        }
        let gpu = self.gpu.as_mut().unwrap();
        if gpu.family != family {
            return Err("Swapchain queue family changed".into());
        }
        let slot = gpu.slot;
        // The renderer rotates its vertex buffers with this slot. A regular
        // frame on a busy GPU can take well over 2 ms before reuse is safe.
        match gpu.api.wait_for_fences(&[gpu.fences[slot]], true, 0) {
            Ok(()) => {}
            Err(vk::Result::TIMEOUT) => return Ok(None),
            Err(e) => return Err(err(e)),
        }
        if frame.texture_version != gpu.texture_version {
            match gpu.api.wait_for_fences(&gpu.fences, true, 0) {
                Ok(()) => {}
                Err(vk::Result::TIMEOUT) => return Ok(None),
                Err(e) => return Err(err(e)),
            }
            let renderer = gpu.renderer.as_mut().unwrap();
            let removed: Vec<_> = gpu
                .texture_ids
                .iter()
                .copied()
                .filter(|id| !frame.textures.iter().any(|t| t.id == *id))
                .collect();
            renderer.free_textures(&removed).map_err(err)?;
            gpu.texture_ids = frame.textures.iter().map(|t| t.id).collect();
            let mut textures = Vec::new();
            for texture in frame.textures.iter() {
                let previous = gpu.textures.iter().find(|t| t.id == texture.id);
                if previous.is_some_and(|p| same_texture(p, texture)) {
                    continue;
                }
                if texture.size[0]
                    .checked_mul(texture.size[1])
                    .and_then(|n| n.checked_mul(4))
                    != Some(texture.rgba.len())
                {
                    return Err("Invalid texture extent".into());
                }
                let colors = texture
                    .rgba
                    .chunks_exact(4)
                    .map(|p| egui::Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
                    .collect();
                let image = egui::ColorImage::new(texture.size, colors);
                textures.push((
                    texture.id,
                    if previous
                        .is_some_and(|p| p.size == texture.size && p.options == texture.options)
                    {
                        egui::epaint::ImageDelta::partial([0, 0], image, texture.options)
                    } else {
                        egui::epaint::ImageDelta::full(image, texture.options)
                    },
                ));
            }
            if !textures.is_empty() {
                renderer
                    .set_textures(queue, gpu.pool, &textures)
                    .map_err(err)?;
            }
            gpu.textures = frame.textures.clone();
            gpu.texture_version = frame.texture_version;
        }
        let framebuffer = *gpu
            .buffers
            .get(image as usize)
            .ok_or("Invalid swapchain image")?;
        let signal = *gpu
            .signals
            .get(image as usize)
            .ok_or("Invalid swapchain semaphore")?;
        let command = gpu.commands[slot];
        gpu.api
            .reset_command_buffer(command, vk::CommandBufferResetFlags::empty())
            .map_err(err)?;
        gpu.api
            .begin_command_buffer(
                command,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(err)?;
        let mut primitives = Vec::new();
        let offset = egui::vec2(frame.origin[0], frame.origin[1]) / frame.pixels_per_point;
        for (clip, mesh) in &frame.meshes {
            let mut mesh = mesh.clone();
            if !mesh.is_valid() {
                return Err("Invalid overlay mesh".into());
            }
            for vertex in &mut mesh.vertices {
                vertex.pos += offset;
                vertex.color = vertex.color.gamma_multiply(frame.opacity.clamp(0., 1.));
            }
            primitives.push(egui::ClippedPrimitive {
                clip_rect: clip.translate(offset),
                primitive: egui::epaint::Primitive::Mesh(mesh),
            });
        }
        gpu.api.cmd_begin_render_pass(
            command,
            &vk::RenderPassBeginInfo::default()
                .render_pass(gpu.pass)
                .framebuffer(framebuffer)
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D::default(),
                    extent: self.extent,
                }),
            vk::SubpassContents::INLINE,
        );
        gpu.renderer
            .as_mut()
            .unwrap()
            .cmd_draw(command, self.extent, frame.pixels_per_point, &primitives)
            .map_err(err)?;
        gpu.api.cmd_end_render_pass(command);
        gpu.api.end_command_buffer(command).map_err(err)?;
        let waits = if present.wait_semaphore_count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(
                present.p_wait_semaphores,
                present.wait_semaphore_count as usize,
            )
        };
        let stages = vec![vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT; waits.len()];
        let commands = [command];
        let signals = [signal];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&commands)
            .signal_semaphores(&signals);
        gpu.api.reset_fences(&[gpu.fences[slot]]).map_err(err)?;
        // From this point forward success must always replace the game's present waits.
        gpu.api
            .queue_submit(queue, &[submit], gpu.fences[slot])
            .map_err(err)?;
        gpu.slot = (slot + 1) % gpu.commands.len();
        Ok(Some(signal))
    }
}
impl Gpu {
    unsafe fn new(
        d: &Device,
        family: u32,
        swap: vk::SwapchainKHR,
        extent: vk::Extent2D,
        format: vk::Format,
    ) -> Result<Self> {
        let mut gpu = Self {
            api: d.api.clone(),
            renderer: None,
            pass: vk::RenderPass::null(),
            pool: vk::CommandPool::null(),
            views: vec![],
            buffers: vec![],
            commands: vec![],
            fences: vec![],
            signals: vec![],
            texture_ids: vec![],
            textures: Default::default(),
            texture_version: u64::MAX,
            slot: 0,
            family,
        };
        let attachment = [vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .final_layout(vk::ImageLayout::PRESENT_SRC_KHR)];
        let colors = [vk::AttachmentReference {
            attachment: 0,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        }];
        let subpasses = [vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&colors)];
        let dependencies = [vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(
                vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            )];
        gpu.pass = gpu
            .api
            .create_render_pass(
                &vk::RenderPassCreateInfo::default()
                    .attachments(&attachment)
                    .subpasses(&subpasses)
                    .dependencies(&dependencies),
                None,
            )
            .map_err(err)?;
        gpu.pool = gpu
            .api
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(err)?;
        let mut count = 0;
        (d.swap_api.get_swapchain_images_khr)(
            d.api.handle(),
            swap,
            &mut count,
            std::ptr::null_mut(),
        )
        .result()
        .map_err(err)?;
        let mut images = vec![vk::Image::null(); count as usize];
        (d.swap_api.get_swapchain_images_khr)(
            d.api.handle(),
            swap,
            &mut count,
            images.as_mut_ptr(),
        )
        .result()
        .map_err(err)?;
        images.truncate(count as usize);
        if images.is_empty() {
            return Err("Empty swapchain".into());
        }
        for image in images {
            let view = gpu
                .api
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .level_count(1)
                                .layer_count(1),
                        ),
                    None,
                )
                .map_err(err)?;
            gpu.views.push(view);
            gpu.buffers.push(
                gpu.api
                    .create_framebuffer(
                        &vk::FramebufferCreateInfo::default()
                            .render_pass(gpu.pass)
                            .attachments(&[view])
                            .width(extent.width)
                            .height(extent.height)
                            .layers(1),
                        None,
                    )
                    .map_err(err)?,
            );
            gpu.fences.push(
                gpu.api
                    .create_fence(
                        &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                        None,
                    )
                    .map_err(err)?,
            );
            // Image-indexed semaphores are not reused until WSI reacquires that image.
            gpu.signals.push(
                gpu.api
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(err)?,
            );
        }
        gpu.commands = gpu
            .api
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(gpu.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(gpu.buffers.len() as u32),
            )
            .map_err(err)?;
        gpu.renderer = Some(
            Renderer::with_default_allocator(
                &d.instance,
                d.physical,
                d.api.clone(),
                gpu.pass,
                Options {
                    in_flight_frames: gpu.commands.len(),
                    srgb_framebuffer: matches!(
                        format,
                        vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB
                    ),
                    ..Default::default()
                },
            )
            .map_err(err)?,
        );
        Ok(gpu)
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            self.renderer.take();
            for fence in self.fences.drain(..) {
                self.api.destroy_fence(fence, None);
            }
            for signal in self.signals.drain(..) {
                self.api.destroy_semaphore(signal, None);
            }
            if self.pool != vk::CommandPool::null() {
                self.api.destroy_command_pool(self.pool, None);
            }
            for buffer in self.buffers.drain(..) {
                self.api.destroy_framebuffer(buffer, None);
            }
            for view in self.views.drain(..) {
                self.api.destroy_image_view(view, None);
            }
            if self.pass != vk::RenderPass::null() {
                self.api.destroy_render_pass(self.pass, None);
            }
        }
    }
}

fn same_texture(a: &dk2b_overlay_wire::Texture, b: &dk2b_overlay_wire::Texture) -> bool {
    a.id == b.id && a.size == b.size && a.options == b.options && a.rgba == b.rgba
}

#[cfg(test)]
mod texture_tests {
    use super::*;
    #[test]
    fn unchanged_artwork_is_reused_while_font_updates_remain_detectable() {
        let old = dk2b_overlay_wire::Texture {
            id: egui::TextureId::Managed(0),
            size: [1, 1],
            rgba: vec![255; 4],
            options: Default::default(),
        };
        assert!(same_texture(&old, &old.clone()));
        let mut changed = old.clone();
        changed.rgba[0] = 0;
        assert!(!same_texture(&old, &changed));
        changed = old.clone();
        changed.options = egui::TextureOptions::NEAREST;
        assert!(!same_texture(&old, &changed));
    }
}
