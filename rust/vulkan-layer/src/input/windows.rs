#![allow(unsafe_op_in_unsafe_fn)]
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2, pos2, vec2};
use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock},
};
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
    rects: Vec<Rect>,
    scale: Vec2,
    hud_buttons: u8,
    game_buttons: u8,
    hud_focus: bool,
    wants_keyboard: bool,
    hud_keys: HashSet<usize>,
    relative_released: bool,
}

impl Hook {
    fn over_hud(&self, pos: Pos2) -> bool {
        self.active && self.rects.iter().any(|r| r.contains(pos))
    }
    fn owns_pointer(&self, pos: Pos2) -> bool {
        self.hud_buttons != 0 || (self.game_buttons == 0 && self.over_hud(pos))
    }
    fn button(&mut self, pos: Pos2, button: PointerButton, down: bool) -> bool {
        let bit = 1 << (button as u8);
        if down {
            let owned = self.owns_pointer(pos);
            self.hud_focus = owned;
            if owned {
                self.hud_buttons |= bit;
            } else {
                self.game_buttons |= bit;
            }
            owned
        } else {
            let owned = self.hud_buttons & bit != 0;
            self.hud_buttons &= !bit;
            self.game_buttons &= !bit;
            owned
        }
    }
}

unsafe fn client_cursor(hwnd: HWND) -> Pos2 {
    let mut point = POINT::default();
    GetCursorPos(&mut point);
    ScreenToClient(hwnd, &mut point);
    pos2(point.x as f32, point.y as f32)
}
fn hook() -> &'static Mutex<Hook> {
    static H: OnceLock<Mutex<Hook>> = OnceLock::new();
    H.get_or_init(Default::default)
}
#[derive(Default)]
pub struct Input {
    pointer: Option<Pos2>,
    focus: bool,
}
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
    pub fn poll(
        &mut self,
        frame: Option<&dk2b_overlay_wire::Frame>,
        extent: [u32; 2],
    ) -> Vec<Event> {
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let frame = frame.filter(|f| f.visible && f.interactive && pid == std::process::id());
            let active = frame.is_some();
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
            h.rects.clear();
            h.wants_keyboard = frame.is_some_and(|f| f.wants_keyboard);
            let cursor = client_cursor(hwnd);
            if let Some(frame) = frame.filter(|_| active) {
                let mut client = RECT::default();
                if GetClientRect(hwnd, &mut client) != 0
                    && client.right > 0
                    && client.bottom > 0
                    && extent.iter().all(|n| *n > 0)
                {
                    h.scale = vec2(
                        extent[0] as f32 / client.right as f32,
                        extent[1] as f32 / client.bottom as f32,
                    );
                    h.rects
                        .push(Rect::from_min_size(frame.origin.into(), frame.size.into()));
                    h.rects.extend_from_slice(&frame.popup_rects);
                }
            } else {
                h.hud_focus = false;
                h.hud_buttons = 0;
                h.game_buttons = 0;
                h.hud_keys.clear();
                h.high = None;
            }
            let pos = (cursor.to_vec2() * h.scale).to_pos2();
            // A release outside the client can go to another HWND. Finish that drag
            // without taking Win32 capture away from the game.
            if active
                && (h.hud_buttons != 0 || h.game_buttons != 0)
                && !Rect::from_min_size(Pos2::ZERO, vec2(extent[0] as f32, extent[1] as f32))
                    .contains(pos)
            {
                for (button, vk) in [
                    (PointerButton::Primary, VK_LBUTTON),
                    (PointerButton::Secondary, VK_RBUTTON),
                    (PointerButton::Middle, VK_MBUTTON),
                    (PointerButton::Extra1, VK_XBUTTON1),
                    (PointerButton::Extra2, VK_XBUTTON2),
                ] {
                    if GetAsyncKeyState(vk as i32) >= 0 && h.button(pos, button, false) {
                        h.events.push(Event::PointerButton {
                            pos,
                            button,
                            pressed: false,
                            modifiers: modifiers(),
                        });
                    }
                }
            }
            let over = active && h.owns_pointer(pos);
            if h.relative_released != over && h.window != 0 {
                PostMessageW(h.window as HWND, relative_message(), usize::from(over), 0);
                h.relative_released = over;
            }
            let mut events = std::mem::take(&mut h.events);
            let pointer = over.then_some(pos);
            if pointer != self.pointer || !events.is_empty() {
                events.push(pointer.map_or(Event::PointerGone, Event::PointerMoved));
                self.pointer = pointer;
            }
            if self.focus != h.hud_focus || !events.is_empty() {
                events.push(Event::WindowFocused(h.hud_focus));
                self.focus = h.hud_focus;
            }
            events
        }
    }
    pub fn release(&mut self) {
        *self = Self::default();
        let window = if let Ok(mut h) = hook().lock() {
            h.active = false;
            h.relative_released = false;
            h.hud_buttons = 0;
            h.game_buttons = 0;
            h.hud_focus = false;
            h.hud_keys.clear();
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
    if !active && message != WM_NCDESTROY {
        drop(h);
        return CallWindowProcW(original, hwnd, message, w, l);
    }
    let mods = modifiers();
    let mut point = POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    };
    if matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        ScreenToClient(hwnd, &mut point);
    }
    let position = (vec2(point.x as f32, point.y as f32) * h.scale).to_pos2();
    let mut consumed = false;
    if active {
        let button = match message {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP => Some(PointerButton::Primary),
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_RBUTTONUP => Some(PointerButton::Secondary),
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK | WM_MBUTTONUP => Some(PointerButton::Middle),
            WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP => Some(if w >> 16 == 1 {
                PointerButton::Extra1
            } else {
                PointerButton::Extra2
            }),
            _ => None,
        };
        if let Some(button) = button {
            let pressed = !matches!(
                message,
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP
            );
            consumed = h.button(position, button, pressed);
            if consumed {
                h.events.push(Event::PointerButton {
                    pos: position,
                    button,
                    pressed,
                    modifiers: mods,
                });
            }
        } else {
            match message {
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL if h.owns_pointer(position) => {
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
                    let pressed = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
                    let repeat = l & (1 << 30) != 0;
                    consumed = if !pressed {
                        h.hud_keys.remove(&w)
                    } else if repeat {
                        h.hud_keys.contains(&w)
                    } else if h.hud_focus && h.wants_keyboard && !mods.alt {
                        h.hud_keys.insert(w);
                        true
                    } else {
                        false
                    };
                    if consumed && let Some(key) = super::key(w as u32) {
                        h.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed: matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN),
                            repeat: l & (1 << 30) != 0,
                            modifiers: mods,
                        });
                    }
                    // Keep system shortcuts (Alt+I/Alt+D/Alt+Tab) available.
                }
                WM_CHAR if h.hud_focus && h.wants_keyboard && !mods.alt => {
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
                    use windows_sys::Win32::UI::Input::{
                        GetRawInputData, RAWINPUTHEADER, RID_HEADER, RIM_TYPEKEYBOARD,
                        RIM_TYPEMOUSE,
                    };
                    let mut header = RAWINPUTHEADER::default();
                    let len = std::mem::size_of::<RAWINPUTHEADER>() as u32;
                    let mut bytes = len;
                    if GetRawInputData(
                        l as _,
                        RID_HEADER,
                        (&raw mut header).cast(),
                        &mut bytes,
                        len,
                    ) == len
                    {
                        let pointer = (client_cursor(hwnd).to_vec2() * h.scale).to_pos2();
                        if (header.dwType == RIM_TYPEMOUSE && h.owns_pointer(pointer))
                            || (header.dwType == RIM_TYPEKEYBOARD
                                && h.hud_focus
                                && h.wants_keyboard
                                && !mods.alt)
                        {
                            drop(h);
                            return DefWindowProcW(hwnd, message, w, l);
                        }
                    }
                }
                WM_MOUSEMOVE => consumed = h.owns_pointer(position),
                WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED => {
                    h.hud_focus = false;
                    h.hud_buttons = 0;
                    h.game_buttons = 0;
                    h.hud_keys.clear();
                    h.events.push(Event::WindowFocused(false));
                }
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
        isize::from(matches!(
            message,
            WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK
        ))
    } else {
        CallWindowProcW(original, hwnd, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_belong_to_the_window_where_the_press_started() {
        let inside = pos2(20., 20.);
        let outside = pos2(200., 20.);
        let mut h = Hook {
            active: true,
            rects: vec![Rect::from_min_size(Pos2::ZERO, vec2(100., 60.))],
            ..Default::default()
        };
        assert!(h.button(inside, PointerButton::Primary, true));
        assert!(h.owns_pointer(outside));
        assert!(h.button(outside, PointerButton::Primary, false));
        assert!(!h.owns_pointer(outside));
        assert!(!h.button(outside, PointerButton::Secondary, true));
        assert!(!h.hud_focus);
        assert!(!h.owns_pointer(inside));
        assert!(!h.button(inside, PointerButton::Secondary, false));
        assert!(h.owns_pointer(inside));
        assert!(h.button(inside, PointerButton::Primary, true));
        assert!(h.button(inside, PointerButton::Primary, false));
        h.active = false;
        assert!(!h.owns_pointer(inside));
    }
}
