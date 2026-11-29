mod discovery;
use super::{AiConfig, BuddyApp, ClientCommand, GREEN, MUTED, desktop, diagnostic, lang};
use crate::{
    model::{AiProvider, PartyCommand},
    phosphor::glyph,
};
use eframe::egui::{self, Align, Button, Layout, RichText, TextEdit, Ui, vec2};

#[derive(Default)]
pub(super) struct State {
    saved_ai: AiConfig,
    saving_ai: Option<AiConfig>,
    models: discovery::Discovery,
    pending_name: Option<String>,
    pending_recording: Option<bool>,
    report_endpoint: Option<String>,
    pub(super) pending_endpoint: Option<String>,
}

impl State {
    pub(super) fn with_saved(saved_ai: AiConfig) -> Self {
        Self {
            saved_ai,
            ..Default::default()
        }
    }
    pub(super) fn observe_save(&mut self, snapshot: &crate::model::UiSnapshot) {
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
    desktop::surface().inner_margin(7).show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
}

fn heading(ui: &mut Ui, icon: &str, title: &str, toggle: Option<(&mut bool, &str)>) {
    ui.horizontal(|ui| {
        ui.colored_label(GREEN, glyph(icon));
        let heading = ui.label(RichText::new(title).strong().size(15.));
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
    ui.horizontal(|ui| {
        let width = (ui.available_width() * 0.31).clamp(78., 122.);
        ui.allocate_ui_with_layout(
            vec2(width, 22.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.add(egui::Label::new(RichText::new(name).size(12.).color(MUTED)).truncate())
                    .on_hover_text(name);
            },
        );
        content(ui);
    });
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
    let response = ui.add_enabled(enabled, Button::new(glyph(icon)).min_size(vec2(26., 22.)));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response.on_hover_text(label)
}

impl BuddyApp {
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(6., 3.);
        ui.spacing_mut().interact_size.y = 22.;
        ui.spacing_mut().button_padding = vec2(5., 2.);
        ui.columns_const(|[left, right]| {
            self.assistant_settings(left);
            left.add_space(3.);
            let l = lang(left);
            card(left, |ui| {
                heading(ui, "users", l.text("Party profile"), None);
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
            });
            self.interface_settings(right);
            right.add_space(3.);
            self.match_settings(right);
        });
    }

    fn assistant_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            heading(
                ui,
                "brain",
                l.text("AI coach"),
                Some((&mut self.config.enabled, l.text("Enable AI coach"))),
            );
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
                for (provider, name) in [
                    (AiProvider::Openai, "OpenAI API"),
                    (AiProvider::Claude, "Claude CLI"),
                    (AiProvider::Codex, "Codex CLI"),
                ] {
                    if ui
                        .add_sized(
                            [width, 22.],
                            Button::selectable(self.config.provider == provider, name),
                        )
                        .clicked()
                    {
                        self.config.provider = provider;
                    }
                }
            });
            if self.config.provider == AiProvider::Openai {
                self.openai_fields(ui);
            } else {
                let (path, model, hint) = match self.config.provider {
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
                property(ui, l.text("CLI executable"), |ui| {
                    edit(ui, hint, path, hint, false, 0.);
                });
                property(ui, l.text("Model"), |ui| {
                    edit(
                        ui,
                        &format!("{hint}_model"),
                        model,
                        l.text("CLI default"),
                        false,
                        0.,
                    );
                });
            }
            ui.checkbox(
                &mut self.config.tools_enabled,
                l.text("History and reference"),
            )
            .on_hover_text(l.text("Match history and game reference"));
            self.ai_save(ui);
        });
    }
    fn openai_fields(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let cfg = &mut self.config;
        let models = &mut self.settings_ui.models;
        let gap = ui.spacing().item_spacing.x;
        let mut check = false;
        property(ui, l.text("API endpoint"), |ui| {
            edit(
                ui,
                "api_endpoint",
                &mut cfg.base_url,
                "https://…/v1",
                false,
                26. + gap,
            );
            check = action(
                ui,
                if models.busy() {
                    "hourglass"
                } else {
                    "arrow-clockwise"
                },
                l.text(if models.busy() {
                    "Checking…"
                } else {
                    "Connect and list available models"
                }),
                !models.busy() && !cfg.base_url.trim().is_empty(),
            )
            .clicked();
        });
        property(ui, l.text("API key"), |ui| {
            // Render the reveal button first so the secret is visible only while held.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let held =
                    action(ui, "eye", l.text("Hold to show key"), true).is_pointer_button_down_on();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    edit(
                        ui,
                        "api_key",
                        &mut cfg.api_key,
                        l.text("Optional"),
                        !held,
                        0.,
                    );
                });
            });
        });
        let was_busy = models.busy();
        models.sync(&cfg.base_url, &cfg.api_key);
        if was_busy && !models.busy() {
            match &models.result {
                Some(Err(error)) => self.toasts.error(error.label(l)),
                Some(Ok(list)) if list.is_empty() => self.toasts.warning(
                    l.text("The server lists no models. Enter an ID above.")
                        .into(),
                ),
                Some(Ok(_)) => self.toasts.success("Model list updated"),
                None => {}
            }
        }
        if check {
            models.start(cfg.base_url.clone(), cfg.api_key.clone(), ui.ctx().clone());
        }
        property(ui, l.text("Model"), |ui| {
            let list = models
                .result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(Vec::as_slice)
                .unwrap_or_default();
            edit(
                ui,
                "openai_model",
                &mut cfg.model,
                l.text("Enter a model ID"),
                false,
                26. + gap,
            );
            let picker = ui
                .add_enabled_ui(!list.is_empty(), |ui| {
                    ui.spacing_mut().icon_spacing = 0.;
                    ui.spacing_mut().icon_width = 14.;
                    egui::ComboBox::from_id_salt("available_models")
                        .width(26.)
                        .height(200.)
                        .show_ui(ui, |ui| {
                            ui.set_width(240.);
                            for name in list {
                                if ui
                                    .add(Button::selectable(cfg.model == *name, name).truncate())
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    cfg.model.clone_from(name);
                                }
                            }
                        })
                        .response
                })
                .inner;
            picker.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::ComboBox,
                    !list.is_empty(),
                    l.text("Choose from list"),
                )
            });
            picker.on_hover_text(if list.is_empty() {
                l.text("Connect and list available models").to_owned()
            } else {
                l.format("Models available: {0}", &[list.len().to_string()])
            });
        });
        property(ui, l.text("Token limit"), |ui| {
            ui.add_sized(
                [68., 22.],
                egui::DragValue::new(&mut cfg.max_tokens)
                    .range(1024..=32768)
                    .speed(128.),
            )
            .on_hover_text(l.text("Output token limit"));
        });
        // Display the feature in its positive form; the provider stores its inverse.
        let mut thinking = !cfg.disable_thinking;
        if ui
            .checkbox(&mut thinking, l.text("Thinking"))
            .on_hover_text(l.text("Requires server support."))
            .changed()
        {
            cfg.disable_thinking = !thinking;
        }
    }

    fn ai_save(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let pending = self.settings_ui.saving_ai.is_some();
        let dirty = self.config != self.settings_ui.saved_ai;
        ui.scope(|ui| {
            if !dirty {
                ui.set_invisible();
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !pending,
                            desktop::primary(l.text(if pending { "Saving…" } else { "Save" }))
                                .min_size(vec2(80., 22.)),
                        )
                        .clicked()
                    {
                        self.config.base_url = self.config.base_url.trim().to_owned();
                        self.config.api_key = self.config.api_key.trim().to_owned();
                        let draft = self.config.clone();
                        if self.tx.send(ClientCommand::SaveAi(draft.clone())).is_ok() {
                            self.settings_ui.saving_ai = Some(draft);
                        } else {
                            self.toasts.error("Daemon connection worker stopped".into());
                        }
                    }
                })
            });
        });
    }

    fn interface_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            heading(ui, "gear", l.text("Interface"), None);
            property(ui, l.text("Language"), |ui| {
                egui::ComboBox::from_id_salt("interface_language")
                    .width(ui.available_width())
                    .truncate()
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
        ui.add_space(3.);
        card(ui, |ui| {
            heading(
                ui,
                "eye",
                l.text("Overlay"),
                Some((&mut self.overlay, "Alt+D")),
            );
            self.overlay_input_control(ui);
            property(ui, l.text("Transparency"), |ui| {
                Self::opacity_control(ui, &mut self.prefs.opacity);
            });
            property(ui, l.text("Scale"), |ui| {
                let index = self.prefs.compact as usize;
                Self::percent_input(
                    ui,
                    "arrows-out",
                    "Scale",
                    &mut self.prefs.scale_percent[index],
                    60..=250,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, "crosshair", l.text("Reset position"), true).clicked() {
                        self.prefs.position = [30., 70.];
                        if let Some(viewport) = self.overlay_viewport {
                            ui.ctx().send_viewport_cmd_to(
                                viewport,
                                egui::ViewportCommand::OuterPosition(egui::pos2(30., 70.)),
                            );
                        }
                        self.toasts.success("Overlay position reset");
                    }
                });
            });
        });
    }
    fn match_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            heading(ui, "database", l.text("Match data"), None);
            let Some(snapshot) = self.snapshot.clone() else {
                ui.weak(l.text("Connecting…"));
                return;
            };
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
            let saved = &snapshot.report_endpoint;
            let draft = self
                .settings_ui
                .report_endpoint
                .get_or_insert_with(|| saved.clone());
            let mut save = false;
            property(ui, l.text("Report server"), |ui| {
                let field = edit(
                    ui,
                    "report_endpoint",
                    draft,
                    "iroh Endpoint ID",
                    false,
                    26. + ui.spacing().item_spacing.x,
                );
                if draft.trim() != saved {
                    let ready = self.settings_ui.pending_endpoint.is_none();
                    save = action(ui, "check", l.text("Save"), ready).clicked()
                        || (ready
                            && field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                }
            });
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
            ui.separator();
            let detail = diagnostic(l, &h.message);
            ui.columns_const(|[received, saved, ignored]| {
                for (column, label, count) in [
                    (received, "Packets received", h.received),
                    (saved, "Packets saved", h.saved),
                    (ignored, "Packets ignored", h.ignored),
                ] {
                    column.add(
                        egui::Label::new(RichText::new(l.text(label)).size(11.).color(MUTED))
                            .truncate(),
                    );
                    column
                        .add(
                            egui::Label::new(RichText::new(count.to_string()).monospace())
                                .truncate(),
                        )
                        .on_hover_text(format!("{count}\n{detail}"));
                }
            });
            ui.horizontal(|ui| {
                let install = ui.button(l.text("Repair GSI")).on_hover_text(l.text(
                    "Enable -gamestateintegration in Steam and restart Dota after installation.",
                ));
                if install.clicked() {
                    self.send(ClientCommand::InstallGsi);
                }
                let path = ui
                    .add_enabled(!h.db_path.is_empty(), Button::new(l.text("Database path")))
                    .on_hover_text(format!("{}\n{}", l.text("Copy path"), h.db_path));
                if path.clicked() {
                    ui.ctx().copy_text(h.db_path.clone());
                    self.toasts.success("Copied");
                }
            });
        });
    }
}
