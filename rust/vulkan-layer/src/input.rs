//! Input adapters are isolated from Vulkan. Passive mode never captures game input.
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Input;
#[cfg(not(windows))]
#[derive(Default)]
pub struct Input;
#[cfg(not(windows))]
impl Input {
    pub fn poll(&mut self, _: Option<&dk2b_overlay_wire::Frame>, _: [u32; 2]) -> Vec<egui::Event> {
        vec![]
    }
    pub fn release(&mut self) {}
}

#[cfg(windows)]
pub(super) struct RelativeMouse {
    _library: libloading::Library,
    get: unsafe extern "C" fn() -> i32,
    set: unsafe extern "C" fn(i32) -> i32,
    saved: Option<i32>,
}
#[cfg(windows)]
impl RelativeMouse {
    pub fn open() -> Option<Self> {
        #[cfg(windows)]
        let names = ["SDL2.dll"];
        #[cfg(not(windows))]
        let names = ["libSDL2-2.0.so.0", "libSDL2.so"];
        for name in names {
            unsafe {
                if let Ok(library) = libloading::os::windows::Library::open_already_loaded(name).map(libloading::Library::from) {
                    let get = *library
                        .get::<unsafe extern "C" fn() -> i32>(b"SDL_GetRelativeMouseMode\0")
                        .ok()?;
                    let set = *library
                        .get::<unsafe extern "C" fn(i32) -> i32>(b"SDL_SetRelativeMouseMode\0")
                        .ok()?;
                    return Some(Self {
                        _library: library,
                        get,
                        set,
                        saved: None,
                    });
                }
            }
        }
        None
    }
    pub fn active(&mut self, active: bool) {
        unsafe {
            if active {
                if self.saved.is_none() {
                    self.saved = Some((self.get)());
                }
                (self.set)(0);
            } else if let Some(mode) = self.saved.take() {
                (self.set)(mode);
            }
        }
    }
}
#[cfg(windows)]
impl Drop for RelativeMouse {
    fn drop(&mut self) {
        self.active(false);
    }
}

#[cfg(windows)]
pub(super) fn key(code: u32) -> Option<egui::Key> {
    use egui::Key;
    Some(match code {
        8 => Key::Backspace,
        9 => Key::Tab,
        13 => Key::Enter,
        27 => Key::Escape,
        32 => Key::Space,
        33 => Key::PageUp,
        34 => Key::PageDown,
        35 => Key::End,
        36 => Key::Home,
        37 => Key::ArrowLeft,
        38 => Key::ArrowUp,
        39 => Key::ArrowRight,
        40 => Key::ArrowDown,
        46 => Key::Delete,
        65 => Key::A,
        67 => Key::C,
        68 => Key::D,
        73 => Key::I,
        86 => Key::V,
        88 => Key::X,
        89 => Key::Y,
        90 => Key::Z,
        _ => return None,
    })
}
