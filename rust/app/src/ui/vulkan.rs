use super::*;
use crate::vulkan_overlay::{Bridge, Mode};

pub(super) struct State {
    pub mode_draft: Option<Mode>,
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
}
impl State {
    pub fn new(config: crate::config::Config) -> Self {
        Self {
            config,
            mode_draft: None,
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
}
impl BuddyApp {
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
                    self.vulkan.mode_draft = None;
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
                if modifiers.alt && self.vulkan.last_shortcut.elapsed() > Duration::from_millis(150)
                {
                    let shortcut = match key {
                        egui::Key::D => Some(hotkeys::Shortcut::Overlay),
                        egui::Key::I => Some(hotkeys::Shortcut::Mouse),
                        _ => None,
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
            if let Some(ctx) = &self.vulkan.context {
                ctx.data_mut(|d| d.remove::<egui::Pos2>(egui::Id::new("vulkan_drag")));
            }
            self.close_dev_note();
            return;
        }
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
        let scale = self.prefs.scale() * root.pixels_per_point();
        let extent = egui::vec2(incoming.extent[0] as f32, incoming.extent[1] as f32);
        let width = (self.prefs.overlay_width(self.overlay_spell_slots) * scale).min(extent.x);
        let mut origin = egui::vec2(self.prefs.vulkan_position[0], self.prefs.vulkan_position[1]);
        origin.x = origin.x.clamp(0., (extent.x - width).max(0.));
        origin.y = origin
            .y
            .clamp(0., (extent.y - self.overlay_size.y.min(extent.y)).max(0.));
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
            .unwrap_or(self.vulkan.focused) && self.interactive;
        self.vulkan.focused = focused;
        let drag_id = egui::Id::new("vulkan_drag");
        if !self.interactive || !focused {
            ctx.data_mut(|d| d.remove::<egui::Pos2>(drag_id));
        }
        let anchor = ctx.data(|d| d.get_temp::<egui::Pos2>(drag_id));
        if let (Some(anchor), Some(pointer)) = (anchor, pointer) {
            origin = (pointer.to_vec2() - anchor.to_vec2() * scale)
                .clamp(egui::Vec2::ZERO, (extent - self.overlay_size).max(egui::Vec2::ZERO));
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
            .native_pixels_per_point = Some(scale);
        // Texture handles are context-specific. Desktop and Vulkan use separate caches.
        std::mem::swap(&mut self.icons, self.vulkan.icons.as_mut().unwrap());
        let mut panel_size = egui::Vec2::ZERO;
        let output = ctx.run(input, |ctx| {
            panel_size = self.overlay_panel(ctx);
            self.chat_text.show_active_card(ctx, &mut self.icons);
            self.toasts.show(ctx);
            if !ctx.input(|i| i.pointer.primary_down()) {
                ctx.data_mut(|d| d.remove::<egui::Pos2>(drag_id));
            }
        });
        std::mem::swap(&mut self.icons, self.vulkan.icons.as_mut().unwrap());
        self.overlay_size = (panel_size * scale).min(extent);
        self.prefs.vulkan_position = [
            origin.x.clamp(0., (extent.x - width).max(0.)),
            origin.y.clamp(0., (extent.y - self.overlay_size.y).max(0.)),
        ];
        if let Some(bridge) = &mut self.vulkan.bridge {
            bridge.publish(
                &ctx,
                output,
                self.prefs.vulkan_position,
                [self.overlay_size.x, self.overlay_size.y],
                self.prefs.opacity,
                self.interactive,
            );
        }
        root.request_repaint_after(Duration::from_millis(16));
    }
}
