//! One triangle drawn by the GPU into memory, through the statically linked RADV.

use std::ffi::{CStr, c_char};

use ash::vk;

use crate::report;
use crate::screen::{HEIGHT, WIDTH};

pub const BACKGROUND: u32 = 0xff20_2840;

unsafe extern "system" {
    fn vk_icdGetInstanceProcAddr(instance: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction;
}

fn step(name: &str) {
    report::line(&format!("step {name}"));
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|w| u32::from_ne_bytes(w.try_into().unwrap())).collect()
}

/// The image as 0xAARRGGBB pixels. Nothing is destroyed: the program only draws once.
pub fn triangle() -> Result<Vec<u32>, vk::Result> {
    // SAFETY: a single thread drives Vulkan, every structure outlives the call that reads it,
    // and the mapped buffer is read only after the fence says the GPU has written it.
    unsafe {
        step("instance");
        let entry = ash::Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr: vk_icdGetInstanceProcAddr,
        });
        let application = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
        let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&application), None)?;

        step("physical device");
        let physical = *instance.enumerate_physical_devices()?.first().ok_or(vk::Result::ERROR_INITIALIZATION_FAILED)?;
        let properties = instance.get_physical_device_properties(physical);
        let name = CStr::from_ptr(properties.device_name.as_ptr()).to_string_lossy();
        report::line(&format!("     GPU: {name}"));
        report::notify(&format!("Horizon GPU : {name}"));
        let memory = instance.get_physical_device_memory_properties(physical);
        let family = instance
            .get_physical_device_queue_family_properties(physical)
            .iter()
            .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .ok_or(vk::Result::ERROR_FEATURE_NOT_PRESENT)? as u32;

        step("device");
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
        let device = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues), None)?;
        let queue = device.get_device_queue(family, 0);

        let memory_type = |allowed: u32, wanted: vk::MemoryPropertyFlags| {
            (0..memory.memory_type_count)
                .find(|&i| allowed & (1 << i) != 0 && memory.memory_types[i as usize].property_flags.contains(wanted))
                .ok_or(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)
        };
        let allocate = |needs: vk::MemoryRequirements, wanted| {
            let info = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(memory_type(needs.memory_type_bits, wanted)?);
            device.allocate_memory(&info, None)
        };

        step("image");
        let extent = vk::Extent3D { width: WIDTH as u32, height: HEIGHT as u32, depth: 1 };
        let format = vk::Format::B8G8R8A8_UNORM;
        let image = device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(extent)
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC),
            None,
        )?;
        let needs = device.get_image_memory_requirements(image);
        device.bind_image_memory(image, allocate(needs, vk::MemoryPropertyFlags::DEVICE_LOCAL)?, 0)?;
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let view = device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(range),
            None,
        )?;

        let size = (WIDTH * HEIGHT * 4) as u64;
        let buffer = device.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST), None)?;
        let needs = device.get_buffer_memory_requirements(buffer);
        let buffer_memory = allocate(needs, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT)?;
        device.bind_buffer_memory(buffer, buffer_memory, 0)?;

        step("render pass");
        let attachments = [vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)];
        let colors = [vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL }];
        let subpasses = [vk::SubpassDescription::default().color_attachments(&colors)];
        let after = [vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)];
        let pass = device.create_render_pass(
            &vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpasses).dependencies(&after),
            None,
        )?;
        let views = [view];
        let framebuffer = device.create_framebuffer(
            &vk::FramebufferCreateInfo::default().render_pass(pass).attachments(&views).width(extent.width).height(extent.height).layers(1),
            None,
        )?;

        step("shaders and pipeline");
        let module = |bytes: &[u8]| device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words(bytes)), None);
        let vertex = module(include_bytes!(concat!(env!("OUT_DIR"), "/triangle.vert.spv")))?;
        let fragment = module(include_bytes!(concat!(env!("OUT_DIR"), "/triangle.frag.spv")))?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(vertex).name(c"main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(fragment).name(c"main"),
        ];
        let viewports = [vk::Viewport { x: 0.0, y: 0.0, width: WIDTH as f32, height: HEIGHT as f32, min_depth: 0.0, max_depth: 1.0 }];
        let scissors = [vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: extent.width, height: extent.height } }];
        let blend = [vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA)];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewports(&viewports).scissors(&scissors);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
        let samples = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
        let layout = device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default(), None)?;
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&blending)
            .layout(layout)
            .render_pass(pass);
        let pipeline = device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
            .map_err(|(_, error)| error)?[0];

        step("commands");
        let pool = device.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None)?;
        let commands = device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1))?;
        let command = commands[0];
        device.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())?;
        let [_, red, green, blue] = BACKGROUND.to_be_bytes().map(|byte| f32::from(byte) / 255.0);
        let clear = [vk::ClearValue { color: vk::ClearColorValue { float32: [red, green, blue, 1.0] } }];
        device.cmd_begin_render_pass(
            command,
            &vk::RenderPassBeginInfo::default().render_pass(pass).framebuffer(framebuffer).render_area(scissors[0]).clear_values(&clear),
            vk::SubpassContents::INLINE,
        );
        device.cmd_bind_pipeline(command, vk::PipelineBindPoint::GRAPHICS, pipeline);
        device.cmd_draw(command, 3, 1, 0, 0);
        device.cmd_end_render_pass(command);
        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(extent)];
        device.cmd_copy_image_to_buffer(command, image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, buffer, &region);
        let visible = [vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::HOST_READ)];
        device.cmd_pipeline_barrier(command, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &visible, &[], &[]);
        device.end_command_buffer(command)?;

        step("submit");
        let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
        device.queue_submit(queue, &[vk::SubmitInfo::default().command_buffers(&commands)], fence)?;
        step("wait for the GPU");
        device.wait_for_fences(&[fence], true, 5_000_000_000)?;

        step("read back");
        let mapped = device.map_memory(buffer_memory, 0, size, vk::MemoryMapFlags::empty())?;
        Ok(std::slice::from_raw_parts(mapped.cast::<u32>(), WIDTH * HEIGHT).to_vec())
    }
}
