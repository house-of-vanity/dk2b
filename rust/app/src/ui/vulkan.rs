use super::*;
use crate::vulkan_overlay::{Bridge, Mode};

pub(super) struct State {
    pub mode_draft: Option<Mode>,
    hosted_renderer: Option<Mode>,
    pub setup: Option<std::thread::JoinHandle<anyhow::Result<(Mode, &'static str)>>>,
    config: crate::config::Config,
    context: Option<egui::Context>,
    icons: Option<crate::icons::Icons>,
    bridge: Option<Bridge>,
    retry_after: Instant,
    started: Instant,
    pub error: Option<String>,
    pub last_shortcut: Instant,
    connected: bool,
    focused: bool,
    restoring: bool,
    hud_pixels: egui::Vec2,
    raster_scale: RasterScale,
    next_paint: Instant,
    last_view: Option<([u32; 2], bool, f32)>,
    pub(super) native_mapped: bool,
}
impl State {
    pub fn new(config: crate::config::Config) -> Self {
        Self {
            config,
            mode_draft: None,
            hosted_renderer: None,
            setup: None,
            context: None,
            icons: None,
            bridge: None,
            retry_after: Instant::now(),
            started: Instant::now(),
            error: None,
            connected: false,
            focused: false,
            last_shortcut: Instant::now() - Duration::from_secs(1),
            restoring: false,
            hud_pixels: egui::Vec2::ZERO,
            raster_scale: Default::default(),
            next_paint: Instant::now(),
            last_view: None,
            native_mapped: false,
        }
    }
    pub fn restore(mut self, mode: Mode, live: bool) -> Self {
        if live && mode == Mode::Vulkan && Mode::supported() {
            self.restoring = true;
            self.setup = Some(std::thread::spawn(move || {
                crate::vulkan_overlay::register(true)?;
                Ok((mode, "Dota setup saved. Restart Dota."))
            }));
        }
        self
    }
    pub fn status(&self) -> &'static str {
        if !Mode::supported() {
            "Vulkan unavailable on this platform"
        } else if self.setup.is_some() {
            "Saving Dota setup…"
        } else if self.error.is_some() {
            "Vulkan integration error"
        } else if self.connected {
            "Vulkan layer connected"
        } else {
            "Waiting for Dota Vulkan · restart Dota"
        }
    }

    pub(super) fn surface_mapping(&self, game: egui::Rect) -> Option<SurfaceMapping> {
        SurfaceMapping::new(game, self.bridge.as_ref()?.extent()?)
    }
}

/// X11 desktop points and Vulkan presentation pixels can have different origins and scales.
#[derive(Clone, Copy)]
pub(super) struct SurfaceMapping {
    game: egui::Rect,
    points_per_pixel: egui::Vec2,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_selection_only_stages_explicit_setup() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::plugin::offline(&ctx, dir.path().to_path_buf());
        assert_eq!(app.prefs.mode, Mode::Window);
        app.apply_hosted_renderer(Mode::Vulkan);
        assert_eq!(app.vulkan.mode_draft, Some(Mode::Vulkan));
        assert_eq!(app.prefs.mode, Mode::Window);
        assert!(app.vulkan.setup.is_none());
        app.apply_hosted_renderer(Mode::Window);
        assert!(app.vulkan.mode_draft.is_none());
        assert!(app.vulkan.setup.is_none());
        app.vulkan.setup = Some(std::thread::spawn(|| Ok((Mode::Vulkan, "test"))));
        while !app.vulkan.setup.as_ref().unwrap().is_finished() {
            std::thread::yield_now();
        }
        app.poll_dota_setup();
        assert_eq!(app.prefs.mode, Mode::Vulkan);
        assert_eq!(app.vulkan.mode_draft, Some(Mode::Window));
    }

    #[test]
    fn drag_round_trips_between_game_pixels_and_desktop_points() {
        let game = egui::Rect::from_min_size(egui::pos2(-1440., 80.), egui::vec2(1440., 900.));
        let surface = SurfaceMapping::new(game, [1920, 1080]).unwrap();
        let desktop = surface.desktop([480., 540.]);
        assert_eq!(desktop, egui::pos2(-1080., 530.));
        assert_eq!(surface.pixels(desktop), [480., 540.]);
        assert!(SurfaceMapping::new(game, [0, 0]).is_none());
    }
}

