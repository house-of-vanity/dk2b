//! Static registration, independent game lifetimes and one native window.
use crate::overlay_renderer::{Capabilities, Mode};
use crate::shortcuts::{Action, Keys};
use eframe::egui::*;
mod settings;
use settings::Page;
use std::{sync::mpsc, time::Duration};

pub(crate) fn toast(ctx: &Context, text: impl Into<String>, error: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::new("buddy-toast"),
            (std::time::Instant::now(), text.into(), error),
        )
    });
}

fn show_toast(ctx: &Context) {
    let Some((at, text, error)) =
        ctx.data(|d| d.get_temp::<(std::time::Instant, String, bool)>(Id::new("buddy-toast")))
    else {
        return;
    };
    if at.elapsed() >= Duration::from_secs(if error { 5 } else { 2 }) {
        ctx.data_mut(|d| d.remove::<(std::time::Instant, String, bool)>(Id::new("buddy-toast")));
        return;
    }
    Area::new(Id::new("settings-toast"))
        .order(Order::Tooltip)
        .interactable(false)
        .anchor(Align2::CENTER_BOTTOM, [0., -37.])
        .show(ctx, |ui| {
            Frame::popup(ui.style())
                .corner_radius(7.)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_max_width((ctx.content_rect().width() - 48.).min(355.));
                    ui.colored_label(
                        if error {
                            Color32::LIGHT_RED
                        } else {
                            Color32::from_rgb(116, 224, 180)
                        },
                        text,
                    );
                });
        });
}

pub trait Game: eframe::App {
    fn draw_game(&mut self, ctx: &Context, switcher: &mut dyn FnMut(&mut Ui));
    fn background_tick(&mut self, ctx: &Context);
    fn suspend_game(&mut self, _ctx: &Context) {}
    fn open_editor(&mut self) {}
    fn overlay_action(&mut self, action: Action);
    fn game_settings(&mut self, ui: &mut Ui);
    fn apply_renderer(&mut self, _mode: Mode) {}
    /// Retain a clone if the game needs optional AI-assisted features.
    fn sync_ai(&mut self, _service: &dk2b::plugin::ai::AiAccess) {}
    fn sync_developer_mode(&mut self, _enabled: Option<bool>) {}
    fn sync_report_access(&mut self, _reports: &dk2b::plugin::reports::ReportAccess) {}
    fn sync_device_names(
        &mut self,
        _local: &str,
        _names: &std::collections::BTreeMap<String, String>,
    ) {
    }
    fn overlay_controls(&mut self, _ui: &mut Ui) {}
    fn library_settings(&mut self, _: &mut Ui) -> bool {
        false
    }
    fn activate_game(&mut self) {}
    fn resume_game(&mut self) {}
    fn all_devices(&mut self) {}
    fn shared_ui(&mut self) -> Option<&mut dyn SharedUi> {
        None
    }
    fn settings_requested(&mut self) -> bool {
        false
    }

    fn can_leave(&self) -> bool {
        true
    }
}

pub trait SharedUi {
    fn agents(&mut self, ctx: &Context, devices: &mut dyn FnMut(&mut Ui, bool));
    fn sync_general(&mut self, general: &dk2b::plugin::GeneralSettings, ctx: &Context);
    fn profile(&mut self, ui: &mut Ui);
    fn dev_confirmation(&mut self, _ui: &mut Ui) -> Option<bool> {
        None
    }
    fn notifications(&mut self, ctx: &Context);
}

// Only preparation crosses threads. Native UI resources stay on the event loop.
type Factory = Box<dyn FnOnce(&Context) -> Box<dyn Game> + Send>;
type Prepared = Result<Factory, String>;

