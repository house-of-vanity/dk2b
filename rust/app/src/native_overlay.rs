//! Native composition restricted to this process's UI-thread overlay.
use anyhow::Result;
#[cfg(windows)]
pub(crate) mod root_wake;

pub const CORNER_RADIUS: u8 = 10;

#[derive(Default)]
pub struct Opacity {
    #[cfg(windows)]
    last: Option<(isize, u8)>,
    #[cfg(windows)]
    last_region: Option<(isize, i32, i32, i32)>,
    #[cfg(windows)]
    game_size_limit: Option<[i32; 2]>,
}
#[cfg(windows)]
impl Drop for Opacity {
    fn drop(&mut self) {
        if let Some((hwnd, _)) = self.last {
            crate::game_focus::forget_overlay(hwnd as windows_sys::Win32::Foundation::HWND);
        }
    }
}
pub fn paint_opacity(opacity: f32) -> f32 {
    if cfg!(windows) { 1.0 } else { opacity }
}
impl Opacity {
    #[cfg(windows)]
    pub fn confine_to_game(&mut self) -> Result<()> {
        let (Some((hwnd, _)), Some(game)) = (self.last, crate::game_focus::game_bounds()) else {
            return Ok(());
        };
        self.move_into_bounds(hwnd as windows_sys::Win32::Foundation::HWND, game)
    }
    #[cfg(windows)]
    fn move_into_bounds(
        &mut self,
        hwnd: windows_sys::Win32::Foundation::HWND,
        game: [i32; 4],
    ) -> Result<()> {
        use windows_sys::Win32::{
            Foundation::RECT,
            UI::WindowsAndMessaging::{
                GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
            },
        };
        let _pixels = crate::game_focus::ScreenPixels::enter()?;
        let mut rect = RECT::default();
        // SAFETY: this is the HUD identified on our GUI thread in the same render pass.
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let Some(([x, y], limit)) =
            confined_position([rect.left, rect.top, rect.right, rect.bottom], game)
        else {
            return Ok(());
        };
        if (x, y) != (rect.left, rect.top) {
            // SAFETY: move only our HWND. Physical screen coordinates include negative monitors.
            if unsafe {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        self.game_size_limit = Some(limit);
        if let Some((_, right, bottom, diameter)) = self.last_region {
            self.set_region(
                hwnd,
                rect.right.saturating_sub(rect.left).min(right - 1),
                rect.bottom.saturating_sub(rect.top).min(bottom - 1),
                diameter,
            )?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    pub fn apply(
        &mut self,
        _opacity: f32,
        _panel_pixels: f32,
        _panel_size: eframe::egui::Vec2,
    ) -> Result<()> {
        Ok(())
    }
    #[cfg(windows)]
    pub fn apply(
        &mut self,
        opacity: f32,
        panel_pixels: f32,
        panel_size: eframe::egui::Vec2,
    ) -> Result<()> {
        use windows_sys::Win32::{
            Foundation::{GetLastError, HWND, LPARAM, SetLastError},
            System::Threading::GetCurrentThreadId,
            UI::WindowsAndMessaging::{
                EnumThreadWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextW, LWA_ALPHA,
                SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED,
            },
        };
        struct Search {
            window: HWND,
        }
        unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> i32 {
            let mut title = [0u16; 128];
            // SAFETY: hwnd comes from EnumThreadWindows and the buffer is valid.
            let count = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
            if count > 0
                && title[..count as usize]
                    .iter()
                    .copied()
                    .eq(crate::game_focus::OVERLAY_TITLE.encode_utf16())
            {
                // SAFETY: data is the live Search below; enumeration is synchronous.
                unsafe {
                    (*(data as *mut Search)).window = hwnd;
                }
                return 0;
            }
            1
        }
        let mut search = Search {
            window: std::ptr::null_mut(),
        };
        // SAFETY: callback/stack pointer live through this synchronous call. Current
        // thread enumeration excludes every other process, including Dota.
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(find),
                &mut search as *mut Search as LPARAM,
            );
        }
        let hwnd = search.window;
        if hwnd.is_null() {
            *self = Self::default();
            return Ok(());
        }
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        // SAFETY: this is our own UI-thread overlay HWND, still live on this thread.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        let layered = style & WS_EX_LAYERED as isize != 0;
        if !layered {
            // SAFETY: modifies only our window's extended styles, preserving all
            // existing flags. It does not install a hook or touch a game window.
            unsafe {
                SetLastError(0);
                if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as isize) == 0
                    && GetLastError() != 0
                {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        // SAFETY: WS_EX_LAYERED is set on our HWND; alpha is a bounded byte. This
        // composites the real HWND including any opaque GL backing against the desktop.
        if !layered || self.last != Some((hwnd as isize, alpha)) {
            if unsafe { SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA) } == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            self.last = Some((hwnd as isize, alpha));
        }
        crate::game_focus::remember_overlay(hwnd);
        self.clip_corners(hwnd, panel_pixels, panel_size)
    }

    #[cfg(windows)]
    fn clip_corners(
        &mut self,
        hwnd: windows_sys::Win32::Foundation::HWND,
        panel_pixels: f32,
        panel_size: eframe::egui::Vec2,
    ) -> Result<()> {
        use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetWindowRect};
        let mut rect = RECT::default();
        // SAFETY: hwnd belongs to the calling UI thread; rect is writable.
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let diameter = (2.0 * f32::from(CORNER_RADIUS) * panel_pixels).round() as i32;
        let pixels = panel_size * panel_pixels;
        self.set_region(
            hwnd,
            rect.right
                .saturating_sub(rect.left)
                .min(pixels.x.round() as i32),
            rect.bottom
                .saturating_sub(rect.top)
                .min(pixels.y.round() as i32),
            diameter,
        )
    }
    #[cfg(windows)]
    fn set_region(
        &mut self,
        hwnd: windows_sys::Win32::Foundation::HWND,
        width: i32,
        height: i32,
        diameter: i32,
    ) -> Result<()> {
        use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
        if width <= 0 || height <= 0 {
            return Ok(());
        }
        let [cap_w, cap_h] = self.game_size_limit.unwrap_or([i32::MAX, i32::MAX]);
        let right = width.saturating_add(1).min(cap_w);
        let bottom = height.saturating_add(1).min(cap_h);
        let shape = (hwnd as isize, right, bottom, diameter);
        if self.last_region == Some(shape) {
            return Ok(());
        }
        // LWA_ALPHA covers the backing surface uniformly, including cleared GL pixels.
        // A window region cuts out those pixels and their mouse hit area. GDI omits
        // the last row and column of the rounded rectangle, hence the extra pixel.
        // SAFETY: valid pixel dimensions from the current undecorated window.
        let region = unsafe { CreateRoundRectRgn(0, 0, right, bottom, diameter, diameter) };
        anyhow::ensure!(
            !region.is_null(),
            "Could not create the rounded overlay region"
        );
        // SAFETY: SetWindowRgn takes ownership only when it succeeds.
        if unsafe { SetWindowRgn(hwnd, region, 1) } == 0 {
            let error = std::io::Error::last_os_error();
            unsafe {
                DeleteObject(region);
            }
            return Err(error.into());
        }
        self.last_region = Some(shape);
        Ok(())
    }
}

#[cfg(windows)]
fn confined_position(hud: [i32; 4], game: [i32; 4]) -> Option<([i32; 2], [i32; 2])> {
    let axis = |pos: i32, end: i32, lower: i32, upper: i32| {
        let size = end.saturating_sub(pos);
        let extent = upper.saturating_sub(lower);
        if size <= 0 || extent <= 0 {
            return None;
        }
        let max = upper.saturating_sub(size).max(lower);
        Some((pos.clamp(lower, max), extent))
    };
    let (x, width) = axis(hud[0], hud[2], game[0], game[2])?;
    let (y, height) = axis(hud[1], hud[3], game[1], game[3])?;
    Some(([x, y], [width, height]))
}

#[cfg(all(test, windows))]
#[test]
fn confine_places_offscreen_and_oversized_huds_inside_the_game_client() {
    let game = [-1920, -100, -320, 800];
    assert_eq!(
        confined_position([100, 50, 400, 230], game),
        Some(([-620, 50], [1600, 900]))
    );
    assert_eq!(
        confined_position([-2100, -500, -1680, -220], game),
        Some(([-1920, -100], [1600, 900]))
    );
    assert_eq!(
        confined_position([-1000, 700, -700, 900], game),
        Some(([-1000, 600], [1600, 900]))
    );
    assert_eq!(
        confined_position([-1000, 100, -700, 250], game),
        Some(([-1000, 100], [1600, 900]))
    );
    assert_eq!(
        confined_position([300, 22, 2320, 1250], game),
        Some(([-1920, -100], [1600, 900]))
    );
    assert_eq!(confined_position([4, 3, 4, 3], game), None);
}

/// Restore/close only our own UI-thread desktop window from native tray callbacks.
pub fn desktop_window(close: bool) {
    #[cfg(not(windows))]
    let _ = close;
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{HWND, LPARAM},
            System::Threading::GetCurrentThreadId,
            UI::WindowsAndMessaging::{
                EnumThreadWindows, GetWindowTextW, PostMessageW, SW_RESTORE, SW_SHOW,
                SetForegroundWindow, ShowWindow, WM_CLOSE,
            },
        };
        unsafe extern "system" fn visit(hwnd: HWND, close: LPARAM) -> i32 {
            let mut title = [0u16; 128];
            // SAFETY: enumeration supplies a current-thread HWND and a valid output buffer.
            let count = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
            let title = String::from_utf16_lossy(&title[..count.max(0) as usize]);
            if root_wake::is_root(hwnd) || title == crate::app_icon::desktop_title() {
                // SAFETY: only the registered root or standalone title on this UI thread is selected.
                unsafe {
                    if close != 0 {
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    } else {
                        ShowWindow(hwnd, SW_SHOW);
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    }
                }
                return 0;
            }
            1
        }
        // SAFETY: synchronous enumeration is restricted to the calling UI thread.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), Some(visit), close as LPARAM);
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn overlay_region_tracks_resize_and_scale_without_losing_global_alpha_or_passthrough() {
    let _pixels = crate::game_focus::ScreenPixels::enter().unwrap();
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{
            Foundation::HWND,
            Graphics::Gdi::{
                COMPLEXREGION, CreateRectRgn, DeleteObject, GetWindowRgn, HRGN, PtInRegion,
            },
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetLayeredWindowAttributes,
                GetWindowLongPtrW, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
                SetWindowPos, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
        w,
    };
    struct Window(HWND);
    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: owner of the hidden test HWND on its creating thread.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    struct Region(HRGN);
    impl Drop for Region {
        fn drop(&mut self) {
            // SAFETY: this is our own copy of the region retrieved by GetWindowRgn.
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
    // SAFETY: built-in window class, constant strings; no pointer parameters
    // are retained. The test never shows or activates this window.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TRANSPARENT,
            w!("STATIC"),
            w!("dk2b overlay"),
            WS_POPUP,
            0,
            0,
            240,
            80,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    assert!(!hwnd.is_null());
    let window = Window(hwnd);
    let region = Region(unsafe { CreateRectRgn(0, 0, 0, 0) });
    assert!(!region.0.is_null());
    let mut native = Opacity::default();
    for (width, height, scale) in [(240, 80, 1.0), (240, 185, 1.0), (240, 185, 2.0)] {
        // SAFETY: these functions only operate on the owned test window and region.
        unsafe {
            assert_ne!(
                SetWindowPos(
                    window.0,
                    null_mut(),
                    0,
                    0,
                    width,
                    height,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
                ),
                0
            );
            native
                .apply(
                    0.5,
                    scale,
                    eframe::egui::vec2(width as f32, height as f32) / scale,
                )
                .unwrap();
            assert_eq!(GetWindowRgn(window.0, region.0), COMPLEXREGION);
            for (x, y) in [
                (0, 0),
                (0, height - 1),
                (width - 1, 0),
                (width - 1, height - 1),
            ] {
                assert_eq!(PtInRegion(region.0, x, y), 0);
            }
            for (x, y) in [
                (0, height / 2),
                (width - 1, height / 2),
                (width / 2, 0),
                (width / 2, height - 1),
            ] {
                assert_ne!(PtInRegion(region.0, x, y), 0);
            }
            assert_eq!(PtInRegion(region.0, 4, 4) != 0, scale == 1.0);
            let (mut alpha, mut flags) = (0, 0);
            assert_ne!(
                GetLayeredWindowAttributes(window.0, null_mut(), &mut alpha, &mut flags),
                0
            );
            assert_eq!((alpha, flags), (128, LWA_ALPHA));
            assert_ne!(
                GetWindowLongPtrW(window.0, GWL_EXSTYLE) & WS_EX_TRANSPARENT as isize,
                0
            );
        }
    }
    // A backing window can remain larger during a drag or for a resize frame.
    // Clip to the painted 100 × 60 point panel at 150% HUD scale and 125% DPI.
    native
        .apply(0.5, 1.5 * 1.25, eframe::egui::vec2(100., 60.))
        .unwrap();
    unsafe {
        assert_eq!(GetWindowRgn(window.0, region.0), COMPLEXREGION);
        assert_ne!(PtInRegion(region.0, 185, 55), 0);
        assert_eq!(PtInRegion(region.0, 192, 55), 0);
        assert_eq!(PtInRegion(region.0, 92, 117), 0);
        assert_eq!(PtInRegion(region.0, 3, 3), 0);
    }
    native
        .apply(0.5, 1., eframe::egui::vec2(240., 185.))
        .unwrap();
    // Place the still-hidden native HUD over a synthetic negative-coordinate
    // game client that is smaller than the HUD. Its natural size is preserved;
    // both drawn pixels and the native pointer region stop at the game edge.
    native
        .move_into_bounds(window.0, [-600, -175, -450, -80])
        .unwrap();
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    unsafe {
        assert_ne!(
            windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(window.0, &mut rect),
            0
        );
        assert_eq!(
            [
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top
            ],
            [-600, -175, 240, 185]
        );
        assert_ne!(GetWindowRgn(window.0, region.0), 0);
        assert_ne!(PtInRegion(region.0, 100, 50), 0);
        assert_eq!(PtInRegion(region.0, 150, 50), 0);
        assert_eq!(PtInRegion(region.0, 75, 95), 0);
    }
}
