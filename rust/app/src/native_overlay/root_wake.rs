//! A hidden WIN32 root receives posted messages, but does not receive winit's
//! RedrawWindow(RDW_INTERNALPAINT) reliably. Immediate viewports need their parent
//! to paint. Wake that parent on real events without showing it or taking focus.
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, MSG, PostMessageW, WM_HOTKEY, WM_PAINT,
    },
};
use winit::{
    platform::windows::EventLoopBuilderExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};

#[derive(Default)]
struct Root {
    hwnd: AtomicPtr<c_void>,
    queued: AtomicBool,
}

static ROOT: Root = Root {
    hwnd: AtomicPtr::new(null_mut()),
    queued: AtomicBool::new(false),
};

pub(crate) fn install(options: &mut eframe::NativeOptions) {
    options.event_loop_builder = Some(Box::new(|builder| {
        // This callback observes only messages dispatched by dk2b's own winit loop.
        // Returning false preserves normal input, hotkey handling and paint dispatch.
        builder.with_msg_hook(|event| {
            // SAFETY: winit passes the current MSG to this synchronous callback.
            let msg = unsafe { &*event.cast::<MSG>() };
            ROOT.observe(msg, crate::game_focus::overlay_hwnd());
            false
        });
    }));
}

pub(crate) fn register(cc: &eframe::CreationContext<'_>) {
    if let Ok(handle) = cc.window_handle()
        && let RawWindowHandle::Win32(win) = handle.as_raw()
    {
        ROOT.hwnd.store(win.hwnd.get() as HWND, Ordering::Release);
    }
}

pub(super) fn is_root(hwnd: *mut c_void) -> bool {
    !hwnd.is_null() && ROOT.hwnd.load(Ordering::Acquire) == hwnd
}

pub(crate) fn unregister() {
    ROOT.hwnd.store(null_mut(), Ordering::Release);
    ROOT.queued.store(false, Ordering::Release);
}

pub(crate) fn wake() {
    ROOT.wake();
}

pub(crate) fn wake_for_hud() {
    let hud = crate::game_focus::overlay_hwnd();
    if !hud.is_null() && unsafe { IsWindowVisible(hud) } != 0 {
        ROOT.wake();
    }
}

impl Root {
    fn observe(&self, msg: &MSG, hud: HWND) {
        if msg.message == WM_PAINT && msg.hwnd == self.hwnd.load(Ordering::Acquire) {
            self.queued.store(false, Ordering::Release);
        } else if msg.message == WM_HOTKEY
            || (msg.message == WM_PAINT && !hud.is_null() && msg.hwnd == hud)
        {
            self.wake();
        }
    }

    fn wake(&self) {
        let hwnd = self.hwnd.load(Ordering::Acquire);
        if hwnd.is_null() || self.queued.load(Ordering::Acquire) {
            return;
        }
        let mut pid = 0;
        // SAFETY: inspect the registered HWND; no pointer except pid is dereferenced.
        if unsafe {
            (IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0)
                || GetWindowThreadProcessId(hwnd, &mut pid) == 0
        } || pid != std::process::id()
            || self.queued.swap(true, Ordering::AcqRel)
        {
            return;
        }
        // No invalidation or activation: winit handles this as one RedrawRequested.
        if unsafe { PostMessageW(hwnd, WM_PAINT, 0, 0) } == 0 {
            self.queued.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null;
    use windows_sys::{
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, PM_REMOVE, PeekMessageW, SW_HIDE,
            SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
        w,
    };

    struct Window(HWND);

    impl Window {
        fn new() -> Self {
            // Owned test window. Even when shown its only pixel is outside the desktop.
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("dk2b test"),
                    WS_POPUP,
                    -100_000,
                    -100_000,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            assert!(!hwnd.is_null());
            Self(hwnd)
        }

        fn next_paint(&self) -> Option<MSG> {
            let mut msg = MSG::default();
            (unsafe { PeekMessageW(&mut msg, self.0, WM_PAINT, WM_PAINT, PM_REMOVE) } != 0)
                .then_some(msg)
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn hidden_root_wakes_once_for_hud_or_hotkey_without_unhiding() {
        let root = Root::default();
        let window = Window::new();
        let hud = Window::new();
        root.hwnd.store(window.0, Ordering::Release);
        unsafe {
            ShowWindow(window.0, SW_SHOWNOACTIVATE);
        }
        root.wake();
        assert!(
            !root.queued.load(Ordering::Acquire),
            "visible windows use normal winit repaint"
        );
        unsafe {
            ShowWindow(window.0, SW_HIDE);
        }
        while let Some(msg) = window.next_paint() {
            unsafe {
                DispatchMessageW(&msg);
            }
        }

        let take_wake = || {
            let msg = window
                .next_paint()
                .expect("explicit WM_PAINT delivered to hidden HWND");
            root.observe(&msg, hud.0);
            unsafe {
                DispatchMessageW(&msg);
            }
            assert!(window.next_paint().is_none(), "spurious repaint while idle");
            assert!(!root.queued.load(Ordering::Acquire));
            assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
        };
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..16 {
                        root.wake();
                    }
                });
            }
        });
        take_wake();
        let mut msg = MSG {
            message: WM_PAINT,
            ..MSG::default()
        };
        root.observe(&msg, hud.0);
        assert!(
            window.next_paint().is_none(),
            "unrelated redraw routed to root"
        );
        msg.hwnd = hud.0;
        root.observe(&msg, hud.0);
        take_wake();
        msg.message = WM_HOTKEY;
        root.observe(&msg, hud.0);
        take_wake();
    }
}
