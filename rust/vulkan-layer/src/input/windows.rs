#![allow(unsafe_op_in_unsafe_fn)]
use egui::{Event, Modifiers, PointerButton, pos2};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    },
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
#[derive(Default)]
struct Hook {
    window: usize,
    original: isize,
    active: bool,
    events: Vec<Event>,
    high: Option<u16>,
}
fn hook() -> &'static Mutex<Hook> {
    static H: OnceLock<Mutex<Hook>> = OnceLock::new();
    H.get_or_init(Default::default)
}
#[derive(Default)]
pub struct Input;
fn relative_message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| {
        let name: Vec<u16> = "dk2b.overlay.input-mode\0".encode_utf16().collect();
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}
fn modifiers() -> Modifiers {
    unsafe {
        let ctrl = GetAsyncKeyState(VK_CONTROL as i32) < 0;
        Modifiers {
            alt: GetAsyncKeyState(VK_MENU as i32) < 0,
            ctrl,
            shift: GetAsyncKeyState(VK_SHIFT as i32) < 0,
            mac_cmd: false,
            command: ctrl,
        }
    }
}
impl Input {
    pub fn poll(&mut self, active: bool) -> Vec<Event> {
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let active = active && pid == std::process::id();
            let mut h = hook().lock().unwrap_or_else(|e| e.into_inner());
            if active && h.window == 0 {
                h.original = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, procedure as *const () as isize);
                h.window = if h.original == 0 { 0 } else { hwnd as usize };
                if h.window != 0 {
                    // A later overlay may chain our WndProc. Keep its code valid for the
                    // process lifetime even if Vulkan instances are destroyed/recreated.
                    let mut module = std::ptr::null_mut();
                    GetModuleHandleExW(
                        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                        procedure as *const () as *const u16,
                        &mut module,
                    );
                }
            }
            let active = active && h.window == hwnd as usize;
            h.active = active;
            if h.window != 0 {
                PostMessageW(h.window as HWND, relative_message(), usize::from(active), 0);
            }
            let mut events = std::mem::take(&mut h.events);
            if active {
                let mut point = POINT::default();
                GetCursorPos(&mut point);
                ScreenToClient(hwnd, &mut point);
                events.push(Event::PointerMoved(pos2(point.x as f32, point.y as f32)));
            } else {
                events.push(Event::PointerGone);
            }
            events.push(Event::WindowFocused(active));
            events
        }
    }
    pub fn release(&mut self) {
        let window = if let Ok(mut h) = hook().lock() {
            h.active = false;
            h.events.clear();
            h.window
        } else {
            0
        };
        if window != 0 {
            unsafe {
                let mut result = 0;
                SendMessageTimeoutW(
                    window as HWND,
                    relative_message(),
                    0,
                    0,
                    SMTO_ABORTIFHUNG,
                    100,
                    &mut result,
                );
                let mut h = hook().lock().unwrap_or_else(|e| e.into_inner());
                if IsWindow(window as HWND) != 0
                    && GetWindowLongPtrW(window as HWND, GWLP_WNDPROC)
                        == procedure as *const () as isize
                {
                    SetWindowLongPtrW(window as HWND, GWLP_WNDPROC, h.original);
                    h.window = 0;
                }
            }
        }
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SDL input APIs run on the game's event thread, never on the bridge worker.
    if message == relative_message() && message != 0 {
        static RELATIVE: Mutex<Option<super::RelativeMouse>> = Mutex::new(None);
        {
            let mut relative = RELATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if relative.is_none() {
                *relative = super::RelativeMouse::open();
            }
            if let Some(relative) = &mut *relative {
                relative.active(w != 0);
            }
        }
        return 0;
    }
    let mut h = hook().lock().unwrap_or_else(|e| e.into_inner());
    let original: WNDPROC = std::mem::transmute(h.original);
    let active = h.active && h.window == hwnd as usize;
    let mods = modifiers();
    let position = pos2((l as u16 as i16) as f32, ((l >> 16) as u16 as i16) as f32);
    let mut consumed = false;
    if active {
        let button = match message {
            WM_LBUTTONDOWN | WM_LBUTTONUP => Some(PointerButton::Primary),
            WM_RBUTTONDOWN | WM_RBUTTONUP => Some(PointerButton::Secondary),
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some(PointerButton::Middle),
            _ => None,
        };
        if let Some(button) = button {
            h.events.push(Event::PointerButton {
                pos: position,
                button,
                pressed: matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN),
                modifiers: mods,
            });
            consumed = true;
        } else {
            match message {
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    h.events.push(Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: if message == WM_MOUSEWHEEL {
                            egui::vec2(0., ((w >> 16) as u16 as i16) as f32 / 120.)
                        } else {
                            egui::vec2(((w >> 16) as u16 as i16) as f32 / 120., 0.)
                        },
                        modifiers: mods,
                    });
                    consumed = true;
                }
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                    if let Some(key) = super::key(w as u32) {
                        h.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed: matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN),
                            repeat: l & (1 << 30) != 0,
                            modifiers: mods,
                        });
                    }
                    // Keep system shortcuts (Alt+I/Alt+D/Alt+Tab) available.
                    consumed = !mods.alt;
                }
                WM_CHAR => {
                    let unit = w as u16;
                    if (0xD800..=0xDBFF).contains(&unit) {
                        h.high = Some(unit);
                    } else {
                        let text = if let Some(high) = h.high.take() {
                            String::from_utf16(&[high, unit]).ok()
                        } else {
                            String::from_utf16(&[unit]).ok()
                        };
                        if let Some(text) = text.filter(|s| s.chars().all(|c| !c.is_control())) {
                            h.events.push(Event::Text(text));
                        }
                    }
                    consumed = true;
                }
                WM_INPUT => {
                    drop(h);
                    return DefWindowProcW(hwnd, message, w, l);
                }
                WM_MOUSEMOVE => consumed = true,
                _ => {}
            }
        }
    }
    if h.events.len() > 512 {
        h.events.clear();
    }
    if message == WM_NCDESTROY {
        h.active = false;
        h.window = 0;
    }
    drop(h);
    if consumed {
        0
    } else {
        CallWindowProcW(original, hwnd, message, w, l)
    }
}
