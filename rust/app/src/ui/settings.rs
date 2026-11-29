mod discovery;
use super::{BuddyApp, ClientCommand, GREEN, MUTED, diagnostic, lang, tr};
use crate::{
    model::{AiProvider, PartyCommand},
    phosphor::glyph,
};
use eframe::egui::{self, RichText, TextEdit, Ui};

#[derive(Default)]
pub(super) struct State {
    models: discovery::Discovery,
    pending_name: Option<String>,
    report_endpoint: Option<String>,
    pub(super) pending_endpoint: Option<String>,
}

impl State {
    pub(super) fn name_saved(&mut self, name: &str) -> bool {
        if self.pending_name.as_deref() == Some(name) {
            self.pending_name = None;
            return true;
        }
        false
    }
}

fn card(ui: &mut Ui, icon: &str, title: &str, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(23, 32, 43))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(45, 58, 72),
        ))
        .corner_radius(7)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(glyph(icon)).color(GREEN).size(17.));
                ui.label(RichText::new(title).strong().size(16.));
            });
            ui.add_space(4.);
            content(ui);
        });
    ui.add_space(5.);
}

fn field(ui: &mut Ui, name: &str, value: &mut String, hint: &str, password: bool) {
    ui.label(RichText::new(name).color(MUTED).small());
    ui.add(
        TextEdit::singleline(value)
            .password(password)
            .desired_width(ui.available_width())
            .hint_text(hint),
    );
}

