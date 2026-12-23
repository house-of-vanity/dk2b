//! Vulkan loader ABI (vk_layer.h), with downstream dispatch preserved for every unhandled call.
#![allow(unsafe_op_in_unsafe_fn, non_snake_case)]
use crate::render::Swapchain;
use ash::{vk, vk::Handle};
use std::{
    collections::HashMap,
    ffi::{CStr, c_char, c_void},
    sync::{Arc, Mutex, OnceLock},
};

type Gipa = vk::PFN_vkGetInstanceProcAddr;
type Gdpa = vk::PFN_vkGetDeviceProcAddr;
type SetData = unsafe extern "system" fn(vk::Device, *mut c_void) -> vk::Result;

#[repr(C)]
struct InstanceLink {
    next: *mut InstanceLink,
    gipa: Gipa,
    physical_gpa: Option<Gipa>,
}
#[repr(C)]
struct DeviceLink {
    next: *mut DeviceLink,
    gipa: Gipa,
    gdpa: Gdpa,
}
#[repr(C)]
struct Chain {
    ty: vk::StructureType,
    next: *const c_void,
    function: u32,
    data: *mut c_void,
}
#[repr(C)]
pub struct Negotiation {
    ty: u32,
    next: *mut c_void,
    version: u32,
    gipa: Option<Gipa>,
    gdpa: Option<Gdpa>,
    physical_gpa: Option<Gipa>,
}

unsafe fn chain(mut next: *const c_void, ty: vk::StructureType, function: u32) -> *mut Chain {
    while !next.is_null() {
        let base = &*(next as *const vk::BaseInStructure);
        if base.s_type == ty && (*(next as *const Chain)).function == function {
            return next as *mut Chain;
        }
        next = base.p_next.cast();
    }
    std::ptr::null_mut()
}
unsafe fn key<T: Handle>(handle: T) -> usize {
    let raw = handle.as_raw();
    if raw == 0 { 0 } else { *(raw as *const usize) }
}
struct Instance {
    api: ash::Instance,
    gipa: Gipa,
    physical_gpa: Option<Gipa>,
}
pub(crate) struct Device {
    pub api: ash::Device,
    pub instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub swap_api: ash::khr::swapchain::DeviceFn,
    pub set_data: Option<SetData>,
    active: bool,
    queues: HashMap<u64, u32>,
    graphics: Vec<bool>,
    pub swaps: HashMap<u64, Swapchain>,
}
fn instances() -> &'static Mutex<HashMap<usize, Arc<Instance>>> {
    static M: OnceLock<Mutex<HashMap<usize, Arc<Instance>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}
struct DeviceEntry {
    state: Mutex<Device>,
    gdpa: Gdpa,
    allocate: Option<vk::PFN_vkAllocateCommandBuffers>,
    free: vk::PFN_vkFreeCommandBuffers,
    set_data: Option<SetData>,
}
fn devices() -> &'static Mutex<HashMap<usize, Arc<DeviceEntry>>> {
    static M: OnceLock<Mutex<HashMap<usize, Arc<DeviceEntry>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}
unsafe fn instance(handle: vk::Instance) -> Option<Arc<Instance>> {
    instances().lock().ok()?.get(&key(handle)).cloned()
}
unsafe fn device<T: Handle>(handle: T) -> Option<Arc<DeviceEntry>> {
    devices().lock().ok()?.get(&key(handle)).cloned()
}

// Only used by our private ash dispatch table. Application allocations go
// through the loader normally.
unsafe extern "system" fn allocate_overlay_commands(
    handle: vk::Device,
    info: *const vk::CommandBufferAllocateInfo<'_>,
    out: *mut vk::CommandBuffer,
) -> vk::Result {
    let Some(entry) = device(handle) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(initialize) = entry.set_data else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(allocate) = entry.allocate else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let result = allocate(handle, info, out);
    if result != vk::Result::SUCCESS {
        return result;
    }
    for command in std::slice::from_raw_parts(out, (*info).command_buffer_count as usize) {
        let result = initialize(handle, command.as_raw() as *mut _);
        if result != vk::Result::SUCCESS {
            (entry.free)(
                handle,
                (*info).command_pool,
                (*info).command_buffer_count,
                out,
            );
            return result;
        }
    }
    vk::Result::SUCCESS
}

