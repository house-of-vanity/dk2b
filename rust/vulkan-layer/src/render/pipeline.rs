use super::{Result, err};
use ash::{Device, vk};

const MAX_SETS: u32 = 4096;
pub(super) const STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::ALL_GRAPHICS;

pub(super) struct Pipeline {
    device: Device,
    pub handle: vk::Pipeline,
    pub layout: vk::PipelineLayout,
    pub sets: vk::DescriptorPool,
    pub bindings: vk::DescriptorSetLayout,
}

impl Pipeline {
    pub unsafe fn new(device: &Device, pass: vk::RenderPass) -> Result<Self> {
        let mut p = Self {
            device: device.clone(),
            handle: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            sets: vk::DescriptorPool::null(),
            bindings: vk::DescriptorSetLayout::null(),
        };
        let types = [
            vk::DescriptorType::SAMPLED_IMAGE,
            vk::DescriptorType::SAMPLER,
        ];
        let bindings = std::array::from_fn::<_, 2, _>(|i| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i as u32)
                .descriptor_type(types[i])
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)
        });
        p.bindings = device
            .create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )
            .map_err(err)?;
        let sizes = types.map(|ty| vk::DescriptorPoolSize {
            ty,
            descriptor_count: MAX_SETS,
        });
        p.sets = device
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .max_sets(MAX_SETS)
                    .pool_sizes(&sizes),
                None,
            )
            .map_err(err)?;
        let push = [vk::PushConstantRange::default()
            .stage_flags(STAGES)
            .size(24)];
        p.layout = device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[p.bindings])
                    .push_constant_ranges(&push),
                None,
            )
            .map_err(err)?;

        let code = ash::util::read_spv(&mut std::io::Cursor::new(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/hud.spv"
        ))))
        .map_err(err)?;
        let shader = device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
            .map_err(err)?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .module(shader)
                .name(c"vertex")
                .stage(vk::ShaderStageFlags::VERTEX),
            vk::PipelineShaderStageCreateInfo::default()
                .module(shader)
                .name(c"fragment")
                .stage(vk::ShaderStageFlags::FRAGMENT),
        ];
        let vertex = [vk::VertexInputBindingDescription::default()
            .stride(std::mem::size_of::<egui::epaint::Vertex>() as u32)];
        let attributes = [
            vk::VertexInputAttributeDescription::default()
                .location(0)
                .format(vk::Format::R32G32_SFLOAT),
            vk::VertexInputAttributeDescription::default()
                .location(1)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(8),
            vk::VertexInputAttributeDescription::default()
                .location(2)
                .format(vk::Format::R8G8B8A8_UNORM)
                .offset(16),
        ];
        let input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&vertex)
            .vertex_attribute_descriptions(&attributes);
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default()
            .dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
        let blend = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .src_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_DST_ALPHA)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&color)
            .dynamic_state(&dynamic)
            .layout(p.layout)
            .render_pass(pass);
        let result = device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None);
        device.destroy_shader_module(shader, None);
        p.handle = result.map_err(|(_, e)| err(e))?[0];
        Ok(p)
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline(self.handle, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_pool(self.sets, None);
            self.device
                .destroy_descriptor_set_layout(self.bindings, None);
        }
    }
}
