use super::toasts::Toasts;
use eframe::egui;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::{
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shortcut {
    Overlay,
    Mouse,
}

impl Shortcut {
    const ALL: [Self; 2] = [Self::Overlay, Self::Mouse];

    fn binding(self) -> HotKey {
        let key = match self {
            Self::Overlay => Code::KeyD,
            Self::Mouse => Code::KeyI,
        };
        let binding = HotKey::new(Some(Modifiers::ALT), key);
        // RegisterHotKey reserves 0x0000..=0xBFFF for application IDs.
        #[cfg(windows)]
        let binding = HotKey {
            id: self as u32 + 1,
            ..binding
        };
        binding
    }

    pub(super) fn apply(self, overlay: &mut bool, interactive: &mut bool) {
        match self {
            Self::Overlay => *overlay = !*overlay,
            Self::Mouse => {
                *overlay = true;
                *interactive = !*interactive;
            }
        }
    }
}

pub(super) struct Global {
    manager: Option<GlobalHotKeyManager>,
    bindings: [HotKey; 2],
    events: Receiver<Event>,
    registered: [bool; 2],
    stop_retry: Option<mpsc::Sender<()>>,
}

enum Event {
    Pressed(Shortcut),
    Retry,
}

fn wake(ctx: &egui::Context) {
    ctx.request_repaint_of(egui::ViewportId::ROOT);
    #[cfg(windows)]
    crate::native_overlay::root_wake::wake();
}

impl Global {
    pub(super) fn new(ctx: &egui::Context, toasts: &mut Toasts) -> Self {
        Self::with_bindings(ctx, toasts, Shortcut::ALL.map(Shortcut::binding))
    }

    fn with_bindings(ctx: &egui::Context, toasts: &mut Toasts, bindings: [HotKey; 2]) -> Self {
        let (send, events) = mpsc::channel();
        let key_send = send.clone();
        let key_ctx = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed
                && let Some(key) = Shortcut::ALL
                    .into_iter()
                    .find(|k| bindings[*k as usize].id() == event.id)
                && key_send.send(Event::Pressed(key)).is_ok()
            {
                wake(&key_ctx);
            }
        }));
        let mut global = Self {
            manager: None,
            bindings,
            events,
            registered: [false; 2],
            stop_retry: None,
        };
        global.register_missing(Some(toasts));
        if global.registered.contains(&false) {
            // A tray-only root need not paint again on its own. Wake it for retries;
            // the OS manager itself stays on the thread that created its window.
            let (stop, stopped) = mpsc::channel();
            global.stop_retry = Some(stop);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                while stopped.recv_timeout(Duration::from_secs(2))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    if send.send(Event::Retry).is_err() {
                        break;
                    }
                    wake(&ctx);
                }
            });
        }
        global
    }

    fn register_missing(&mut self, mut warnings: Option<&mut Toasts>) {
        if self.manager.is_none() {
            match GlobalHotKeyManager::new() {
                Ok(manager) => self.manager = Some(manager),
                Err(error) => {
                    if let Some(toasts) = warnings {
                        toasts.warning(format!("Global hotkeys unavailable: {error}"));
                    }
                    return;
                }
            }
        }
        for (registered, key) in self.registered.iter_mut().zip(Shortcut::ALL) {
            if !*registered {
                match self
                    .manager
                    .as_ref()
                    .unwrap()
                    .register(self.bindings[key as usize])
                {
                    Ok(()) => *registered = true,
                    Err(error) => {
                        if let Some(toasts) = warnings.as_deref_mut() {
                            let name = match key {
                                Shortcut::Overlay => "Alt+D",
                                Shortcut::Mouse => "Alt+I",
                            };
                            toasts.warning(format!("{name} unavailable: {error}"));
                        }
                    }
                }
            }
        }
        if !self.registered.contains(&false) {
            self.stop_retry = None;
        }
    }

    pub(super) fn dispatch(&mut self, overlay: &mut bool, interactive: &mut bool) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Pressed(key) => key.apply(overlay, interactive),
                Event::Retry => self.register_missing(None),
            }
        }
    }
}