pub struct Plugin {
    pub services: bool,
    pub renderer_caps: fn() -> Capabilities,
    pub id: &'static str,
    pub name: &'static str,
    pub icon: fn() -> IconData,
    pub configure: fn(&mut eframe::NativeOptions),
    pub attach: fn(&eframe::CreationContext<'_>),
    pub fonts: fn(&mut FontDefinitions),
    pub theme: fn(&Context),
    pub prepare: fn() -> Prepared,
    pub preset: Option<fn() -> anyhow::Result<crate::widgets::Preset>>,
    pub library: Option<fn() -> anyhow::Result<crate::devices::Library>>,
}

#[derive(Default)]
pub struct Registry(Vec<Plugin>);

impl Registry {
    pub fn register(&mut self, plugin: Plugin) {
        assert!(
            !self.0.iter().any(|g| g.id == plugin.id),
            "duplicate plugin id"
        );
        self.0.push(plugin);
    }

    pub fn run(
        self,
        selected: Option<&str>,
        deck: bool,
        gamescope: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let active = self
            .0
            .iter()
            .position(|g| selected.is_none_or(|id| id == g.id))
            .ok_or("Unknown game or empty registry")?;
        let stop = if deck && gamescope {
            Some(ravenswatch_buddy::plugin::gamescope_stop()?)
        } else {
            None
        };
        let mut options = eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([1120., 780.])
                .with_min_inner_size(if deck { [480., 320.] } else { [640., 480.] })
                .with_fullscreen(deck && gamescope)
                .with_transparent(!deck)
                .with_icon((self.0[active].icon)()),
            renderer: eframe::Renderer::Glow,
            run_and_return: !(deck && gamescope),
            ..Default::default()
        };
        for game in &self.0 {
            (game.configure)(&mut options);
        }
        eframe::run_native(
            if deck { "Ravenswatch Buddy" } else { "Buddy" },
            options,
            Box::new(move |cc| {
                for game in &self.0 {
                    (game.attach)(cc);
                }
                let mut host = Host::new(&cc.egui_ctx, self, active, deck);
                host.stop = stop.clone();
                host.gamescope = gamescope;
                Ok(Box::new(host))
            }),
        )?;
        Ok(())
    }
}

/// A mandatory core-only installation is valid, including on Windows.
pub fn run_core_only() -> Result<(), Box<dyn std::error::Error>> {
    struct Core;
    impl eframe::App for Core {
        fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
            CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.);
                    ui.heading("Buddy");
                    ui.add_space(12.);
                    ui.label("No game plugins installed.");
                    ui.label(if cfg!(windows) {
                        "Run the installer again and select Dota 2 or Ravenswatch."
                    } else {
                        "Install dk2b-dota2 or dk2b-ravenswatch to add a game."
                    });
                });
            });
        }
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([480., 220.])
            .with_icon(dk2b::plugin::icon()),
        ..Default::default()
    };
    eframe::run_native("Buddy", options, Box::new(|_| Ok(Box::new(Core))))?;
    Ok(())
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Loading(mpsc::Receiver<Prepared>),
    Ready(Box<dyn Game>),
    Failed(String),
}

struct Entry {
    plugin: Plugin,
    state: State,
    activated: bool,
    renderer_applied: Option<Mode>,
}

impl Entry {
    fn poll(&mut self, ctx: &Context) {
        match &self.state {
            State::Idle => {
                let (send, receive) = mpsc::channel();
                let prepare = self.plugin.prepare;
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    let _ = send.send(prepare());
                    wake.request_repaint();
                });
                self.state = State::Loading(receive);
            }
            State::Loading(receive) => {
                self.state = match receive.try_recv() {
                    Ok(Ok(factory)) => State::Ready(factory(ctx)),
                    Ok(Err(message)) => State::Failed(message),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        State::Failed("Game worker stopped".into())
                    }
                    Err(mpsc::TryRecvError::Empty) => return,
                };
            }
            _ => {}
        }
    }
}

struct Logo {
    icon: std::sync::Arc<IconData>,
    texture: TextureHandle,
    name: &'static str,
}

