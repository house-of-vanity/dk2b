use super::{Result, err, pipeline::Pipeline};
use ash::{Device, vk};
use dk2b_overlay_wire::Texture;
use std::sync::{Arc, Weak};

pub(super) struct Allocator {
    pub device: Arc<Device>,
    pub props: vk::PhysicalDeviceMemoryProperties,
}

impl Allocator {
    unsafe fn allocate(
        &self,
        req: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory> {
        let index = (0..self.props.memory_type_count)
            .find(|&i| {
                req.memory_type_bits & (1 << i) != 0
                    && self.props.memory_types[i as usize]
                        .property_flags
                        .contains(flags)
            })
            .ok_or("Unsupported HUD memory type")?;
        self.device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index),
                None,
            )
            .map_err(err)
    }
}

/// Each swapchain image owns its mappings. The CPU writes only after the
/// corresponding submission fence signals. Coherent memory requires no flush.
pub(super) struct Buffer {
    api: Arc<Device>,
    pub handle: vk::Buffer,
    memory: vk::DeviceMemory,
    ptr: *mut u8,
    capacity: usize,
}

// Access is serialized by DeviceEntry::state even if the present thread changes.
unsafe impl Send for Buffer {}

impl Buffer {
    pub fn empty(alloc: &Allocator) -> Self {
        Self {
            api: alloc.device.clone(),
            handle: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            ptr: std::ptr::null_mut(),
            capacity: 0,
        }
    }

    pub unsafe fn reserve(
        &mut self,
        alloc: &Allocator,
        bytes: usize,
        usage: vk::BufferUsageFlags,
    ) -> Result<()> {
        if self.capacity >= bytes {
            return Ok(());
        }
        let mut next = Self::empty(alloc);
        next.capacity = bytes.max(4096).next_power_of_two();
        next.handle = self
            .api
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(next.capacity as u64)
                    .usage(usage),
                None,
            )
            .map_err(err)?;
        next.memory = alloc.allocate(
            self.api.get_buffer_memory_requirements(next.handle),
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        self.api
            .bind_buffer_memory(next.handle, next.memory, 0)
            .map_err(err)?;
        next.ptr = self
            .api
            .map_memory(next.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
            .map_err(err)?
            .cast();
        *self = next;
        Ok(())
    }

    pub fn write(&mut self, offset: usize, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        assert!(offset <= self.capacity && data.len() <= self.capacity - offset);
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), self.ptr.add(offset), data.len());
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            if !self.ptr.is_null() {
                self.api.unmap_memory(self.memory);
            }
            self.api.destroy_buffer(self.handle, None);
            self.api.free_memory(self.memory, None);
        }
    }
}

pub(super) struct Image {
    api: Arc<Device>,
    pool: vk::DescriptorPool,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    sampler: vk::Sampler,
    pub set: vk::DescriptorSet,
    pub size: [usize; 2],
    pub source: Weak<Texture>,
}

const FORMAT: vk::Format = vk::Format::R8G8B8A8_SRGB;
fn range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}
fn extent([w, h]: [usize; 2]) -> vk::Extent3D {
    vk::Extent3D {
        width: w as u32,
        height: h as u32,
        depth: 1,
    }
}

impl Image {
    pub unsafe fn new(alloc: &Allocator, pipeline: &Pipeline, size: [usize; 2]) -> Result<Self> {
        let api = &alloc.device;
        let mut img = Self {
            api: api.clone(),
            pool: pipeline.sets,
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            sampler: vk::Sampler::null(),
            set: vk::DescriptorSet::null(),
            size,
            source: Weak::new(),
        };
        img.image = api
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(FORMAT)
                    .extent(extent(size))
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED),
                None,
            )
            .map_err(err)?;
        img.memory = alloc.allocate(
            api.get_image_memory_requirements(img.image),
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        api.bind_image_memory(img.image, img.memory, 0)
            .map_err(err)?;
        img.view = api
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(img.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(FORMAT)
                    .subresource_range(range()),
                None,
            )
            .map_err(err)?;
        img.sampler = api
            .create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
            .map_err(err)?;
        img.set = api
            .allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(img.pool)
                    .set_layouts(&[pipeline.bindings]),
            )
            .map_err(err)?[0];
        let info = [vk::DescriptorImageInfo::default()
            .sampler(img.sampler)
            .image_view(img.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(img.set)
            .image_info(&info);
        api.update_descriptor_sets(
            &[
                write
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE),
                write
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLER),
            ],
            &[],
        );
        Ok(img)
    }

    /// The game's graphics queue orders the previous sampling, this copy and
    /// subsequent sampling. No separate submission or CPU wait is needed.
    pub unsafe fn upload(
        &mut self,
        cmd: vk::CommandBuffer,
        staging: &mut Buffer,
        offset: usize,
        texture: &Arc<Texture>,
    ) -> usize {
        use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};
        let data = texture.upload(&self.source);
        staging.write(offset, &data.rgba);
        let fresh = self.source.ptr_eq(&Weak::new());
        let barrier = vk::ImageMemoryBarrier::default()
            .image(self.image)
            .subresource_range(range())
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let read = Layout::SHADER_READ_ONLY_OPTIMAL;
        let write = Layout::TRANSFER_DST_OPTIMAL;
        self.api.cmd_pipeline_barrier(
            cmd,
            if fresh {
                Stage::TOP_OF_PIPE
            } else {
                Stage::FRAGMENT_SHADER
            },
            Stage::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier
                .old_layout(if fresh { Layout::UNDEFINED } else { read })
                .new_layout(write)
                .src_access_mask(if fresh {
                    Access::empty()
                } else {
                    Access::SHADER_READ
                })
                .dst_access_mask(Access::TRANSFER_WRITE)],
        );
        let [x, y] = data.pos.unwrap_or_default();
        let region = vk::BufferImageCopy::default()
            .buffer_offset(offset as u64)
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_offset(vk::Offset3D {
                x: x as i32,
                y: y as i32,
                z: 0,
            })
            .image_extent(extent(data.size));
        self.api
            .cmd_copy_buffer_to_image(cmd, staging.handle, self.image, write, &[region]);
        self.api.cmd_pipeline_barrier(
            cmd,
            Stage::TRANSFER,
            Stage::FRAGMENT_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier
                .old_layout(write)
                .new_layout(read)
                .src_access_mask(Access::TRANSFER_WRITE)
                .dst_access_mask(Access::SHADER_READ)],
        );
        self.source = Arc::downgrade(texture);
        offset + data.rgba.len()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            if self.set != vk::DescriptorSet::null() {
                let _ = self.api.free_descriptor_sets(self.pool, &[self.set]);
            }
            self.api.destroy_sampler(self.sampler, None);
            self.api.destroy_image_view(self.view, None);
            self.api.destroy_image(self.image, None);
            self.api.free_memory(self.memory, None);
        }
    }
}
