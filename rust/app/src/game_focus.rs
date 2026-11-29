use eframe::egui;
use std::time::Duration;

pub(crate) const OVERLAY_TITLE: &str = "dk2b overlay";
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn confine_viewport(ctx: &egui::Context) {
    #[cfg(target_os = "macos")]
    let game = macos::game_rect().map(|rect| rect / ctx.zoom_factor());
    #[cfg(target_os = "linux")]
    let game = linux::game_bounds().map(|[left, top, right, bottom]| {
        egui::Rect::from_min_max(
            egui::pos2(left as f32, top as f32),
            egui::pos2(right as f32, bottom as f32),
        ) / ctx.pixels_per_point()
    });
    if let Some((game, hud)) = game.zip(ctx.input(|i| i.viewport().outer_rect)) {
        let position = hud
            .min
            .clamp(game.min, (game.max - hud.size()).max(game.min));
        if (position - hud.min).abs().max_elem() * ctx.pixels_per_point() >= 1.0 {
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
