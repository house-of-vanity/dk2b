mod discovery;
mod report_probe;
pub(crate) mod general;

use super::{AiConfig, BuddyApp, ClientCommand, GREEN, MUTED, desktop, diagnostic, lang};
use crate::{model::PartyCommand, phosphor::glyph};
use eframe::egui::{self, Align, Button, Layout, RichText, TextEdit, Ui, vec2};

#[derive(Default)]
pub(super) struct State {
    saved_ai: AiConfig,
    saving_ai: Option<AiConfig>,
    models: discovery::Discovery,
    pending_name: Option<String>,
    pending_recording: Option<bool>,
    report_endpoint: Option<String>,
    report_probe: report_probe::Probe,
    pub(super) pending_endpoint: Option<String>,
    pending_dev_mode: Option<bool>,
    limit_draft: Option<u32>,
    limit_sent: Option<u32>,
}

impl State {
    pub(super) fn with_saved(saved_ai: AiConfig) -> Self {
        Self {
            saved_ai,
            ..Default::default()
        }
    }
    pub(super) fn observe_save(&mut self, snapshot: &crate::model::UiSnapshot) {
        if self.limit_sent == Some(snapshot.history_limit_mb) || snapshot.error.is_some() {
            self.limit_sent = None;
        }
        if self.pending_dev_mode == Some(snapshot.dev_mode)
            || snapshot.history_confirmation.is_some()
            || snapshot.error.is_some()
        {
            self.pending_dev_mode = None;
        }
        if snapshot.ai_settings_saved {
            if let Some(saved) = self.saving_ai.take() {
                self.saved_ai = saved;
            }
        } else if snapshot.error.is_some() {
            self.saving_ai = None;
        }
        if self.pending_recording == Some(snapshot.health.recording) || snapshot.error.is_some() {
            self.pending_recording = None;
        }
        if snapshot.error.is_some() {
            self.pending_endpoint = None;
            self.pending_name = None;
        }
    }
    pub(super) fn name_saved(&mut self, name: &str) -> bool {
        if self.pending_name.as_deref() == Some(name) {
            self.pending_name = None;
            return true;
        }
        false
    }
}

fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    buddy_widgets::settings::card(ui, body);
}
fn heading(ui: &mut Ui, icon: &str, title: &str, toggle: Option<(&mut bool, &str)>) {
    ui.horizontal(|ui| {
        let heading = buddy_widgets::settings::title(ui, glyph(icon), title);
        if let Some((enabled, hint)) = toggle {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                desktop::switch(ui, enabled, "")
                    .labelled_by(heading.id)
                    .on_hover_text(hint);
            });
        }
    });
    ui.separator();
}
fn property(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    buddy_widgets::settings::property(ui, name, content);
}

fn edit(
    ui: &mut Ui,
    id: &str,
    value: &mut String,
    hint: &str,
    secret: bool,
    trailing: f32,
) -> egui::Response {
    let width = ui.available_width() - trailing;
    ui.add_sized(
        [width.max(24.), 22.],
        TextEdit::singleline(value)
            .id_salt(id)
            .desired_width(f32::INFINITY)
            .password(secret)
            .hint_text(hint),
    )
}

pub(super) fn action(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    buddy_widgets::settings::icon_action(ui, glyph(icon), label, enabled)
}