// Preview windows use focused input; they must not reserve the game's global bindings.
// A failed global registration also leaves the focused shortcut available.
pub(super) fn focused(
    ctx: &egui::Context,
    global: Option<&Global>,
    overlay: &mut bool,
    interactive: &mut bool,
) {
    if global.is_some_and(|g| g.registered == [true; 2]) {
        return;
    }
    ctx.input_mut(|input| {
        if !input.focused {
            return;
        }
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if *modifiers != egui::Modifiers::ALT {
                return true;
            }
            let shortcut = match physical_key.unwrap_or(*key) {
                egui::Key::D => Shortcut::Overlay,
                egui::Key::I => Shortcut::Mouse,
                _ => return true,
            };
            if global.is_some_and(|g| g.registered[shortcut as usize]) {
                return true;
            }
            if !repeat {
                shortcut.apply(overlay, interactive);
            }
            false
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_preview_and_native_shortcuts_only_toggle_once() {
        let ctx = egui::Context::default();
        let (send, events) = mpsc::channel();
        let mut global = Global {
            manager: None,
            bindings: Shortcut::ALL.map(Shortcut::binding),
            events,
            registered: [true, false],
            stop_retry: None,
        };
        let mut overlay = false;
        let mut mouse = false;
        let press = |physical, include_repeat| {
            let key = |pressed, repeat| egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(physical),
                pressed,
                modifiers: egui::Modifiers::ALT,
                repeat,
            };
            let mut events = vec![key(true, false)];
            if include_repeat {
                events.push(key(true, true));
            }
            events.push(key(false, false));
            events
        };
        let mut frame = |global: Option<&mut Global>, focus: bool, events: Vec<egui::Event>| {
            let mut global = global;
            let _ = ctx.run(
                egui::RawInput {
                    focused: focus,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    if let Some(global) = global.as_deref_mut() {
                        global.dispatch(&mut overlay, &mut mouse);
                    }
                    focused(ctx, global.as_deref(), &mut overlay, &mut mouse);
                },
            );
            (overlay, mouse)
        };
        assert_eq!(frame(None, true, press(egui::Key::D, true)), (true, false));
        assert_eq!(
            frame(None, false, press(egui::Key::I, false)),
            (true, false)
        );
        send.send(Event::Pressed(Shortcut::Overlay)).unwrap();
        assert_eq!(
            frame(Some(&mut global), true, press(egui::Key::D, false)),
            (false, false)
        );
        assert_eq!(
            frame(Some(&mut global), true, press(egui::Key::I, false)),
            (true, true)
        );
        send.send(Event::Pressed(Shortcut::Mouse)).unwrap();
        assert_eq!(frame(Some(&mut global), false, vec![]), (true, false));
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)] // Send WM_HOTKEY only to the helper window on this test's own thread.
    fn windows_recovers_a_conflicting_binding_and_dispatches_both_native_messages() {
        use windows_sys::Win32::{
            Foundation::{HWND, LPARAM},
            System::Threading::GetCurrentThreadId,
            UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, SendMessageW, WM_HOTKEY},
        };
        unsafe extern "system" fn find_helper(hwnd: HWND, data: LPARAM) -> i32 {
            let mut class = [0; 64];
            let len = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
            if class[..len as usize]
                .iter()
                .copied()
                .eq("global_hotkey_app".encode_utf16())
            {
                unsafe {
                    *(data as *mut HWND) = hwnd;
                }
                return 0;
            }
            1
        }

        // Keep the user's actual Alt+D / Alt+I available while exercising RegisterHotKey.
        let bindings = [Code::F20, Code::F21].map(|key| {
            HotKey::new(
                Some(Modifiers::ALT | Modifiers::CONTROL | Modifiers::SHIFT),
                key,
            )
        });
        let bindings = std::array::from_fn(|i| HotKey {
            id: Shortcut::ALL[i].binding().id(),
            ..bindings[i]
        });
        assert!(bindings.iter().all(|key| key.id() <= 0xbfff));
        let blocker = GlobalHotKeyManager::new().unwrap();
        blocker.register(bindings[1]).unwrap();
        let mut global =
            Global::with_bindings(&egui::Context::default(), &mut Toasts::default(), bindings);
        assert_eq!(global.registered, [true, false]);
        drop(blocker);
        assert!(matches!(
            global.events.recv_timeout(Duration::from_secs(8)),
            Ok(Event::Retry)
        ));
        global.register_missing(None);
        assert_eq!(global.registered, [true, true]);
        assert!(global.stop_retry.is_none());
        let mut hwnd: HWND = std::ptr::null_mut();
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(find_helper),
                (&mut hwnd as *mut HWND) as LPARAM,
            );
        }
        assert!(!hwnd.is_null());
        let (mut overlay, mut mouse) = (false, false);
        for (i, state) in [
            (0, (true, false)),
            (1, (true, true)),
            (1, (true, false)),
            (0, (false, false)),
        ] {
            let vk = 0x83 + i; // VK_F20, VK_F21
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_HOTKEY,
                    bindings[i].id() as usize,
                    ((vk << 16) | 7) as LPARAM,
                );
            }
            global.dispatch(&mut overlay, &mut mouse);
            assert_eq!((overlay, mouse), state);
        }
    }
}
