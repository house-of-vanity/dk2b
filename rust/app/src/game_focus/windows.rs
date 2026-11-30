use super::Foreground;
use std::{
    cell::Cell,
    ffi::{OsStr, OsString},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicPtr, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError, HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            GetClientRect, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
            IsWindowVisible,
        },
    },
};

// Only the GUI thread resolves the exact title of its own native overlay.
// The sampler compares handles without sending messages to the GUI thread.
static OVERLAY: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static GAME: Mutex<Option<(usize, u32)>> = Mutex::new(None);

pub(crate) fn remember_overlay(hwnd: HWND) {
    OVERLAY.store(hwnd, Ordering::Release);
}
pub(crate) fn overlay_hwnd() -> HWND {
    OVERLAY.load(Ordering::Acquire)
}

pub(crate) fn forget_overlay(hwnd: HWND) {
    let _ = OVERLAY.compare_exchange(
        hwnd,
        std::ptr::null_mut(),
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}

#[derive(Clone, Copy)]
struct GameWindow {
    hwnd: HWND,
    pid: u32,
}

thread_local! {
    // The monitor samples on one worker thread. An old monitor cannot seed a new one.
    static LAST_GAME: Cell<Option<GameWindow>> = const { Cell::new(None) };
}

pub(super) fn foreground() -> Foreground {
    // SAFETY: the OS owns the returned HWND. It is inspected only during this sample.
    let hwnd = unsafe { GetForegroundWindow() };
    LAST_GAME.with(|last| {
        let result = classify_window(hwnd, OVERLAY.load(Ordering::Acquire), last);
        *GAME.lock().unwrap_or_else(|e| e.into_inner()) =
            last.get().map(|game| (game.hwnd as usize, game.pid));
        result
    })
}

fn visible(hwnd: HWND) -> bool {
    // SAFETY: both queries take only a window handle, including one that has since closed.
    unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

fn owner(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: pid points to writable storage for the lifetime of the call.
    (unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != 0 && pid != 0).then_some(pid)
}

fn classify_window(hwnd: HWND, overlay: HWND, last: &Cell<Option<GameWindow>>) -> Foreground {
    let previous = last.take();
    if hwnd.is_null() {
        return Foreground::Unknown;
    }
    if !visible(hwnd) {
        return Foreground::Other;
    }
    let Some(pid) = owner(hwnd) else {
        return Foreground::Unknown;
    };
    if pid == std::process::id() {
        let mut title = [0u16; 64];
        // SAFETY: the HWND belongs to this process and title is a writable buffer.
        let length = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        let picker = length > 0
            && title[..length as usize]
                .iter()
                .copied()
                .eq(super::PICKER_TITLE.encode_utf16());
        if (hwnd == overlay || picker) && previous.is_some_and(GameWindow::still_visible) {
            last.set(previous);
            return Foreground::Overlay;
        }
        return Foreground::Other;
    }
    let result = classify_image(process_image(pid).as_deref());
    if result == Foreground::Dota {
        last.set(Some(GameWindow { hwnd, pid }));
    }
    result
}

impl GameWindow {
    fn still_visible(self) -> bool {
        // Dota can minimize or close while its interactive HUD owns the foreground.
        visible(self.hwnd) && owner(self.hwnd) == Some(self.pid)
    }
}

/// Win32 window coordinates are virtualized according to the calling thread's
/// DPI context. Keep all screen bounds and moves in physical pixels across monitors.
pub(crate) struct ScreenPixels(DPI_AWARENESS_CONTEXT);
impl ScreenPixels {
    pub(crate) fn enter() -> std::io::Result<Self> {
        // SAFETY: this changes only the current thread and Drop restores it on this thread.
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(previous))
        }
    }
}
impl Drop for ScreenPixels {
    fn drop(&mut self) {
        // SAFETY: the saved context was returned by the successful enter call.
        unsafe {
            SetThreadDpiAwarenessContext(self.0);
        }
    }
}

pub(crate) fn game_bounds() -> Option<[i32; 4]> {
    let (hwnd, pid) = (*GAME.lock().unwrap_or_else(|e| e.into_inner()))?;
    let game = GameWindow {
        hwnd: hwnd as HWND,
        pid,
    };
    if !game.still_visible() {
        return None;
    }
    let _pixels = ScreenPixels::enter().ok()?;
    client_bounds(game.hwnd)
}

pub(super) fn monitor_work_area(x: i32, y: i32) -> Option<[i32; 4]> {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    let _pixels = ScreenPixels::enter().ok()?;
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the point is in virtual-screen pixels and info is a sized, writable MONITORINFO.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
    }
    let r = info.rcWork;
    Some([r.left, r.top, r.right, r.bottom])
}

fn client_bounds(hwnd: HWND) -> Option<[i32; 4]> {
    let mut rect = RECT::default();
    // SAFETY: only the size and screen coordinates of an identified window are queried.
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let mut a = POINT {
        x: rect.left,
        y: rect.top,
    };
    let mut b = POINT {
        x: rect.right,
        y: rect.bottom,
    };
    if unsafe { ClientToScreen(hwnd, &mut a) == 0 || ClientToScreen(hwnd, &mut b) == 0 } {
        return None;
    }
    (a.x < b.x && a.y < b.y).then_some([a.x, a.y, b.x, b.y])
}

