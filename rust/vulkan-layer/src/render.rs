//! Load/store render pass over the presented image. Never clears the game's color buffer.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::layer::Device;
use ash::vk;
mod paint;
mod pipeline;
mod resources;
use paint::Painter;

pub struct Swapchain {
    pub extent: vk::Extent2D,
    format: vk::Format,
    disabled: bool,
    gpu: Option<Gpu>,
}
struct Gpu {
    api: ash::Device,
    renderer: Option<Painter>,
    pass: vk::RenderPass,
    pool: vk::CommandPool,
    views: Vec<vk::ImageView>,
    buffers: Vec<vk::Framebuffer>,
    commands: Vec<vk::CommandBuffer>,
    fences: Vec<vk::Fence>,
    signals: Vec<vk::Semaphore>,
    queue: vk::Queue,
    stages: Vec<vk::PipelineStageFlags>,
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
        let Some(frame) = crate::bridge::current_frame([self.extent.width, self.extent.height])
        else {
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
            self.gpu = Some(Gpu::new(d, family, queue, swap, self.extent, self.format)?);
        }
        let gpu = self.gpu.as_mut().unwrap();
        if gpu.family != family {
            return Err("Swapchain queue family changed".into());
        }
        // Keep texture dependencies ordered on a single graphics queue.
        if queue != gpu.queue {
            return Ok(None);
        }
        let slot = image as usize;
        let fence = *gpu.fences.get(slot).ok_or("Invalid swapchain image")?;
        if !gpu.api.get_fence_status(fence).map_err(err)? {
            return Ok(None);
        }
        let signal = gpu.signals[slot];
        let command = gpu.commands[slot];
        gpu.renderer.as_mut().unwrap().record(
            slot,
            command,
            gpu.pass,
            gpu.buffers[slot],
            &frame,
        )?;
        let waits = if present.wait_semaphore_count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(
                present.p_wait_semaphores,
                present.wait_semaphore_count as usize,
            )
        };
        gpu.stages
            .resize(waits.len(), vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT);
        let commands = [command];
        let signals = [signal];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(waits)
            .wait_dst_stage_mask(&gpu.stages)
            .command_buffers(&commands)
            .signal_semaphores(&signals);
        gpu.api.reset_fences(&[gpu.fences[slot]]).map_err(err)?;
        // From this point forward success must always replace the game's present waits.
        gpu.api
            .queue_submit(queue, &[submit], gpu.fences[slot])
            .map_err(err)?;
        Ok(Some(signal))
    }
}
impl Gpu {
    unsafe fn new(
        d: &Device,
        family: u32,
        queue: vk::Queue,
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
            queue,
            stages: Vec::new(),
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
        gpu.renderer = Some(Painter::new(
            d,
            gpu.pass,
            gpu.commands.len(),
            extent,
            format,
        )?);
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