impl BuddyApp {
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 5.;
        ui.set_max_width(ui.available_width().min(1020.));
        if ui.available_width() >= 782. {
            ui.columns(2, |columns| {
                self.ai_card(&mut columns[0]);
                self.preferences_cards(&mut columns[1]);
            });
        } else {
            self.ai_card(ui);
            self.preferences_cards(ui);
        }
    }

    fn ai_card(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, "chat-circle", l.text("AI connection"), |ui| {
            ui.checkbox(&mut self.config.enabled, l.text("Enable AI coach"));
            ui.horizontal_wrapped(|ui| {
                for (provider, name) in [
                    (AiProvider::Openai, "OpenAI API"),
                    (AiProvider::Claude, "Claude CLI"),
                    (AiProvider::Codex, "Codex CLI"),
                ] {
                    ui.selectable_value(&mut self.config.provider, provider, name);
                }
            });
            ui.separator();
            if self.config.provider == AiProvider::Openai {
                self.openai_fields(ui);
            } else {
                let (exe, model, hint) = match self.config.provider {
                    AiProvider::Claude => (
                        &mut self.config.claude_path,
                        &mut self.config.claude_model,
                        "claude",
                    ),
                    _ => (
                        &mut self.config.codex_path,
                        &mut self.config.codex_model,
                        "codex",
                    ),
                };
                field(ui, l.text("CLI executable"), exe, hint, false);
                field(ui, l.text("Model"), model, l.text("CLI default"), false);
            }
            ui.separator();
            ui.checkbox(
                &mut self.config.tools_enabled,
                l.text("Match history and game reference"),
            );
            if ui.button(l.text("Save AI settings")).clicked() {
                self.config.base_url = self.config.base_url.trim().to_owned();
                self.config.api_key = self.config.api_key.trim().to_owned();
                self.send(ClientCommand::SaveAi(self.config.clone()));
            }
        });
    }

    fn openai_fields(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let models = &mut self.settings_ui.models;
        let cfg = &mut self.config;
        models.sync(&cfg.base_url, &cfg.api_key);
        ui.label(RichText::new(l.text("API endpoint")).color(MUTED).small());
        let mut check = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 94.).max(48.);
            ui.add(
                TextEdit::singleline(&mut cfg.base_url)
                    .desired_width(w)
                    .hint_text("http://localhost:1234/v1"),
            );
            if models.busy() {
                ui.spinner();
            } else {
                check = ui
                    .add_enabled(
                        !cfg.base_url.trim().is_empty(),
                        egui::Button::new(l.text("Check")),
                    )
                    .on_hover_text(l.text("Connect and list available models"))
                    .clicked();
            }
        });
        field(
            ui,
            l.text("API key"),
            &mut cfg.api_key,
            l.text("Optional for local servers"),
            true,
        );
        models.sync(&cfg.base_url, &cfg.api_key);
        if check {
            models.start(cfg.base_url.clone(), cfg.api_key.clone(), ui.ctx().clone());
        }

        let list = models
            .result
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .filter(|v| !v.is_empty());
        ui.label(RichText::new(l.text("Model")).color(MUTED).small());
        if let Some(list) = list {
            if !models.manual {
                let width = ui.available_width().min(470.);
                let title = if cfg.model.is_empty() {
                    l.text("Select model…")
                } else {
                    &cfg.model
                };
                egui::ComboBox::from_id_salt("openai_model_id")
                    .width(width)
                    .truncate()
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        ui.set_max_width(width);
                        for model in list {
                            if ui.selectable_label(&cfg.model == model, model).clicked() {
                                cfg.model.clone_from(model);
                            }
                        }
                        ui.separator();
                        if ui
                            .selectable_label(false, l.text("Enter manually…"))
                            .clicked()
                        {
                            models.manual = true;
                        }
                    });
            } else {
                ui.add(TextEdit::singleline(&mut cfg.model).desired_width(ui.available_width()));
            }
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    GREEN,
                    format!(
                        "{} {}",
                        glyph("check"),
                        l.format("Models available: {0}", &[list.len().to_string()])
                    ),
                );
                if models.manual && ui.small_button(l.text("Choose from list")).clicked() {
                    models.manual = false;
                }
            });
        } else {
            ui.add(
                TextEdit::singleline(&mut cfg.model)
                    .desired_width(ui.available_width())
                    .hint_text(l.text("Enter a model ID")),
            );
            match &models.result {
                Some(Err(reason)) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, reason.label(l));
                }
                Some(Ok(_)) => {
                    ui.colored_label(
                        MUTED,
                        l.text("The server lists no models. Enter an ID above."),
                    );
                }
                _ => {}
            }
        }
        egui::CollapsingHeader::new(l.text("Generation options"))
            .id_salt("openai_generation")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(l.text("Output token limit"));
                    ui.add(
                        egui::DragValue::new(&mut cfg.max_tokens)
                            .range(1024..=32768)
                            .speed(128.),
                    );
                });
                ui.checkbox(&mut cfg.disable_thinking, l.text("Disable Qwen thinking"))
                    .on_hover_text(l.text("Requires server support."));
            });
    }
    fn preferences_cards(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, "gear", l.text("Interface"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(l.text("Language"));
                egui::ComboBox::from_id_salt("interface_language")
                    .selected_text(l.locale().name)
                    .show_ui(ui, |ui| {
                        for locale in crate::i18n::LOCALES {
                            let choice = locale.language();
                            if ui.selectable_label(l == choice, locale.name).clicked()
                                && l != choice
                            {
                                self.apply_language(ui.ctx(), choice);
                                self.pending_language = Some(choice);
                                self.send(ClientCommand::SetLanguage(choice));
                            }
                        }
                    });
            });
        });
        let l = lang(ui);
        card(ui, "users", l.text("Party profile"), |ui| {
            if let Some(snapshot) = &self.snapshot {
                if let Some(command) = self.party_ui.settings(ui, &snapshot.party, &mut self.icons)
                {
                    if let PartyCommand::SetNickname(name) = &command {
                        self.settings_ui.pending_name = Some(name.clone());
                    }
                    self.send(ClientCommand::Party(command));
                }
            } else {
                ui.weak(l.text("Connecting…"));
            }
        });
        card(ui, "eye", l.text("Overlay"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.overlay, l.text("Enable in Dota"))
                    .on_hover_text("Alt+D");
                self.overlay_input_control(ui);
            });
            Self::opacity_control(ui, &mut self.prefs.opacity);
            if ui.small_button(l.text("Reset position")).clicked() {
                self.prefs.position = [30., 70.];
                if let Some(viewport) = self.overlay_viewport {
                    ui.ctx().send_viewport_cmd_to(
                        viewport,
                        egui::ViewportCommand::OuterPosition(egui::pos2(30., 70.)),
                    );
                }
            }
        });
        card(ui, "chat-circle", l.text("Match reports"), |ui| {
            let Some(snapshot) = self.snapshot.as_ref() else {
                ui.spinner();
                return;
            };
            let saved = &snapshot.report_endpoint;
            let edit = self
                .settings_ui
                .report_endpoint
                .get_or_insert_with(|| saved.clone());
            field(ui, l.text("Report server"), edit, "iroh Endpoint ID", false);
            if ui
                .add_enabled(edit.trim() != saved, egui::Button::new(l.text("Save")))
                .clicked()
            {
                let result = if edit.trim().is_empty() {
                    Ok(String::new())
                } else {
                    crate::party_transport::canonical_id(edit)
                };
                match result {
                    Ok(value) => {
                        edit.clone_from(&value);
                        self.settings_ui.pending_endpoint = Some(value.clone());
                        self.send(ClientCommand::SetReportEndpoint(value));
                    }
                    Err(_) => self.toasts.error(l.text("Invalid iroh Endpoint ID").into()),
                }
            }
        });
        card(ui, "database", l.text("Diagnostics"), |ui| {
            if let Some(snapshot) = &self.snapshot {
                let h = &snapshot.health;
                let mut recording = h.recording;
                let changed = ui
                    .checkbox(&mut recording, l.text("Record matches"))
                    .changed();
                ui.label(l.format(
                    "Received {0} · Saved {1} · Ignored {2}",
                    &[
                        h.received.to_string(),
                        h.saved.to_string(),
                        h.ignored.to_string(),
                    ],
                ))
                .on_hover_text(diagnostic(l, &h.message));
                if !h.db_path.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(l.text("Local database"));
                        if ui
                            .small_button(l.text("Copy path"))
                            .on_hover_text(&h.db_path)
                            .clicked()
                        {
                            ui.ctx().copy_text(h.db_path.clone());
                        }
                    });
                }
                if changed {
                    self.send(ClientCommand::SetRecording(recording));
                }
            }
            if ui
                .button(tr(ui, "Install / repair GSI"))
                .on_hover_text(l.text(
                    "Enable -gamestateintegration in Steam and restart Dota after installation.",
                ))
                .clicked()
            {
                self.send(ClientCommand::InstallGsi);
            }
        });
    }
}