fn process_image(pid: u32) -> Option<OsString> {
    // SAFETY: request permission only to query process metadata. The successful
    // handle is immediately transferred to OwnedHandle and closed on every exit.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut path = vec![0u16; 512];
    loop {
        let mut count = path.len() as u32;
        // SAFETY: QueryFullProcessImageNameW writes at most count UTF-16 units.
        if unsafe {
            QueryFullProcessImageNameW(
                handle.as_raw_handle(),
                PROCESS_NAME_WIN32,
                path.as_mut_ptr(),
                &mut count,
            )
        } != 0
        {
            return Some(OsString::from_wide(&path[..count as usize]));
        }
        // SAFETY: read the failure reason immediately on this thread.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || path.len() >= 32_768 {
            return None;
        }
        path.resize(path.len() * 2, 0);
    }
}

fn classify_image(image: Option<&OsStr>) -> Foreground {
    match image.and_then(|path| Path::new(path).file_name()) {
        Some(name) if name.eq_ignore_ascii_case("dota2.exe") => Foreground::Dota,
        Some(_) => Foreground::Other,
        None => Foreground::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_game_executable_is_recognized() {
        for path in [
            r"C:\Steam\dota 2 beta\game\bin\win64\dota2.exe",
            r"\\?\D:\Игры\DOTA2.EXE",
        ] {
            assert!(matches!(
                classify_image(Some(OsStr::new(path))),
                Foreground::Dota
            ));
        }
        for path in [
            r"C:\Steam\dota2.exe\viewer.exe",
            r"D:\Games\dota2.exe.bak",
            "dota.exe",
            "dk2b.exe",
        ] {
            assert!(matches!(
                classify_image(Some(OsStr::new(path))),
                Foreground::Other
            ));
        }
        assert!(matches!(classify_image(None), Foreground::Unknown));
    }

    #[test]
    fn limited_process_query_reads_the_running_test_executable() {
        let image = process_image(std::process::id()).expect("Windows process image");
        let current = std::env::current_exe().unwrap();
        assert_eq!(Path::new(&image).file_name(), current.file_name());
        assert!(matches!(classify_image(Some(&image)), Foreground::Other));
    }

    #[test]
    fn minimizing_the_game_while_using_the_hud_invalidates_the_active_session() {
        use std::ptr::{null, null_mut};
        use windows_sys::{
            Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindow,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
            },
            w,
        };
        struct Offscreen(HWND);
        impl Drop for Offscreen {
            fn drop(&mut self) {
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        let window = || {
            // No activation, taskbar entry or visible on-screen pixels.
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    w!("focus fixture"),
                    WS_POPUP,
                    -32000,
                    -32000,
                    32,
                    16,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            assert!(!hwnd.is_null());
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            Offscreen(hwnd)
        };
        let (game, hud) = (window(), window());
        let last = Cell::new(Some(GameWindow {
            hwnd: game.0,
            pid: std::process::id(),
        }));
        assert_eq!(classify_window(hud.0, hud.0, &last), Foreground::Overlay);
        unsafe {
            ShowWindow(game.0, SW_SHOWMINNOACTIVE);
        }
        assert!(unsafe { IsIconic(game.0) } != 0);
        assert_eq!(classify_window(hud.0, hud.0, &last), Foreground::Other);
        assert!(last.get().is_none());
    }

    #[test]
    fn own_overlay_title_is_exact_and_never_matches_a_dota_caption() {
        let _pixels = ScreenPixels::enter().unwrap();
        use std::ptr::{null, null_mut};
        use windows_sys::{
            Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, SetWindowTextW,
                WS_EX_LAYERED, WS_POPUP,
            },
            w,
        };
        // A hidden built-in window lets us check real title retrieval without
        // registering a class, opening a visible window or changing foreground focus.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!("dk2b overlay"),
                WS_POPUP,
                0,
                0,
                202,
                110,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) {
                // SAFETY: the test drops the window on its owning thread.
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        let window = HiddenWindow(hwnd);
        let last = Cell::new(None);
        assert_eq!(
            classify_window(null_mut(), window.0, &last),
            Foreground::Unknown
        );
        assert_eq!(
            classify_window(window.0, window.0, &last),
            Foreground::Other
        );
        // A hidden client window cannot keep a previously interactive HUD active.
        assert!(
            !GameWindow {
                hwnd: window.0,
                pid: std::process::id()
            }
            .still_visible()
        );
        let [x, y, right, bottom] = client_bounds(window.0).unwrap();
        assert_eq!([right - x, bottom - y], [202, 110]);
        let mut opacity = crate::native_overlay::Opacity::default();
        for title in [w!("dk2b overlay preview"), w!("dk2b"), w!("Dota 2")] {
            // SAFETY: these NUL-terminated constants outlive the call on our test HWND.
            assert_ne!(unsafe { SetWindowTextW(window.0, title) }, 0);
            opacity
                .apply(0.75, 1., eframe::egui::vec2(202., 110.))
                .unwrap();
            assert_eq!(
                unsafe { GetWindowLongPtrW(window.0, GWL_EXSTYLE) } & WS_EX_LAYERED as isize,
                0
            );
        }
        assert_ne!(unsafe { SetWindowTextW(window.0, w!("dk2b overlay")) }, 0);
        opacity
            .apply(0.75, 1., eframe::egui::vec2(202., 110.))
            .unwrap();
        assert_ne!(
            unsafe { GetWindowLongPtrW(window.0, GWL_EXSTYLE) } & WS_EX_LAYERED as isize,
            0
        );
    }
}