pub(crate) fn ravenswatch() -> bool {
    let Some(exe) = std::env::current_exe().ok() else {
        return false;
    };
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    if stem.eq_ignore_ascii_case("ravenswatch") {
        return true;
    }
    #[cfg(target_os = "linux")]
    if matches!(
        stem.as_ref(),
        "wine64" | "wine64-preloader" | "wine" | "wine-preloader"
    ) {
        return std::env::args_os().take(3).any(|s| {
            s.to_string_lossy()
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("Ravenswatch.exe"))
        });
    }
    false
}

fn target_process() -> bool {
    if ravenswatch() {
        return dk2b_overlay_wire::raven_enabled();
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .is_some_and(|s| {
            s == "dota2"
                || (matches!(s.as_str(), "vkcube" | "dk2b-vulkan-probe")
                    && std::env::var_os("DK2B_VULKAN_TEST").is_some())
        })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    info: *mut Negotiation,
) -> vk::Result {
    if info.is_null() || (*info).version < 2 {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    (*info).version = 2;
    (*info).gipa = Some(vkGetInstanceProcAddr);
    (*info).gdpa = Some(vkGetDeviceProcAddr);
    (*info).physical_gpa = Some(physical_proc);
    vk::Result::SUCCESS
}

unsafe fn intercept(name: *const c_char) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    // Every function pointer has Vulkan's system ABI; erase only its signature.
    macro_rules! address {
        ($f:ident, $t:ty) => {
            Some(std::mem::transmute::<$t, unsafe extern "system" fn()>($f))
        };
    }
    match CStr::from_ptr(name).to_bytes() {
        b"vkGetInstanceProcAddr" => address!(vkGetInstanceProcAddr, Gipa),
        b"vkGetDeviceProcAddr" => address!(vkGetDeviceProcAddr, Gdpa),
        b"vkCreateInstance" => address!(vkCreateInstance, vk::PFN_vkCreateInstance),
        b"vkDestroyInstance" => address!(vkDestroyInstance, vk::PFN_vkDestroyInstance),
        b"vkCreateDevice" => address!(vkCreateDevice, vk::PFN_vkCreateDevice),
        b"vkDestroyDevice" => address!(vkDestroyDevice, vk::PFN_vkDestroyDevice),
        b"vkGetDeviceQueue" => address!(vkGetDeviceQueue, vk::PFN_vkGetDeviceQueue),
        b"vkGetDeviceQueue2" => address!(vkGetDeviceQueue2, vk::PFN_vkGetDeviceQueue2),
        b"vkCreateSwapchainKHR" => address!(vkCreateSwapchainKHR, vk::PFN_vkCreateSwapchainKHR),
        b"vkDestroySwapchainKHR" => address!(vkDestroySwapchainKHR, vk::PFN_vkDestroySwapchainKHR),
        b"vkQueuePresentKHR" => address!(vkQueuePresentKHR, vk::PFN_vkQueuePresentKHR),
        _ => None,
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    handle: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    intercept(name).or_else(|| instance(handle).and_then(|i| (i.gipa)(handle, name)))
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    handle: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if std::env::var_os("DK2B_VULKAN_TRACE").is_some() {
        eprintln!("GDPA {:?}", CStr::from_ptr(name));
    }
    let Some(d) = device(handle) else {
        return None;
    };
    // Unsupported extension commands must stay NULL.
    let downstream = (d.gdpa)(handle, name);
    if downstream.is_some() {
        intercept(name).or(downstream)
    } else {
        None
    }
}
unsafe extern "system" fn physical_proc(
    handle: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    instance(handle).and_then(|i| (i.physical_gpa?)(handle, name))
}

unsafe extern "system" fn vkCreateInstance(
    info: *const vk::InstanceCreateInfo<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Instance,
) -> vk::Result {
    let link = chain(
        (*info).p_next,
        vk::StructureType::LOADER_INSTANCE_CREATE_INFO,
        0,
    );
    if link.is_null() || (*link).data.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let next = &*((*link).data as *const InstanceLink);
    let gipa = next.gipa;
    let physical_gpa = next.physical_gpa;
    let Some(create) = gipa(vk::Instance::null(), c"vkCreateInstance".as_ptr()) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let create: vk::PFN_vkCreateInstance = std::mem::transmute(create);
    (*link).data = next.next.cast();
    let result = create(info, alloc, out);
    if result == vk::Result::SUCCESS {
        let api = ash::Instance::load(
            &ash::StaticFn {
                get_instance_proc_addr: gipa,
            },
            *out,
        );
        instances()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                key(*out),
                Arc::new(Instance {
                    api,
                    gipa,
                    physical_gpa,
                }),
            );
    }
    result
}
unsafe extern "system" fn vkDestroyInstance(
    handle: vk::Instance,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    let i = instances()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key(handle));
    if let Some(i) = i {
        (i.api.fp_v1_0().destroy_instance)(handle, alloc);
    }
}
unsafe extern "system" fn vkCreateDevice(
    physical: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Device,
) -> vk::Result {
    trace("create device");
    let Some(i) = instances()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key(physical))
        .cloned()
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let link = chain(
        (*info).p_next,
        vk::StructureType::LOADER_DEVICE_CREATE_INFO,
        0,
    );
    if link.is_null() || (*link).data.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let next = &*((*link).data as *const DeviceLink);
    let gdpa = next.gdpa;
    let Some(create) = (next.gipa)(i.api.handle(), c"vkCreateDevice".as_ptr()) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let create: vk::PFN_vkCreateDevice = std::mem::transmute(create);
    let data = chain(
        (*info).p_next,
        vk::StructureType::LOADER_DEVICE_CREATE_INFO,
        1,
    );
    let set_data = if data.is_null() || (*data).data.is_null() {
        None
    } else {
        Some(std::mem::transmute::<*mut c_void, SetData>((*data).data))
    };
    (*link).data = next.next.cast();
    let result = create(physical, info, alloc, out);
    trace("downstream device created");
    if result == vk::Result::SUCCESS {
        let api = ash::Device::load_with(
            |name| {
                if name == c"vkAllocateCommandBuffers" {
                    allocate_overlay_commands as vk::PFN_vkAllocateCommandBuffers as *const c_void
                } else {
                    gdpa(*out, name.as_ptr()).map_or(std::ptr::null(), |f| f as *const c_void)
                }
            },
            *out,
        );
        let allocate = gdpa(*out, c"vkAllocateCommandBuffers".as_ptr()).map(|f| {
            std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkAllocateCommandBuffers>(f)
        });
        let free = api.fp_v1_0().free_command_buffers;
        trace("device functions loaded");
        let swap_api = ash::khr::swapchain::DeviceFn::load(|name| {
            gdpa(*out, name.as_ptr()).map_or(std::ptr::null(), |f| f as *const c_void)
        });
        trace("swap functions loaded");
        let graphics = i
            .api
            .get_physical_device_queue_family_properties(physical)
            .iter()
            .map(|p| p.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .collect();
        trace("queue families loaded");
        devices().lock().unwrap_or_else(|e| e.into_inner()).insert(
            key(*out),
            Arc::new(DeviceEntry {
                gdpa,
                allocate,
                free,
                set_data,
                state: Mutex::new(Device {
                    api,
                    instance: i.api.clone(),
                    physical,
                    swap_api,
                    set_data,
                    active: target_process(),
                    queues: HashMap::new(),
                    graphics,
                    swaps: HashMap::new(),
                }),
            }),
        );
        trace("device registered");
    }
    result
}