impl SurfaceMapping {
    fn new(game: egui::Rect, extent: [u32; 2]) -> Option<Self> {
        if !game.is_finite() || !game.is_positive() || extent.contains(&0) {
            return None;
        }
        let pixels = egui::vec2(extent[0] as f32, extent[1] as f32);
        Some(Self {
            game,
            points_per_pixel: game.size() / pixels,
        })
    }

    pub(super) fn desktop(self, pixels: [f32; 2]) -> egui::Pos2 {
        self.game.min + egui::Vec2::from(pixels) * self.points_per_pixel
    }

    pub(super) fn pixels(self, desktop: egui::Pos2) -> [f32; 2] {
        ((desktop - self.game.min) / self.points_per_pixel).into()
    }
}
impl BuddyApp {
    /// Stage the shared host selection. Actual Steam/GSI changes remain opt-in
    /// through the existing Apply setup button.
    pub fn apply_hosted_renderer(&mut self, mode: Mode) {
        self.vulkan.hosted_renderer = Some(mode);
        self.vulkan.mode_draft = (self.prefs.mode != mode).then_some(mode);
    }

    pub(super) fn save_dota_setup(&mut self, mode: Mode) {
        if self.vulkan.setup.is_some() {
            return;
        }
        self.vulkan.error = None;
        let config = self.vulkan.config.clone();
        self.vulkan.setup = Some(std::thread::spawn(move || {
            if mode == Mode::Vulkan {
                crate::vulkan_overlay::check_library()?;
            }
            // Steam launch options are edited only while Steam is closed; never race its cache.
            crate::platform::configure_dota_launch(mode == Mode::Vulkan)?;
            crate::platform::install_gsi(config.port, &config.token)?;
            crate::vulkan_overlay::register(mode == Mode::Vulkan)?;
            #[cfg(windows)]
            if mode == Mode::Vulkan {
                return Ok((mode, crate::platform::vulkan_dlc_notice()));
            }
            Ok((mode, "Dota setup saved. Restart Dota."))
        }));
    }
    pub(super) fn poll_dota_setup(&mut self) {
        if self.vulkan.setup.as_ref().is_some_and(|j| j.is_finished()) {
            let task = self.vulkan.setup.take().unwrap();
            match task.join() {
                Ok(Ok((mode, notice))) => {
                    self.prefs.mode = mode;
                    self.vulkan.mode_draft = self
                        .vulkan
                        .hosted_renderer
                        .filter(|desired| *desired != mode);
                    self.vulkan.error = None;
                    self.vulkan.retry_after = Instant::now();
                    self.persist_prefs(false);
                    if !self.vulkan.restoring {
                        self.toasts.success(notice);
                    }
                }
                result => {
                    let error = match result {
                        Ok(Err(e)) => format!("{e:#}"),
                        _ => "Dota setup worker stopped".into(),
                    };
                    self.vulkan.error = Some(error.clone());
                    self.toasts.error(error);
                }
            }
            self.vulkan.restoring = false;
        }
    }
    pub(super) fn paint_vulkan_overlay(&mut self, root: &egui::Context, selected: bool) {
        if !selected || self.quitting {
            self.vulkan.last_view = None;
            if let Some(bridge) = &self.vulkan.bridge {
                bridge.hide();
            }
            self.vulkan.connected = self.prefs.mode == Mode::Vulkan
                && self.vulkan.bridge.as_ref().is_some_and(Bridge::connected);
            if self.quitting {
                self.close_dev_note();
            }
            return;
        }
        if self.vulkan.bridge.is_none() && Instant::now() >= self.vulkan.retry_after {
            match Bridge::start(root.clone()) {
                Ok(bridge) => {
                    self.vulkan.bridge = Some(bridge);
                }
                Err(error) => {
                    self.toasts.error(format!("Vulkan bridge: {error}"));
                    self.vulkan.retry_after = Instant::now() + Duration::from_secs(10);
                    return;
                }
            }
        }
        let Some(bridge) = &mut self.vulkan.bridge else {
            return;
        };
        let incoming = bridge.take_input();
        self.vulkan.connected = bridge.connected();
        if let Some(error) = incoming.error {
            if self.vulkan.error.as_ref() != Some(&error) {
                self.toasts.error(error.clone());
            }
            self.vulkan.error = Some(error);
        }
        // Active X11 keyboard grabs deliver shortcuts through the bridge. Debounce against
        // the same shortcut arriving through the normal global-hotkey connection.
        for event in &incoming.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            {
                if self.vulkan.last_shortcut.elapsed() > Duration::from_millis(150) {
                    let shortcut = if let Some((names, encode)) = crate::plugin::controls(root) {
                        encode(*key, *modifiers)
                            .and_then(|name| names.iter().position(|k| *k == name))
                            .map(|i| {
                                if i == 0 {
                                    hotkeys::Shortcut::Overlay
                                } else {
                                    hotkeys::Shortcut::Mouse
                                }
                            })
                    } else {
                        match (*key, modifiers.alt) {
                            (egui::Key::D, true) => Some(hotkeys::Shortcut::Overlay),
                            (egui::Key::I, true) => Some(hotkeys::Shortcut::Mouse),
                            _ => None,
                        }
                    };
                    if let Some(shortcut) = shortcut {
                        shortcut.apply(&mut self.overlay, &mut self.interactive);
                        self.vulkan.last_shortcut = Instant::now();
                    }
                }
                if *key == egui::Key::Escape {
                    self.interactive = false;
                }
            }
        }
        if !self.overlay
            || !self.vulkan.connected
            || incoming.extent.iter().any(|&n| n < 16 || n > 32768)
        {
            bridge.hide();
            self.vulkan.focused = false;
            self.vulkan.last_view = None;
            if let Some(ctx) = &self.vulkan.context {
                ctx.data_mut(|d| d.remove::<egui::Pos2>(egui::Id::new("vulkan_drag")));
            }
            self.close_dev_note();
            return;
        }
        let scale = self.prefs.scale() * root.pixels_per_point();
        let view = (incoming.extent, self.interactive, scale);
        let now = Instant::now();
        if incoming.events.is_empty()
            && self.vulkan.last_view == Some(view)
            && now < self.vulkan.next_paint
        {
            root.request_repaint_after(self.vulkan.next_paint - now);
            return;
        }
        self.vulkan.last_view = Some(view);
        if self.vulkan.context.is_none() {
            let ctx = egui::Context::default();
            install_font(&ctx);
            ctx.set_visuals(egui::Visuals::dark());
            let mut style = (*ctx.style()).clone();
            desktop::theme(&mut style);
            ctx.set_style(style);
            ctx.set_embed_viewports(true);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("vulkan_backend"), true));
            self.vulkan.context = Some(ctx);
            self.vulkan.icons = Some(crate::icons::Icons::new(self.vulkan.config.clone()));
        }
        let ctx = self.vulkan.context.as_ref().unwrap().clone();
        i18n::install(&ctx, i18n::current(root));
        let raster_scale = self
            .vulkan
            .raster_scale
            .update(scale, self.vulkan.started.elapsed());
        let extent = egui::vec2(incoming.extent[0] as f32, incoming.extent[1] as f32);
        let width = (self.prefs.overlay_width(self.overlay_spell_slots) * scale).min(extent.x);
        let mut origin = egui::vec2(self.prefs.vulkan_position[0], self.prefs.vulkan_position[1]);
        origin.x = origin.x.clamp(0., (extent.x - width).max(0.));
        origin.y = origin.y.clamp(
            0.,
            (extent.y - self.vulkan.hud_pixels.y.min(extent.y)).max(0.),
        );
        let mut events = incoming.events;
        let pointer = events.iter().rev().find_map(|e| match e {
            egui::Event::PointerMoved(p) | egui::Event::PointerButton { pos: p, .. } => Some(*p),
            _ => None,
        });
        let focused = events
            .iter()
            .rev()
            .find_map(|e| {
                if let egui::Event::WindowFocused(f) = e {
                    Some(*f)
                } else {
                    None
                }
            })
            .unwrap_or(self.vulkan.focused)
            && self.interactive;
        self.vulkan.focused = focused;
        let drag_id = egui::Id::new("vulkan_drag");
        if !self.interactive || !focused {
            ctx.data_mut(|d| d.remove::<egui::Pos2>(drag_id));
        }
        let anchor = ctx.data(|d| d.get_temp::<egui::Pos2>(drag_id));
        if let (Some(anchor), Some(pointer)) = (anchor, pointer) {
            origin = (pointer.to_vec2() - anchor.to_vec2() * scale).clamp(
                egui::Vec2::ZERO,
                (extent - self.vulkan.hud_pixels).max(egui::Vec2::ZERO),
            );
        }
        let mut modifiers = egui::Modifiers::default();
        if !self.interactive {
            events.clear();
            events.push(egui::Event::PointerGone);
        }
        for event in &mut events {
            match event {
                egui::Event::PointerMoved(p) | egui::Event::PointerButton { pos: p, .. } => {
                    *p = (*p - origin) / scale
                }
                _ => {}
            }
            match event {
                egui::Event::PointerButton { modifiers: m, .. }
                | egui::Event::Key { modifiers: m, .. }
                | egui::Event::MouseWheel { modifiers: m, .. } => modifiers = *m,
                _ => {}
            }
        }
        // HUD layout starts at zero; popovers may use the surrounding game surface.
        let rect = egui::Rect::from_min_size((-origin / scale).to_pos2(), extent / scale);
        let mut input = egui::RawInput {
            screen_rect: Some(rect),
            time: Some(self.vulkan.started.elapsed().as_secs_f64()),
            events,
            modifiers,
            focused,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(raster_scale);
        // Texture handles are context-specific. Desktop and Vulkan use separate caches.
        std::mem::swap(&mut self.icons, self.vulkan.icons.as_mut().unwrap());
        let mut panel_size = egui::Vec2::ZERO;
        let mut output = ctx.run(input, |ctx| {
            panel_size = self.overlay_panel(ctx);
            self.chat_text.show_active_card(ctx, &mut self.icons);
            self.toasts.show(ctx);
            if !ctx.input(|i| i.pointer.primary_down()) {
                ctx.data_mut(|d| d.remove::<egui::Pos2>(drag_id));
            }
        });
        std::mem::swap(&mut self.icons, self.vulkan.icons.as_mut().unwrap());
        // Layout and hit-testing follow the requested scale immediately. During
        // a continuous resize reuse the atlas, then rasterize sharply once settled.
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |v| v.repaint_delay)
            .clamp(Duration::from_millis(16), Duration::from_millis(100));
        self.vulkan.next_paint = now + delay;
        output.pixels_per_point = scale;
        self.vulkan.hud_pixels = (panel_size * scale).min(extent);
        self.prefs.vulkan_position = [
            origin.x.clamp(0., (extent.x - width).max(0.)),
            origin
                .y
                .clamp(0., (extent.y - self.vulkan.hud_pixels.y).max(0.)),
        ];
        if let Some(bridge) = &mut self.vulkan.bridge {
            bridge.publish(
                &ctx,
                output,
                self.prefs.vulkan_position,
                self.vulkan.hud_pixels.into(),
                self.interactive,
                self.vulkan.next_paint,
            );
        }
        root.request_repaint_after(delay);
    }
}