fn game_button(ui: &mut Ui, logo: &Logo, compact: bool, active: bool) -> Response {
    let image = Image::new((logo.texture.id(), vec2(22., 22.))).corner_radius(4.);
    let button = if compact {
        Button::image(image)
    } else {
        Button::image_and_text(image, RichText::new(logo.name).strong().size(14.))
    };
    ui.add_sized(
        [if compact { 34. } else { 146. }, 32.],
        button.selected(active).corner_radius(7.),
    )
    .on_hover_text(logo.name)
}

fn picker(
    ui: &mut Ui,
    logos: &[Logo],
    current: usize,
    edit: &mut bool,
    settings: &mut Option<Page>,
) -> Option<usize> {
    let compact = ui.ctx().content_rect().width() < 920.;
    let anchor = game_button(ui, &logos[current], compact, false);
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new("picker-rect"), anchor.rect));
    let mut selected = None;
    Popup::menu(&anchor)
        .align(RectAlign::BOTTOM_END)
        .show(|ui| {
            ui.vertical(|ui| {
                for (index, logo) in logos.iter().enumerate() {
                    let choice = game_button(ui, logo, false, current == index);
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(Id::new(("choice", index)), choice.rect));
                    if choice.clicked() {
                        selected = Some(index);
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .add_sized([146., 28.], Button::new("Overlay widgets…"))
                    .clicked()
                {
                    *edit = true;
                    ui.close();
                }
            });
        });
    settings::gear(ui, settings);
    selected
}

// Window scaling is a platform service. Hosted games never rescale the root
// viewport; their standalone applications can still use their native policy.
fn fit_desktop(ctx: &Context, gamescope: bool) {
    use buddy_widgets::shell::{fit_scale, viewer_zoom};
    let native = if gamescope {
        ctx.native_pixels_per_point().unwrap_or(1.)
    } else {
        1.
    };
    let size = ctx.content_rect().size() * (ctx.zoom_factor() * native);
    if !size.is_finite() || size.min_elem() <= 0. {
        return;
    }
    let zoom = if gamescope || cfg!(target_os = "linux") {
        viewer_zoom(size.x, size.y) / native
    } else {
        let fit = fit_scale(size.x, size.y);
        let previous = ctx.data_mut(|d| {
            let id = Id::new("buddy-desktop-fit");
            let previous = d.get_temp::<f32>(id).unwrap_or(1.);
            d.insert_temp(id, fit);
            previous
        });
        ctx.zoom_factor() / previous * fit
    };
    if (ctx.zoom_factor() - zoom).abs() > 0.0001 {
        ctx.set_zoom_factor(zoom);
    }
}

struct Host {
    entries: Vec<Entry>,
    logos: Vec<Logo>,
    current: usize,
    editor: Option<crate::widgets::Editor>,
    devices: Option<crate::devices::Devices>,
    services: Option<usize>,
    opaque: bool,
    gamescope: bool,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    settings: Option<Page>,
    renderer: Mode,
    general: dk2b::plugin::GeneralSettings,
    ai: dk2b::plugin::ai::AiAccess,
    reports: dk2b::plugin::reports::ReportAccess,
    keys: Keys,
    open_library: bool,
    base: std::sync::Arc<Style>,
}

