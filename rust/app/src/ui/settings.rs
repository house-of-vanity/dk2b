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
                ui.add(egui::Label::new(RichText::new(name).size(12.).color(MUTED)).truncate());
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
    desktop::icon_action(ui, icon, label, enabled)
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

    fn party_settings_card(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            heading(ui, "users", l.text("Network profile"), None);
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
                l.text("Dota 2 connection and overlay"),
                Some((&mut self.overlay, "Alt+D")),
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
                egui::ComboBox::from_id_salt("overlay_renderer")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(l.text(draft.label()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut draft,
                            crate::vulkan_overlay::Mode::Window,
                            l.text("Transparent window"),
                        );
                        ui.add_enabled_ui(crate::vulkan_overlay::Mode::supported(), |ui| {
                            ui.selectable_value(
                                &mut draft,
                                crate::vulkan_overlay::Mode::Vulkan,
                                l.text("Vulkan integration"),
                            );
                        });
                    });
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
            ui.separator();
            ui.horizontal(|ui| {
                desktop::switch(ui, &mut self.interactive, l.text("Use mouse in overlay"))
                    .on_hover_text(l.text(
                    "Turn off to use the mouse in Dota. Alt+I switches between game and overlay.",
                ));
                ui.small("Alt+I");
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
        });
    }
    fn match_settings(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, |ui| {
            let Some(snapshot) = self.snapshot.clone() else {
                ui.weak(l.text("Connecting…"));
                return;
            };
            let busy = self.settings_ui.pending_dev_mode.is_some();
            let mut enabled = snapshot.dev_mode || self.settings_ui.pending_dev_mode == Some(true);
            let header = ui
                .horizontal(|ui| {
                    ui.colored_label(GREEN, glyph("database"));
                    let label =
                        ui.label(RichText::new(l.text("Developer mode")).strong().size(15.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let toggle = ui
                            .add_enabled_ui(
                                !busy && snapshot.history_confirmation.is_none(),
                                |ui| desktop::switch(ui, &mut enabled, ""),
                            )
                            .inner
                            .labelled_by(label.id);
                        if toggle.changed() {
                            self.settings_ui.pending_dev_mode = Some(enabled);
                            self.send(ClientCommand::SetDevMode(enabled));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(12.));
                        }
                        if desktop::icon_action(
                            ui,
                            "arrows-out",
                            l.text("Overlay editor"),
                            snapshot.dev_mode,
                        )
                        .clicked()
                        {
                            self.open_overlay_editor();
                        }
                    });
                })
                .response;
            if let Some((token, count)) = &snapshot.history_confirmation {
                egui::Popup::from_response(&header)
                    .id(header.id.with("retention_confirm"))
                    .open(true)
                    .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                    .width(240.)
                    .show(|ui| {
                        ui.strong(l.text("Return to 1 GB?"));
                        ui.label(l.format("Oldest matches to delete: {0}", &[count.to_string()]));
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!busy, Button::new(l.text("Cancel")).frame(false))
                                .clicked()
                            {
                                self.send(ClientCommand::CancelDevExit);
                            }
                            if ui
                                .add_enabled(!busy, Button::new(l.text("Turn off")).frame(false))
                                .clicked()
                            {
                                self.settings_ui.pending_dev_mode = Some(false);
                                self.send(ClientCommand::ConfirmDevExit(token.clone()));
                            }
                        });
                    });
            }
            let mut open = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                ui.id().with("dev_expand"),
                snapshot.dev_mode,
            );
            open.set_open(snapshot.dev_mode || self.settings_ui.pending_dev_mode == Some(true));
            open.show_body_unindented(ui, |ui| {
                ui.separator();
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
                self.developer_settings(ui);
            });
        });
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
            ui.spacing_mut().slider_width = (ui.available_width() - 100.).clamp(24., 155.);
            let unit = l.text("GB").to_owned();
            let response = ui.add(
                egui::Slider::new(
                    &mut mb,
                    crate::config::default_history_mb()..=crate::config::MAX_HISTORY_MB,
                )
                .logarithmic(true)
                .update_while_editing(false)
                .custom_formatter(move |n, _| format_history_size(n, &unit))
                .custom_parser(parse_history_size),
            );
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
    }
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
