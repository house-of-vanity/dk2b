//! Real-loader/real-GPU test, isolated from Steam and Dota. Run scripts/vulkan-smoke.ps1.
#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("This probe requires Windows or Linux/X11.");
}
#[cfg(any(windows, target_os = "linux"))]
fn main() {
    unsafe {
        probe::run();
    }
}
#[cfg(any(windows, target_os = "linux"))]
#[path = "probe/hud.rs"]
mod hud;
#[cfg(any(windows, target_os = "linux"))]
mod probe {
    #![allow(unsafe_op_in_unsafe_fn)]
    use ash::vk;
    use dk2b_overlay_wire as wire;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };
    #[cfg(windows)]
    use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};

    #[cfg(windows)]
    unsafe extern "system" fn window_proc(
        hwnd: windows_sys::Win32::Foundation::HWND,
        msg: u32,
        w: usize,
        l: isize,
    ) -> isize {
        if msg == WM_LBUTTONDOWN {
            static CLICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let count = CLICKS.fetch_add(1, Ordering::Relaxed) + 1;
            let title: Vec<u16> = format!(
                "Vulkan HUD test   |   Alt+D: HUD   Alt+I: drag   |   Клики в игре: {count}\0"
            )
            .encode_utf16()
            .collect();
            SetWindowTextW(hwnd, title.as_ptr());
        }
        if msg == WM_CLOSE {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }

    pub unsafe fn run() {
        let manual = std::env::args().any(|a| a == "--interactive");
        #[cfg(target_os = "linux")]
        assert!(
            !manual,
            "Interactive controls on Linux use the dk2b desktop client"
        );
        assert!(
            std::env::var_os("DK2B_VULKAN_ENDPOINT").is_some(),
            "Start with the vulkan-smoke script for your platform"
        );
        let endpoint_path = wire::endpoint_path().expect("test endpoint path");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = wire::Endpoint {
            port: listener.local_addr().unwrap().port(),
            token: "isolated-vulkan-probe".into(),
            version: wire::VERSION,
        };
        std::fs::write(&endpoint_path, serde_json::to_vec(&endpoint).unwrap()).unwrap();
        let visible = Arc::new(AtomicBool::new(manual));
        let green = Arc::new(AtomicBool::new(false));
        let texture_green = green.clone();
        let seen = Arc::new(AtomicBool::new(false));
        let (show, connected) = (visible.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut hud = manual.then(crate::hud::Hud::new);
                let mut texture_version = None;
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                loop {
                    let input: wire::Input = match wire::read(&mut stream) {
                        Ok(i) => i,
                        Err(e) => {
                            eprintln!("probe bridge: {e}");
                            break;
                        }
                    };
                    assert_eq!(input.token, "isolated-vulkan-probe");
                    assert!(input.error.is_none(), "Layer reported {:?}", input.error);
                    connected.store(true, Ordering::SeqCst);
                    if let Some(hud) = &mut hud {
                        let mut frame = hud.frame(
                            &input,
                            show.load(Ordering::Acquire),
                            texture_green.load(Ordering::Acquire),
                        );
                        if texture_version == Some(frame.texture_version) {
                            frame.textures = Arc::default();
                        }
                        texture_version = Some(frame.texture_version);
                        if wire::write(&mut stream, &frame).is_err() {
                            break;
                        }
                        continue;
                    }
                    let mut mesh = egui::Mesh::with_texture(egui::TextureId::Managed(0));
                    mesh.add_colored_rect(
                        egui::Rect::from_min_max(egui::pos2(20., 20.), egui::pos2(100., 100.)),
                        egui::Color32::WHITE,
                    );
                    let green = texture_green.load(Ordering::SeqCst);
                    let frame = wire::Frame {
                        sequence: 1,
                        visible: show.load(Ordering::SeqCst),
                        pixels_per_point: 1.,
                        origin: if green { [90., 0.] } else { [0., 0.] },
                        opacity: 0.5,
                        meshes: Arc::new(vec![(egui::Rect::EVERYTHING, Arc::new(mesh))]),
                        texture_version: if green { 2 } else { 1 },
                        textures: Arc::new(vec![Arc::new(wire::Texture {
                            pos: None,
                            change: None,
                            id: egui::TextureId::Managed(0),
                            size: [1, 1],
                            rgba: if green {
                                vec![0, 255, 0, 255]
                            } else {
                                vec![255, 0, 0, 255]
                            },
                            options: egui::TextureOptions::LINEAR,
                        })]),
                        ..Default::default()
                    };
                    if wire::write(&mut stream, &frame).is_err() {
                        break;
                    }
                }
            }
        });
        #[cfg(windows)]
        let (module, window) = {
            let module = GetModuleHandleW(std::ptr::null());
            let name: Vec<u16> = if manual {
                "Vulkan HUD test   |   Alt+D: HUD   Alt+I: drag\0"
            } else {
                "dk2b Vulkan probe\0"
            }
            .encode_utf16()
            .collect();
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let window = CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                50,
                50,
                if manual { 800 } else { 380 },
                if manual { 520 } else { 300 },
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            (module, window)
        };
        #[cfg(target_os = "linux")]
        let (x11, display, window) = {
            let x = x11_dl::xlib::Xlib::open().unwrap();
            let display = (x.XOpenDisplay)(std::ptr::null());
            assert!(!display.is_null(), "X11 display required (or use xvfb-run)");
            let root = (x.XDefaultRootWindow)(display);
            let window = (x.XCreateSimpleWindow)(display, root, 0, 0, 380, 300, 0, 0, 0);
            (x.XMapWindow)(display, window);
            (x.XSync)(display, 0);
            (x, display, window)
        };
        let entry = ash::Entry::load().unwrap();
        let app = vk::ApplicationInfo::default()
            .application_name(c"dk2b-vulkan-probe")
            .api_version(vk::API_VERSION_1_1);
        let extensions = [
            ash::khr::surface::NAME.as_ptr(),
            #[cfg(windows)]
            ash::khr::win32_surface::NAME.as_ptr(),
            #[cfg(target_os = "linux")]
            ash::khr::xlib_surface::NAME.as_ptr(),
        ];
        let instance = entry
            .create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&app)
                    .enabled_extension_names(&extensions),
                None,
            )
            .unwrap();
        let surface_api = ash::khr::surface::Instance::new(&entry, &instance);
        #[cfg(windows)]
        let surface = ash::khr::win32_surface::Instance::new(&entry, &instance)
            .create_win32_surface(
                &vk::Win32SurfaceCreateInfoKHR::default()
                    .hinstance(module as isize)
                    .hwnd(window as isize),
                None,
            )
            .unwrap();
        #[cfg(target_os = "linux")]
        let surface = ash::khr::xlib_surface::Instance::new(&entry, &instance)
            .create_xlib_surface(
                &vk::XlibSurfaceCreateInfoKHR::default()
                    .dpy(display.cast())
                    .window(window),
                None,
            )
            .unwrap();
        let (physical, family) = instance
            .enumerate_physical_devices()
            .unwrap()
            .into_iter()
            .find_map(|physical| {
                instance
                    .get_physical_device_queue_family_properties(physical)
                    .iter()
                    .enumerate()
                    .find(|(index, p)| {
                        p.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                            && surface_api
                                .get_physical_device_surface_support(
                                    physical,
                                    *index as u32,
                                    surface,
                                )
                                .unwrap()
                    })
                    .map(|(i, _)| (physical, i as u32))
            })
            .unwrap();
        let priorities = [1.];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&priorities)];
        let device = instance
            .create_device(
                physical,
                &vk::DeviceCreateInfo::default()
                    .queue_create_infos(&queues)
                    .enabled_extension_names(&[ash::khr::swapchain::NAME.as_ptr()]),
                None,
            )
            .unwrap();
        let queue = device.get_device_queue(family, 0);
        let swap_api = ash::khr::swapchain::Device::new(&instance, &device);
        let format = surface_api
            .get_physical_device_surface_formats(physical, surface)
            .unwrap()
            .into_iter()
            .find(|f| f.format == vk::Format::B8G8R8A8_UNORM)
            .unwrap();
        let pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .unwrap();
        let command = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .command_buffer_count(1),
            )
            .unwrap()[0];
        let acquired = device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
            .unwrap();
        let rendered = device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
            .unwrap();
        let fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .unwrap();
        for generation in 0..if manual { 1 } else { 2 } {
            let mut red_seen = false;
            let mut green_seen = false;
            let mut final_blue_seen = false;
            let caps = surface_api
                .get_physical_device_surface_capabilities(physical, surface)
                .unwrap();
            let extent = caps.current_extent;
            let usage = vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::COLOR_ATTACHMENT;
            assert!(caps.supported_usage_flags.contains(usage));
            let swap = swap_api
                .create_swapchain(
                    &vk::SwapchainCreateInfoKHR::default()
                        .surface(surface)
                        .min_image_count(caps.min_image_count.max(2))
                        .image_format(format.format)
                        .image_color_space(format.color_space)
                        .image_extent(extent)
                        .image_array_layers(1)
                        .image_usage(usage)
                        .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                        .pre_transform(caps.current_transform)
                        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                        .present_mode(vk::PresentModeKHR::FIFO)
                        .clipped(true),
                    None,
                )
                .unwrap();
            let images = swap_api.get_swapchain_images(swap).unwrap();
            let mut initialized = vec![false; images.len()];
            let bytes = extent.width as u64 * extent.height as u64 * 4;
            let buffer = device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(bytes)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST),
                    None,
                )
                .unwrap();
            let requirements = device.get_buffer_memory_requirements(buffer);
            let memory_properties = instance.get_physical_device_memory_properties(physical);
            let memory_type_index = (0..memory_properties.memory_type_count)
                .find(|&i| {
                    requirements.memory_type_bits & (1 << i) != 0
                        && memory_properties.memory_types[i as usize]
                            .property_flags
                            .contains(
                                vk::MemoryPropertyFlags::HOST_VISIBLE
                                    | vk::MemoryPropertyFlags::HOST_COHERENT,
                            )
                })
                .unwrap();
            let memory = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(memory_type_index),
                    None,
                )
                .unwrap();
            device.bind_buffer_memory(buffer, memory, 0).unwrap();
            #[cfg(windows)]
            let mut held = [false; 2];
            for tick in 0u64.. {
                #[cfg(windows)]
                {
                    let mut message = MSG::default();
                    let mut quit = false;
                    while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if message.message == WM_QUIT {
                            quit = true;
                            break;
                        }
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    if quit {
                        break;
                    }
                    if manual {
                        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                            GetAsyncKeyState, VK_MENU,
                        };
                        let alt =
                            GetForegroundWindow() == window && GetAsyncKeyState(VK_MENU as i32) < 0;
                        for (i, key) in [b'D', b'I'].into_iter().enumerate() {
                            let down = alt && GetAsyncKeyState(i32::from(key)) < 0;
                            if down && !held[i] {
                                if i == 0 {
                                    visible.fetch_xor(true, Ordering::SeqCst);
                                    green.store(false, Ordering::SeqCst);
                                } else {
                                    visible.store(true, Ordering::SeqCst);
                                    green.fetch_xor(true, Ordering::SeqCst);
                                }
                            }
                            held[i] = down;
                        }
                    }
                }
                if !manual {
                    if tick == 90 {
                        break;
                    }
                    visible.store((15..65).contains(&tick), Ordering::SeqCst);
                    green.store(tick >= 40, Ordering::SeqCst);
                }
                let (index, _) = swap_api
                    .acquire_next_image(swap, u64::MAX, acquired, vk::Fence::null())
                    .unwrap();
                let image = images[index as usize];
                let had_frame = initialized[index as usize];
                device
                    .reset_command_buffer(command, vk::CommandBufferResetFlags::empty())
                    .unwrap();
                device
                    .begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
                    .unwrap();
                let range = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1);
                let barrier = |old, new, src, dst| {
                    vk::ImageMemoryBarrier::default()
                        .image(image)
                        .subresource_range(range)
                        .old_layout(old)
                        .new_layout(new)
                        .src_access_mask(src)
                        .dst_access_mask(dst)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                };
                if had_frame && !manual {
                    device.cmd_pipeline_barrier(
                        command,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &[barrier(
                            vk::ImageLayout::PRESENT_SRC_KHR,
                            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                            vk::AccessFlags::empty(),
                            vk::AccessFlags::TRANSFER_READ,
                        )],
                    );
                    device.cmd_copy_image_to_buffer(
                        command,
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        buffer,
                        &[vk::BufferImageCopy::default()
                            .image_subresource(
                                vk::ImageSubresourceLayers::default()
                                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                                    .layer_count(1),
                            )
                            .image_extent(vk::Extent3D {
                                width: extent.width,
                                height: extent.height,
                                depth: 1,
                            })],
                    );
                }
                device.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier(
                        if manual && had_frame {
                            vk::ImageLayout::PRESENT_SRC_KHR
                        } else if had_frame {
                            vk::ImageLayout::TRANSFER_SRC_OPTIMAL
                        } else {
                            vk::ImageLayout::UNDEFINED
                        },
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::AccessFlags::TRANSFER_READ,
                        vk::AccessFlags::TRANSFER_WRITE,
                    )],
                );
                device.cmd_clear_color_image(
                    command,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &vk::ClearColorValue {
                        float32: if manual {
                            [0.09, 0.15, 0.22, 1.]
                        } else {
                            [0., 0., 1., 1.]
                        },
                    },
                    &[range],
                );
                device.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier(
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        vk::ImageLayout::PRESENT_SRC_KHR,
                        vk::AccessFlags::TRANSFER_WRITE,
                        vk::AccessFlags::empty(),
                    )],
                );
                device.end_command_buffer(command).unwrap();
                device.reset_fences(&[fence]).unwrap();
                device
                    .queue_submit(
                        queue,
                        &[vk::SubmitInfo::default()
                            .wait_semaphores(&[acquired])
                            .wait_dst_stage_mask(&[vk::PipelineStageFlags::TRANSFER])
                            .command_buffers(&[command])
                            .signal_semaphores(&[rendered])],
                        fence,
                    )
                    .unwrap();
                device.wait_for_fences(&[fence], true, u64::MAX).unwrap();
                if had_frame && !manual {
                    let ptr = device
                        .map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty())
                        .unwrap() as *const u8;
                    let data = std::slice::from_raw_parts(ptr, bytes as usize);
                    let pixel = |x, y| {
                        &data[((y * extent.width + x) * 4) as usize
                            ..((y * extent.width + x) * 4 + 4) as usize]
                    };
                    let outside = pixel(150, 150);
                    assert!(
                        outside[0] > 240 && outside[1] < 5 && outside[2] < 5,
                        "Game frame damaged: {outside:?}"
                    );
                    let hud = pixel(50, 50);
                    if (25..40).contains(&tick) {
                        assert!(
                            hud[2] > 100 && hud[0] > 100 && hud[1] < 5,
                            "HUD disappeared on frame {tick}: {hud:?}"
                        );
                        red_seen = true;
                    }
                    if (50..65).contains(&tick) {
                        let moved = pixel(140, 50);
                        assert!(
                            moved[1] > 100
                                && moved[0] > 100
                                && moved[2] < 5
                                && hud[0] > 240
                                && hud[1] < 5,
                            "HUD move on frame {tick}: {hud:?} -> {moved:?}"
                        );
                        green_seen = true;
                    }
                    let moved = pixel(140, 50);
                    if tick > 80 && hud[2] < 5 && hud[0] > 240 && moved[1] < 5 && moved[0] > 240 {
                        final_blue_seen = true;
                    }
                    device.unmap_memory(memory);
                }
                swap_api
                    .queue_present(
                        queue,
                        &vk::PresentInfoKHR::default()
                            .wait_semaphores(&[rendered])
                            .swapchains(&[swap])
                            .image_indices(&[index]),
                    )
                    .unwrap();
                device.queue_wait_idle(queue).unwrap();
                initialized[index as usize] = true;
                std::thread::sleep(Duration::from_millis(16));
            }
            device.device_wait_idle().unwrap();
            swap_api.destroy_swapchain(swap, None);
            device.destroy_buffer(buffer, None);
            device.free_memory(memory, None);
            assert!(
                manual || (red_seen && green_seen && final_blue_seen),
                "GPU pixels in generation {generation}: red={red_seen} replacement={green_seen} hidden={final_blue_seen}"
            );
            println!("swapchain generation {generation} completed");
        }
        assert!(
            seen.load(Ordering::SeqCst),
            "Layer did not connect to the bridge"
        );
        println!("Pixels verified; destroying Vulkan resources");
        device.destroy_fence(fence, None);
        device.destroy_semaphore(acquired, None);
        device.destroy_semaphore(rendered, None);
        device.destroy_command_pool(pool, None);
        device.destroy_device(None);
        surface_api.destroy_surface(surface, None);
        instance.destroy_instance(None);
        #[cfg(windows)]
        DestroyWindow(window);
        #[cfg(target_os = "linux")]
        {
            (x11.XDestroyWindow)(display, window);
            (x11.XCloseDisplay)(display);
        }
        let _ = std::fs::remove_file(endpoint_path);
        println!(
            "PASS: loader dispatch, original pixels, alpha blending, enable/disable, swapchain recreation"
        );
    }
}