impl Host {
    fn new(ctx: &Context, registry: Registry, current: usize, opaque: bool) -> Self {
        let keys = Keys::new(ctx);
        let services = registry.0.iter().position(|g| g.services);
        let devices = registry
            .0
            .iter()
            .find_map(|g| g.library)
            .map(crate::devices::Devices::new);
        let mut fonts = FontDefinitions::default();
        let mut logos = Vec::new();
        let entries = registry
            .0
            .into_iter()
            .map(|plugin| {
                (plugin.fonts)(&mut fonts);
                let icon = (plugin.icon)();
                let image = ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                logos.push(Logo {
                    icon: std::sync::Arc::new(icon),
                    name: plugin.name,
                    texture: ctx.load_texture(plugin.id, image, TextureOptions::LINEAR),
                });
                Entry {
                    activated: false,
                    renderer_applied: None,
                    plugin,
                    state: State::Idle,
                }
            })
            .collect();
        // Common settings controls use Phosphor even when Dota isn't installed.
        if !fonts.font_data.contains_key("phosphor") {
            fonts.font_data.insert(
                "phosphor".into(),
                FontData::from_static(include_bytes!(
                    "../../rust/app/assets/phosphor/Phosphor.ttf"
                ))
                .into(),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("phosphor".into());
        }
        ctx.set_fonts(fonts);
        let mut host = Self {
            entries,
            logos,
            current,
            editor: None,
            services,
            opaque,
            gamescope: false,
            stop: None,
            devices,
            keys,
            settings: None,
            renderer: Mode::load(),
            ai: Default::default(),
            reports: Default::default(),
            general: if cfg!(test) {
                dk2b::plugin::GeneralSettings::in_memory(ctx)
            } else {
                dk2b::plugin::GeneralSettings::load(ctx)
            },
            open_library: false,
            base: ctx.style(),
        };
        host.activate(ctx, current);
        host
    }

    fn activate(&mut self, ctx: &Context, next: usize) {
        let old = &mut self.entries[self.current];
        if let State::Ready(game) = &mut old.state {
            if !game.can_leave() {
                return;
            }
            game.suspend_game(ctx);
        }
        self.current = next;
        self.settings = None;
        self.keys.cancel();
        let entry = &mut self.entries[next];
        ctx.memory_mut(|m| m.stop_text_input());
        Popup::close_all(ctx);
        ctx.set_style(self.base.clone());
        (entry.plugin.theme)(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Title(if self.opaque {
            "Ravenswatch Buddy".into()
        } else {
            format!("Buddy  ·  {}", entry.plugin.name)
        }));
        ctx.send_viewport_cmd(ViewportCommand::Icon(Some(self.logos[next].icon.clone())));
        entry.poll(ctx);
        if let State::Ready(game) = &mut entry.state {
            game.resume_game();
        }
        ctx.request_repaint();
    }

    fn update_renderers(&mut self) {
        for entry in &mut self.entries {
            if let State::Ready(game) = &mut entry.state {
                if entry.renderer_applied != Some(self.renderer) {
                    game.apply_renderer(self.renderer);
                    entry.renderer_applied = Some(self.renderer);
                }
            } else {
                entry.renderer_applied = None;
            }
        }
    }

    fn overlay_settings(&mut self, ui: &mut Ui, ru: bool) {
        let tr = |en, rus| if ru { rus } else { en };
        ui.strong(tr("Overlay", "Оверлей"));
        let caps = self
            .entries
            .iter()
            .map(|e| (e.plugin.renderer_caps)())
            .reduce(Capabilities::union)
            .expect("registered games");
        let before = self.renderer;
        let width = ui.available_width();
        self.renderer.picker(ui, width, caps);
        if self.renderer != before {
            if let Err(error) = self.renderer.save() {
                self.renderer = before;
                toast(ui.ctx(), error.to_string(), true);
            } else {
                self.update_renderers();
            }
        }
        let current = &mut self.entries[self.current];
        let resolved = self.renderer.resolve((current.plugin.renderer_caps)());
        ui.small(format!(
            "{}: {}",
            current.plugin.name,
            resolved
                .map(Mode::label)
                .unwrap_or(tr("Unavailable", "Недоступно"))
        ));
        if let State::Ready(game) = &mut current.state {
            game.overlay_controls(ui);
        }
    }

    fn show(&mut self, ctx: &Context) {
        let ru = dk2b::plugin::russian(ctx);
        // The Dota daemon is only started by selecting Dota or explicitly
        // requesting its shared settings. A Ravenswatch-only host needs none.
        if let Some(index) = self.services
            && !matches!(self.entries[index].state, State::Idle)
        {
            self.entries[index].poll(ctx);
        }
        if let Some(devices) = &mut self.devices {
            devices.poll();
        }
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if index != self.current
                && let State::Ready(game) = &mut entry.state
            {
                game.background_tick(ctx);
            }
        }
        let current = self.current;
        self.entries[current].poll(ctx);
        self.ai.update(self.general.ai_config());
        let _ = self.reports.update(self.general.report_endpoint());
        for entry in &mut self.entries {
            if let State::Ready(game) = &mut entry.state {
                game.sync_ai(&self.ai);
                game.sync_report_access(&self.reports);
                game.sync_developer_mode(self.general.developer_mode());
                if let Some(devices) = &self.devices {
                    let (local, names) = devices.identity_names();
                    game.sync_device_names(local, names);
                }
            }
        }
        fit_desktop(ctx, self.gamescope);
        self.update_renderers();
        if let Some(index) = self.services
            && let State::Ready(game) = &mut self.entries[index].state
            && let Some(shared) = game.shared_ui()
        {
            shared.sync_general(&self.general, ctx);
        }
        let actions = self.keys.poll(ctx, ru);
        let mut selected = None;
        let mut edit = false;
        self.footer(ctx, ru);
        let entry = &mut self.entries[current];
        if let State::Ready(game) = &mut entry.state {
            if !entry.activated {
                game.activate_game();
                entry.activated = true;
            }
            if self.open_library && entry.plugin.library.is_some() {
                game.all_devices();
                self.open_library = false;
            }
            for action in actions {
                game.overlay_action(action);
            }
        }
        let mut switcher = |ui: &mut Ui| {
            selected = picker(ui, &self.logos, current, &mut edit, &mut self.settings)
        };
        match &mut entry.state {
            State::Ready(game) => game.draw_game(ctx, &mut switcher),
            state => {
                TopBottomPanel::top("game-loading").show(ctx, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), &mut switcher);
                });
                CentralPanel::default().show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.35);
                        ui.heading(entry.plugin.name);
                        if let State::Failed(message) = state {
                            ui.label(message.as_str());
                            if ui.button("Retry").clicked() {
                                *state = State::Idle;
                            }
                        } else {
                            ui.spinner();
                        }
                    });
                });
            }
        }
        if let State::Ready(game) = &mut entry.state
            && game.settings_requested()
        {
            self.settings = Some(Page::Game(current));
        }
        edit |= self.settings_window(ctx, ru);
        show_toast(ctx);
        let entry = &mut self.entries[current];
        if edit && let State::Ready(game) = &mut entry.state {
            if let Some(preset) = entry.plugin.preset {
                self.editor = Some(crate::widgets::Editor::open(preset));
            } else {
                game.open_editor();
            }
        }
        if let Some(editor) = &mut self.editor
            && !editor.show(ctx)
        {
            self.editor = None;
        }
        if let Some(index) = self.services
            && index != current
            && let State::Ready(game) = &mut self.entries[index].state
            && let Some(ui) = game.shared_ui()
        {
            ui.notifications(ctx);
        }
        if let Some(mouse) = dk2b::plugin::take_tray_action(ctx)
            && let State::Ready(game) = &mut self.entries[self.current].state
        {
            game.overlay_action(if mouse {
                Action::Mouse
            } else {
                Action::Visibility
            });
            ctx.request_repaint();
        }
        if let Some(next) = selected
            && next != current
        {
            self.activate(ctx, next);
        }
    }
}

impl eframe::App for Host {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        // The native Ravenswatch viewer observes this same flag and can
        // defer closing during a profile restore. Only close here before it is ready.
        if self
            .stop
            .as_ref()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed))
            && !matches!(self.entries[self.current].state, State::Ready(_))
        {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.show(ctx);
        ctx.request_repaint_after(Duration::from_millis(250));
    }
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        if let State::Ready(game) = &mut self.entries[self.current].state {
            game.raw_input_hook(ctx, input);
        }
    }
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        if self.opaque {
            [0., 0., 0., 1.]
        } else {
            [0.; 4]
        }
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        for entry in &mut self.entries {
            if let State::Ready(game) = &mut entry.state {
                game.on_exit(gl);
            }
        }
    }
}

#[cfg(test)]
mod tests;
