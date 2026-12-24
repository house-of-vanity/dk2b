//! Composition root. Only this application links both games.
use crate::overlay_renderer::{Capabilities, Mode};
use crate::platform::{Game, Plugin};
use dk2b::plugin as dota;
use eframe::egui;
use ravenswatch_buddy::plugin as rw;

pub fn dota() -> Plugin {
    Plugin {
        id: "dota2",
        services: true,
        renderer_caps: Capabilities::dota,
        name: "Dota 2",
        icon: dota::icon,
        library: None,
        preset: None,
        configure: dota::configure,
        attach: dota::attach,
        fonts: |fonts| {
            let dota = dota::font_definitions();
            fonts.font_data.extend(dota.font_data);
            fonts.families.extend(dota.families);
        },
        theme: |ctx| {
            dota::Desktop::apply_theme(ctx);
            ctx.style_mut(|s| {
                s.visuals.panel_fill = egui::Color32::from_rgb(25, 29, 34);
                s.visuals.selection.bg_fill = egui::Color32::from_rgb(106, 49, 45);
                s.visuals.selection.stroke =
                    egui::Stroke::new(1_f32, egui::Color32::from_rgb(237, 191, 131));
            });
        },
        prepare: || {
            let prepared = dota::prepare().map_err(|e| format!("{e:#}"))?;
            Ok(Box::new(move |ctx| Box::new(prepared.open(ctx))))
        },
    }
}

impl crate::platform::SharedUi for dota::Desktop {
    fn agents(&mut self, ctx: &egui::Context, devices: &mut dyn FnMut(&mut egui::Ui, bool)) {
        self.agents(ctx, devices);
    }
    fn sync_general(&mut self, general: &dota::GeneralSettings, ctx: &egui::Context) {
        general.sync_dota(self, ctx);
    }
    fn profile(&mut self, ui: &mut egui::Ui) {
        self.party_settings_card(ui);
    }
    fn notifications(&mut self, ctx: &egui::Context) {
        self.show_notifications(ctx);
    }
}

impl Game for dota::Desktop {
    fn shared_ui(&mut self) -> Option<&mut dyn crate::platform::SharedUi> {
        Some(self)
    }
    fn game_settings(&mut self, ui: &mut egui::Ui) {
        self.game_settings_hosted(ui);
    }
    fn library_settings(&mut self, ui: &mut egui::Ui) {
        self.match_settings(ui);
    }
    fn apply_renderer(&mut self, mode: Mode) {
        if let Some(resolved) = mode.resolve(Capabilities::dota()) {
            self.apply_hosted_renderer(if resolved == Mode::Vulkan {
                dota::Mode::Vulkan
            } else {
                dota::Mode::Window
            });
        }
    }
    fn overlay_controls(&mut self, ui: &mut egui::Ui) {
        self.overlay_controls_hosted(ui);
    }
    fn activate_game(&mut self) {
        if std::env::args()
            .skip(1)
            .collect::<Vec<_>>()
            .windows(2)
            .any(|p| p[0] == "--game" && p[1] != "dota2")
        {
            self.request_dota_setup();
        }
    }
    fn overlay_action(&mut self, action: crate::shortcuts::Action) {
        self.overlay_action(action == crate::shortcuts::Action::Mouse);
    }
    fn settings_requested(&mut self) -> bool {
        self.take_settings_request()
    }

    fn draw_game(&mut self, ctx: &egui::Context, switch: &mut dyn FnMut(&mut egui::Ui)) {
        self.draw(ctx, Some(switch));
    }
    fn background_tick(&mut self, ctx: &egui::Context) {
        self.background(ctx);
    }
    fn open_editor(&mut self) {
        self.open_overlay_editor();
    }
    fn suspend_game(&mut self, ctx: &egui::Context) {
        self.suspend(ctx);
    }
}

pub fn ravenswatch() -> Plugin {
    Plugin {
        id: "ravenswatch",
        services: false,
        renderer_caps: Capabilities::raven,
        name: "Ravenswatch",
        icon: rw::icon,
        preset: Some(|| {
            Ok(crate::widgets::Preset {
                path: rw::layout_path().map_err(|e| anyhow::anyhow!("{e}"))?,
                blocks: rw::BLOCKS,
            })
        }),
        library: Some(|| {
            let root = rw::data_root().map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(crate::devices::Library {
                protocol: b"buddy/ravenswatch/recordings/1",
                originals: root.join("library/recordings"),
                cache: root.join("paired"),
                accept: rw::archive_name,
                live: Some(crate::devices::Live {
                    accept: |name| {
                        name.ends_with(".jsonl") && rw::archive_name(&format!("{name}.zst"))
                    },
                    completed_name: |name| name.ends_with(".jsonl").then(|| format!("{name}.zst")),
                    validate: |file| rw::verify_live(file).map_err(|e| anyhow::anyhow!("{e}")),
                }),
                validate: |file| rw::verify_archive(file).map_err(|e| anyhow::anyhow!("{e}")),
            })
        }),
        configure: |_| {},
        attach: |_| {},
        fonts: rw::add_fonts,
        theme: rw::theme,
        prepare: || {
            let prepared = rw::prepare().map_err(|e| e.to_string())?;
            let control = rw::Control::read().unwrap_or_default();
            Ok(Box::new(move |ctx| {
                Box::new(crate::raven::Raven::new(prepared.open(ctx), control))
            }))
        },
    }
}
