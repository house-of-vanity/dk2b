use eframe::egui;
use std::time::Duration;

pub(crate) const OVERLAY_TITLE: &str = "dk2b overlay";
pub(crate) const PICKER_TITLE: &str = "dk2b hero picker";
const CHECK_INTERVAL: Duration = Duration::from_millis(90);

#[cfg(windows)]
#[allow(unsafe_code)] // Read-only Win32 foreground window and process metadata.
mod windows;
#[cfg(windows)]
pub(crate) use windows::{
    ScreenPixels, forget_overlay, game_bounds, overlay_hwnd, remember_overlay,
};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // AppKit/WindowServer foreground window metadata.
mod macos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Foreground {
    Dota,
    Overlay,
    Other,
    Unknown,
}

impl Foreground {
    fn allows_overlay(self, previously_in_game: bool) -> bool {
        match self {
            Self::Dota => true,
            Self::Overlay => previously_in_game,
            Self::Other | Self::Unknown => false,
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
mod monitor {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    };

    pub(super) struct Monitor {
        visible: Arc<AtomicBool>,
        _stop: mpsc::Sender<()>,
    }

    impl Monitor {
        pub(super) fn start(ctx: egui::Context) -> Self {
            let (stop, stopped) = mpsc::channel();
            let visible = Arc::new(AtomicBool::new(false));
            let observed = visible.clone();
            std::thread::spawn(move || {
                let mut in_game = false;
                loop {
                    #[cfg(windows)]
                    let foreground = windows::foreground();
                    #[cfg(target_os = "linux")]
                    let foreground = linux::foreground();
                    let next = foreground.allows_overlay(in_game);
                    if in_game != next {
                        in_game = next;
                        observed.store(in_game, Ordering::Release);
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                        #[cfg(windows)]
                        crate::native_overlay::root_wake::wake();
                    }
                    if stopped.recv_timeout(CHECK_INTERVAL) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            });
            Self {
                visible,
                _stop: stop,
            }
        }

        pub(super) fn visible(&self) -> bool {
            self.visible.load(Ordering::Acquire)
        }
    }
}

#[derive(Default)]
pub(crate) struct GameFocus {
    #[cfg(any(windows, target_os = "linux"))]
    monitor: Option<monitor::Monitor>,
    #[cfg(target_os = "macos")]
    last_sample: Option<(std::time::Instant, bool)>,
}

impl GameFocus {
    pub(crate) fn show_overlay(&mut self, ctx: &egui::Context, enabled: bool) -> bool {
        if !enabled {
            *self = Self::default();
            return false;
        }
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.monitor
                .get_or_insert_with(|| monitor::Monitor::start(ctx.clone()))
                .visible()
        }
        #[cfg(target_os = "macos")]
        {
            // NSApplication.keyWindow must be queried on the main thread.
            let now = std::time::Instant::now();
            let (time, visible) = match self.last_sample {
                Some(sample) if now.duration_since(sample.0) < CHECK_INTERVAL => sample,
                previous => {
                    let visible =
                        macos::foreground().allows_overlay(previous.is_some_and(|(_, v)| v));
                    self.last_sample = Some((now, visible));
                    (now, visible)
                }
            };
            ctx.request_repaint_after(CHECK_INTERVAL.saturating_sub(now.duration_since(time)));
            visible
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = ctx;
            false
        }
    }
}

pub(crate) fn game_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = ctx;
        None
    }
    #[cfg(target_os = "macos")]
    {
        macos::game_rect().map(|rect| rect / ctx.zoom_factor())
    }
    #[cfg(windows)]
    let raw = windows::game_bounds();
    #[cfg(target_os = "linux")]
    let raw = linux::game_bounds();
    #[cfg(any(windows, target_os = "linux"))]
    raw.map(|[left, top, right, bottom]| {
        egui::Rect::from_min_max(
            egui::pos2(left as f32, top as f32),
            egui::pos2(right as f32, bottom as f32),
        ) / (ctx.pixels_per_point() / crate::overlay_scale::factor(ctx))
    })
}

pub(crate) fn tooltip_bounds(ctx: &egui::Context, anchor: egui::Rect) -> egui::Rect {
    let game = game_rect(ctx);
    #[cfg(windows)]
    {
        let ppp = ctx.pixels_per_point() / crate::overlay_scale::factor(ctx);
        let point = anchor.center() * ppp;
        if let Some([l, t, r, b]) =
            windows::monitor_work_area(point.x.round() as i32, point.y.round() as i32)
        {
            let monitor = egui::Rect::from_min_max(
                egui::pos2(l as f32, t as f32),
                egui::pos2(r as f32, b as f32),
            ) / ppp;
            return game
                .map(|g| g.intersect(monitor))
                .filter(|g| g.is_positive() && g.intersects(anchor))
                .unwrap_or(monitor);
        }
    }
    game.or_else(|| ctx.input(|i| i.viewport().inner_rect))
        .unwrap_or(anchor)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn confine_viewport(ctx: &egui::Context) {
    let game = game_rect(ctx);
    if let Some((game, hud)) = game.zip(ctx.input(|i| i.viewport().outer_rect)) {
        let position = hud
            .min
            .clamp(game.min, (game.max - hud.size()).max(game.min));
        if (position - hud.min).abs().max_elem() * ctx.pixels_per_point()
            / crate::overlay_scale::factor(ctx)
            >= 1.0
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Foreground::*;

    #[test]
    fn overlay_can_keep_game_focus_but_cannot_start_or_restore_it() {
        let sequence = [
            Other, Overlay, Dota, Overlay, Overlay, Other, Overlay, Dota, Unknown, Overlay, Dota,
        ];
        let mut visible = false;
        let states = sequence.map(|focus| {
            visible = focus.allows_overlay(visible);
            visible
        });
        assert_eq!(
            states,
            [
                false, false, true, true, true, false, false, true, false, false, true
            ]
        );
    }
}