impl BuddyApp {
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(6., 3.);
        ui.spacing_mut().interact_size.y = 22.;
        ui.spacing_mut().button_padding = vec2(5., 2.);
        let two_columns = ui.available_width() >= 600.;
        egui::ScrollArea::vertical()
            .id_salt("settings_scroll")
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !two_columns {
                    self.assistant_settings(ui);
                    self.interface_settings(ui);
                    self.match_settings(ui);
                    self.party_settings_card(ui);
                } else {
                    ui.columns_const(|[left, right]| {
                        self.assistant_settings(left);
                        left.add_space(3.);
                        self.party_settings_card(left);
                        self.interface_settings(right);
                        right.add_space(3.);
                        self.match_settings(right);
                    });
                }
            });
    }

    pub fn party_settings_card(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            heading(ui, "users", l.text("Network profile"), None);
            self.party_settings_body(ui);
        });
    }

    pub fn party_settings_body(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        if let Some(snapshot) = &self.snapshot {
            if let Some(command) = self.party_ui.settings(
                ui,
                &snapshot.party,
                &mut self.icons,
                self.settings_ui.pending_name.is_some(),
                &mut self.toasts,
            ) {
                match self.tx.send(ClientCommand::Party(command.clone())) {
                    Ok(()) => {
                        if let PartyCommand::SetNickname(name) = command {
                            self.settings_ui.pending_name = Some(name);
                        }
                    }
                    Err(_) => self.toasts.error("Daemon connection worker stopped".into()),
                }
            }
        } else {
            ui.weak(l.text("Connecting…"));
        }
    }

    fn assistant_settings(&mut self, ui: &mut Ui) {
        let request = general::assistant_form(
            ui,
            &mut self.config,
            &mut self.settings_ui.models,
            &self.settings_ui.saved_ai,
            self.settings_ui.saving_ai.is_some(),
            &mut |notice| match notice {
                general::Notice::Error(message) => self.toasts.error(message),
                general::Notice::Warning(message) => self.toasts.warning(message),
                general::Notice::Success(label) => self.toasts.success(label),
            },
        );
        if let Some(draft) = request {
            if self.tx.send(ClientCommand::SaveAi(draft.clone())).is_ok() {
                self.settings_ui.saving_ai = Some(draft);
            } else {
                self.toasts.error("Daemon connection worker stopped".into());
            }
        }
    }

    fn interface_settings(&mut self, ui: &mut Ui) {
        self.language_settings(ui);
        self.game_settings(ui);
    }

    pub fn general_settings(&mut self, ui: &mut Ui, assistant: bool) {
        if assistant {
            self.assistant_settings(ui);
        } else {
            self.language_settings(ui);
            self.match_settings(ui);
        }
    }

    fn language_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        if let Some(choice) = general::language_choice(ui, l) {
            self.apply_language(ui.ctx(), choice);
            self.pending_language = Some(choice);
            self.send(ClientCommand::SetLanguage(choice));
        }
    }

    pub fn match_settings_hosted(&mut self, ui: &mut Ui) -> bool {
        self.match_settings_impl(ui, true)
    }

    pub fn game_settings(&mut self, ui: &mut Ui) {
        self.dota_game_settings(ui, false);
    }

    pub fn game_settings_hosted(&mut self, ui: &mut Ui) {
        self.dota_game_settings(ui, true);
    }

    fn dota_game_settings(&mut self, ui: &mut Ui, hosted: bool) {
        let controls = crate::plugin::controls(ui.ctx());
        let keys = controls
            .as_ref()
            .map(|(n, _)| [n[0].as_str(), n[1].as_str()])
            .unwrap_or(["Alt+D", "Alt+I"]);
        let l = lang(ui);
        ui.add_space(3.);
        card(ui, |ui| {
            heading(
                ui,
                "eye",
                l.text("Dota 2 connection and overlay"),
                if hosted {
                    None
                } else {
                    Some((&mut self.overlay, keys[0]))
                },
            );
            let recent = self
                .snapshot
                .as_ref()
                .and_then(|s| s.health.last_received)
                .is_some_and(|t| crate::model::now_ms() - t < 20_000);
            let mut draft = self.vulkan.mode_draft.unwrap_or(self.prefs.mode);
            let before = draft;
            let status = if self.prefs.mode == crate::vulkan_overlay::Mode::Vulkan
                || self.vulkan.setup.is_some()
            {
                self.vulkan.status()
            } else if recent {
                "Dota connected"
            } else {
                "Waiting for Dota"
            };
            let details = self
                .vulkan
                .error
                .as_ref()
                .map(|e| diagnostic(l, e))
                .unwrap_or_else(|| l.text(status).to_owned());
            property(ui, l.text("Overlay renderer"), |ui| {
                let icon = if self.vulkan.error.is_some() {
                    "warning-circle"
                } else if self.vulkan.setup.is_some() {
                    "hourglass"
                } else {
                    "plug"
                };
                let tint = if self.vulkan.error.is_some() {
                    egui::Color32::from_rgb(239, 190, 105)
                } else if matches!(status, "Dota connected" | "Vulkan layer connected") {
                    GREEN
                } else {
                    MUTED
                };
                ui.add(
                    egui::Label::new(RichText::new(glyph(icon)).color(tint))
                        .sense(egui::Sense::hover()),
                )
                .on_hover_text(&details);
                if hosted {
                    if draft != self.prefs.mode {
                        ui.label(format!(
                            "{} -> {}",
                            l.text(self.prefs.mode.label()),
                            l.text(draft.label())
                        ))
                        .on_hover_text(l.text("Apply setup"));
                    } else {
                        ui.label(l.text(draft.label()));
                    }
                } else {
                    draft.picker(ui, ui.available_width());
                }
            });
            ui.horizontal_wrapped(|ui| {
                if desktop::text_action(ui, "floppy-disk", l.text("Apply setup"), self.vulkan.setup.is_none())
                    .on_hover_text(l.text("Save installs GSI and updates Steam launch options. Close Steam first if options need changing.")).clicked() {
                    self.save_dota_setup(draft);
                }
                if desktop::text_action(ui, "copy", l.text("Copy launch options"), true).clicked() {
                    ui.ctx().copy_text(
                        if draft == crate::vulkan_overlay::Mode::Vulkan {
                            "-gamestateintegration -vulkan"
                        } else {
                            "-gamestateintegration"
                        }
                        .into(),
                    );
                    self.toasts.success("Copied");
                }
            });
            if before != draft {
                self.vulkan.mode_draft = Some(draft);
            }
            if !hosted {
                self.draw_overlay_controls(ui, keys);
            }
        });
    }

    pub fn overlay_controls_hosted(&mut self, ui: &mut Ui) {
        let controls = crate::plugin::controls(ui.ctx());
        let keys = controls
            .as_ref()
            .map(|(n, _)| [n[0].as_str(), n[1].as_str()])
            .unwrap_or(["Alt+D", "Alt+I"]);
        let language = lang(ui);
        ui.checkbox(&mut self.overlay, language.text("Show overlay"));
        self.draw_overlay_controls(ui, keys);
    }

    fn draw_overlay_controls(&mut self, ui: &mut Ui, keys: [&str; 2]) {
        let l = lang(ui);
        ui.separator();
        ui.horizontal(|ui| {
            desktop::switch(ui, &mut self.interactive, l.text("Use mouse in overlay"))
                .on_hover_text(
                l.text(
                    "Turn off to use the mouse in Dota. Alt+I switches between game and overlay.",
                )
                .replace("Alt+I", keys[1]),
            );
            ui.small(keys[1]);
        });
        ui.horizontal_wrapped(|ui| {
            ui.horizontal(|ui| {
                ui.small(l.text("Transparency"));
                Self::opacity_control(ui, &mut self.prefs.opacity);
            });
            ui.horizontal(|ui| {
                ui.small(l.text("Scale"));
                let index = self.prefs.compact as usize;
                Self::percent_input(
                    ui,
                    "arrows-out",
                    "Scale",
                    &mut self.prefs.scale_percent[index],
                    60..=250,
                );
            });
        });
        if desktop::text_action(ui, "crosshair", l.text("Reset position"), true).clicked() {
            self.prefs.position = [30., 70.];
            self.prefs.vulkan_position = [30., 70.];
            if let Some(viewport) = self.overlay_viewport {
                ui.ctx().send_viewport_cmd_to(
                    viewport,
                    egui::ViewportCommand::OuterPosition(egui::pos2(30., 70.)),
                );
            }
            self.toasts.success("Overlay position reset");
        }
    }
    pub fn match_settings(&mut self, ui: &mut Ui) {
        if self.match_settings_impl(ui, false) {
            self.open_overlay_editor();
        }
    }
    /// Return a requested editor opening to the hosted settings modal.
    fn match_settings_impl(&mut self, ui: &mut Ui, hosted: bool) -> bool {
        let mut editor = false;
        let l = lang(ui);
        card(ui, |ui| {
            let Some(snapshot) = self.snapshot.clone() else {
                ui.weak(l.text("Connecting…"));
                return;
            };
            if hosted {
                heading(ui, "database", l.text("History"), None);
            } else {
                let busy = self.settings_ui.pending_dev_mode.is_some();
                let mut enabled =
                    snapshot.dev_mode || self.settings_ui.pending_dev_mode == Some(true);
                ui.horizontal(|ui| {
                    ui.colored_label(GREEN, glyph("database"));
                    let label =
                        ui.label(RichText::new(l.text("Developer mode")).strong().size(15.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let toggle = ui
                            .add_enabled_ui(!busy, |ui| desktop::switch(ui, &mut enabled, ""))
                            .inner
                            .labelled_by(label.id);
                        if toggle.changed() {
                            self.settings_ui.pending_dev_mode = Some(enabled);
                            self.send(ClientCommand::SetDevMode(enabled));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(12.));
                        }
                    });
                })
                .response;
            }
            if !hosted {
                ui.separator();
            }
            let h = &snapshot.health;
            let mut recording = self.settings_ui.pending_recording.unwrap_or(h.recording);
            if ui
                .add_enabled_ui(self.settings_ui.pending_recording.is_none(), |ui| {
                    desktop::switch(ui, &mut recording, l.text("Record matches"))
                })
                .inner
                .changed()
            {
                if self.tx.send(ClientCommand::SetRecording(recording)).is_ok() {
                    self.settings_ui.pending_recording = Some(recording);
                } else {
                    self.toasts.error("Daemon connection worker stopped".into());
                }
            }
            self.history_size(ui, &snapshot);
            if !hosted && (snapshot.dev_mode || self.settings_ui.pending_dev_mode == Some(true)) {
                self.developer_settings(ui);
            }
            if ui
                .add_sized(
                    [ui.available_width(), 27.],
                    Button::new(l.text("Open overlay editor")),
                )
                .clicked()
            {
                editor = true;
            }
        });
        editor
    }

    fn history_size(&mut self, ui: &mut Ui, snapshot: &crate::model::UiSnapshot) {
        let l = lang(ui);
        let saved = snapshot
            .history_limit_mb
            .max(crate::config::default_history_mb());
        let mut mb = self
            .settings_ui
            .limit_draft
            .or(self.settings_ui.limit_sent)
            .unwrap_or(saved);
        property(ui, l.text("History limit"), |ui| {
            let response = history_limit_slider(ui, &mut mb, l.text("GB"));
            response
                .clone()
                .on_hover_text(l.text("Drag to adjust, or click the value and enter MB."));
            if response.changed() {
                self.settings_ui.limit_draft = Some(mb);
            }
            if !ui.input(|i| i.pointer.primary_down())
                && let Some(draft) = self.settings_ui.limit_draft.take()
                && self.settings_ui.limit_sent != Some(draft)
                && draft != saved
            {
                self.settings_ui.limit_sent = Some(draft);
                self.send(ClientCommand::SetHistoryLimitMb(draft));
            }
            let anchor = action(ui, "database", l.text("Database path"), true);
            egui::Popup::from_toggle_button_response(&anchor)
                .width(220.)
                .show(|ui| {
                    let h = &snapshot.health;
                    for (key, count) in [
                        ("Packets received", h.received),
                        ("Packets saved", h.saved),
                        ("Packets ignored", h.ignored),
                    ] {
                        ui.horizontal(|ui| {
                            ui.weak(l.text(key));
                            ui.monospace(count.to_string());
                        });
                    }
                    ui.separator();
                    if ui
                        .add(Button::new(l.text("Copy path")).frame(false))
                        .on_hover_text(&h.db_path)
                        .clicked()
                    {
                        ui.ctx().copy_text(h.db_path.clone());
                        self.toasts.success("Copied");
                    }
                });
        });
    }
    fn developer_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);

        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let saved = &snapshot.report_endpoint;
        let draft = self
            .settings_ui
            .report_endpoint
            .get_or_insert_with(|| saved.clone());
        let mut save = false;
        ui.label(l.text("Report Server Endpoint"));
        ui.horizontal(|ui| {
            let field = edit(
                ui,
                "report_endpoint",
                draft,
                "iroh Endpoint ID",
                false,
                52. + 2. * ui.spacing().item_spacing.x,
            );
            self.settings_ui.report_probe.button(ui, draft);
            if draft.trim() != saved {
                let ready = self.settings_ui.pending_endpoint.is_none();
                save = action(ui, "check", l.text("Save"), ready).clicked()
                    || (ready
                        && field.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            }
        });
        self.settings_ui.report_probe.status(ui, draft);
        if save {
            let result = if draft.trim().is_empty() {
                Ok(String::new())
            } else {
                crate::party_transport::canonical_id(draft)
            };
            match result {
                Ok(value) => {
                    draft.clone_from(&value);
                    if self
                        .tx
                        .send(ClientCommand::SetReportEndpoint(value.clone()))
                        .is_ok()
                    {
                        self.settings_ui.pending_endpoint = Some(value);
                    } else {
                        self.toasts.error("Daemon connection worker stopped".into());
                    }
                }
                Err(_) => self.toasts.error(l.text("Invalid iroh Endpoint ID").into()),
            }
        }
        if draft == saved && self.settings_ui.pending_endpoint.is_none() {
            self.settings_ui.report_endpoint = None;
        }
    }
}