fn trace(message: &str) {
    if std::env::var_os("DK2B_VULKAN_TRACE").is_some() {
        eprintln!("dk2b layer: {message}");
    }
}
unsafe extern "system" fn vkDestroyDevice(
    handle: vk::Device,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    let d = devices()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key(handle));
    if let Some(d) = d {
        let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
        if !d.swaps.is_empty() {
            let _ = d.api.device_wait_idle();
        }
        d.swaps.clear();
        (d.api.fp_v1_0().destroy_device)(handle, alloc);
        if d.active
            && !devices()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .any(|s| s.state.try_lock().map_or(true, |s| s.active))
        {
            crate::bridge::stop();
        }
    }
}
unsafe extern "system" fn vkGetDeviceQueue(
    handle: vk::Device,
    family: u32,
    index: u32,
    out: *mut vk::Queue,
) {
    trace("get device queue");
    if let Some(d) = device(handle) {
        let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
        (d.api.fp_v1_0().get_device_queue)(handle, family, index, out);
        d.queues.insert((*out).as_raw(), family);
    }
}
unsafe extern "system" fn vkGetDeviceQueue2(
    handle: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    out: *mut vk::Queue,
) {
    if let Some(d) = device(handle) {
        let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
        (d.api.fp_v1_1().get_device_queue2)(handle, info, out);
        d.queues.insert((*out).as_raw(), (*info).queue_family_index);
    }
}
unsafe extern "system" fn vkCreateSwapchainKHR(
    handle: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    trace("create swapchain");
    let Some(d) = device(handle) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut modified = *info;
    let supported = if d.active {
        let gipa =
            instances().lock().unwrap_or_else(|e| e.into_inner())[&key(d.instance.handle())].gipa;
        let function = gipa(
            d.instance.handle(),
            c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR".as_ptr(),
        );
        if let Some(function) = function {
            let function: vk::PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR =
                std::mem::transmute(function);
            let mut caps = vk::SurfaceCapabilitiesKHR::default();
            function(d.physical, (*info).surface, &mut caps) == vk::Result::SUCCESS
                && caps
                    .supported_usage_flags
                    .contains(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        } else {
            false
        }
    } else {
        false
    };
    if supported {
        modified.image_usage |= vk::ImageUsageFlags::COLOR_ATTACHMENT;
    }
    let result = (d.swap_api.create_swapchain_khr)(handle, &modified, alloc, out);
    if std::env::var_os("DK2B_VULKAN_TRACE").is_some() {
        eprintln!(
            "swap active={} supported={supported} callback={} result={result:?}",
            d.active,
            d.set_data.is_some()
        );
    }
    if result == vk::Result::SUCCESS && supported && d.set_data.is_some() {
        d.swaps.insert(
            (*out).as_raw(),
            Swapchain::pending(modified.image_extent, modified.image_format),
        );
        crate::bridge::start();
    }
    result
}
unsafe extern "system" fn vkDestroySwapchainKHR(
    handle: vk::Device,
    swap: vk::SwapchainKHR,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    if let Some(d) = device(handle) {
        let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
        if d.swaps.contains_key(&swap.as_raw()) {
            let _ = d.api.device_wait_idle();
        }
        d.swaps.remove(&swap.as_raw());
        (d.swap_api.destroy_swapchain_khr)(handle, swap, alloc);
    }
}
unsafe extern "system" fn vkQueuePresentKHR(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let Some(d) = device(queue) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let mut d = d.state.lock().unwrap_or_else(|e| e.into_inner());
    // One swapchain is Dota's normal path. Preserve extension pNext and per-swapchain results.
    let mut present = *info;
    let mut signal = vk::Semaphore::null();
    if present.swapchain_count == 1 && !present.p_swapchains.is_null() {
        let swap = *present.p_swapchains;
        if let Some(mut state) = d.swaps.remove(&swap.as_raw()) {
            let family = d.queues.get(&queue.as_raw()).copied();
            if let Some(family) = family.filter(|&f| d.graphics.get(f as usize) == Some(&true)) {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    state.draw(&d, queue, family, swap, *present.p_image_indices, &present)
                }));
                match outcome {
                    Ok(Ok(Some(semaphore))) => {
                        signal = semaphore;
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        state.disable();
                        crate::bridge::error(error);
                    }
                    Err(_) => {
                        state.disable();
                        crate::bridge::error("Vulkan overlay renderer panicked".into());
                    }
                }
            } else {
                crate::bridge::error("Present queue is not a graphics queue".into());
            }
            d.swaps.insert(swap.as_raw(), state);
        }
    }
    if signal != vk::Semaphore::null() {
        present.wait_semaphore_count = 1;
        present.p_wait_semaphores = &signal;
    }
    (d.swap_api.queue_present_khr)(queue, &present)
}