#[derive(Default)]
struct RasterScale {
    current: f32,
    requested: f32,
    changed: Duration,
}
impl RasterScale {
    fn update(&mut self, requested: f32, now: Duration) -> f32 {
        if self.current == 0. {
            self.current = requested;
            self.requested = requested;
        }
        if (self.requested - requested).abs() > 0.0001 {
            self.requested = requested;
            self.changed = now;
        }
        if now.saturating_sub(self.changed) >= Duration::from_millis(150) {
            self.current = self.requested;
        }
        self.current
    }
}

#[cfg(test)]
mod raster_scale_tests {
    use super::*;
    #[test]
    fn continuous_resize_reuses_atlas_and_settled_scale_becomes_exact() {
        let mut raster = RasterScale::default();
        assert_eq!(raster.update(1., Duration::ZERO), 1.);
        for n in 1..=60 {
            assert_eq!(
                raster.update(1. + n as f32 / 60., Duration::from_millis(n * 16)),
                1.
            );
        }
        assert_eq!(raster.update(2., Duration::from_millis(1100)), 1.);
        assert_eq!(raster.update(2., Duration::from_millis(1110)), 2.);
        assert_eq!(raster.update(1.75, Duration::from_millis(1120)), 2.);
        assert_eq!(raster.update(1.75, Duration::from_millis(1270)), 1.75);
    }
}