const HISTORY_RAIL: egui::Color32 = egui::Color32::from_rgb(112, 82, 61);
const HISTORY_PROGRESS: egui::Color32 = egui::Color32::from_rgb(211, 159, 91);

fn history_limit_slider(ui: &mut Ui, mb: &mut u32, unit: &str) -> egui::Response {
    // The Dota theme's inactive fill matches its card background. Native
    // egui sliders use that fill for the rail, so give this control a local
    // contrasting palette rather than recoloring buttons and inputs globally.
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 100.).clamp(24., 240.);
        ui.spacing_mut().slider_rail_height = 6.;
        let visuals = &mut ui.style_mut().visuals;
        visuals.widgets.inactive.bg_fill = HISTORY_RAIL;
        visuals.selection.bg_fill = HISTORY_PROGRESS;
        let unit = unit.to_owned();
        ui.add(
            egui::Slider::new(
                mb,
                crate::config::default_history_mb()..=crate::config::MAX_HISTORY_MB,
            )
            .logarithmic(true)
            .handle_shape(egui::style::HandleShape::Circle)
            .trailing_fill(true)
            .update_while_editing(false)
            .custom_formatter(move |n, _| format_history_size(n, &unit))
            .custom_parser(parse_history_size),
        )
    })
    .inner
}

fn format_history_size(n: f64, unit: &str) -> String {
    let gb = format!("{:.3}", n / 1000.);
    format!("{} {unit}", gb.trim_end_matches('0').trim_end_matches('.'))
}
fn parse_history_size(input: &str) -> Option<f64> {
    let input = input.trim().to_lowercase().replace(',', ".");
    let split = input
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(input.len());
    let value = input[..split].parse::<f64>().ok()?;
    let factor = match input[split..].trim() {
        "" | "mb" | "мб" => 1.,
        "gb" | "гб" => 1000.,
        _ => return None,
    };
    Some(value * factor)
}

#[cfg(test)]
mod size_tests {
    use super::*;
    #[test]
    fn history_slider_paints_a_visible_rail_and_progress_without_recoloring_inputs() {
        let ctx = egui::Context::default();
        ctx.style_mut(desktop::theme);
        let mut mb = 1500;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(480., 200.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let before = ui.visuals().widgets.inactive.bg_fill;
                    history_limit_slider(ui, &mut mb, "GB");
                    assert_eq!(ui.visuals().widgets.inactive.bg_fill, before);
                });
            },
        );
        let rail = output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Rect(r) if r.fill == HISTORY_RAIL && r.rect.width() > 150. && r.rect.height() >= 5.)
        });
        let progress = output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Rect(r) if r.fill == HISTORY_PROGRESS && r.rect.width() > 4.)
        });
        let thumb = output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Circle(c) if c.radius >= 5. && c.stroke.color != c.fill)
        });
        assert!(rail && progress && thumb);
        assert_eq!(mb, 1500);
    }

    #[test]
    fn typed_megabytes_round_trip_in_both_display_languages() {
        for mb in [1000, 1024, 2000, 10500, 128000] {
            assert_eq!(parse_history_size(&mb.to_string()), Some(mb as f64));
            for unit in ["GB", "ГБ"] {
                assert_eq!(
                    parse_history_size(&format_history_size(mb as f64, unit)),
                    Some(mb as f64)
                );
            }
        }
        assert_eq!(parse_history_size("1,5 ГБ"), Some(1500.));
        assert_eq!(parse_history_size("1 TB"), None);
    }
}
