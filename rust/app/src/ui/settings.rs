mod discovery;
use super::{BuddyApp, ClientCommand, GREEN, Language, MUTED, diagnostic, lang, tr};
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
        card(
            ui,
            "chat-circle",
            l.pick("AI connection", "Подключение ИИ"),
            |ui| {
                ui.checkbox(
                    &mut self.config.enabled,
                    l.pick("Enable AI coach", "Включить ИИ-помощника"),
                );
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
                    field(
                        ui,
                        l.pick("CLI executable", "Программа CLI"),
                        exe,
                        hint,
                        false,
                    );
                    field(
                        ui,
                        l.pick("Model", "Модель"),
                        model,
                        l.pick("CLI default", "По умолчанию для CLI"),
                        false,
                    );
                }
                ui.separator();
                ui.checkbox(
                    &mut self.config.tools_enabled,
                    l.pick(
                        "Match history and game reference",
                        "История матчей и игровой справочник",
                    ),
                );
                if ui
                    .button(l.pick("Save AI settings", "Сохранить настройки ИИ"))
                    .clicked()
                {
                    self.config.base_url = self.config.base_url.trim().to_owned();
                    self.config.api_key = self.config.api_key.trim().to_owned();
                    self.send(ClientCommand::SaveAi(self.config.clone()));
                }
            },
        );
    }

    fn openai_fields(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let models = &mut self.settings_ui.models;
        let cfg = &mut self.config;
        models.sync(&cfg.base_url, &cfg.api_key);
        ui.label(
            RichText::new(l.pick("API endpoint", "Адрес API"))
                .color(MUTED)
                .small(),
        );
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
                        egui::Button::new(l.pick("Check", "Проверить")),
                    )
                    .on_hover_text(l.pick(
                        "Connect and list available models",
                        "Подключиться и получить модели",
                    ))
                    .clicked();
            }
        });
        field(
            ui,
            l.pick("API key", "Ключ API"),
            &mut cfg.api_key,
            l.pick(
                "Optional for local servers",
                "Необязателен для локального сервера",
            ),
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
        ui.label(
            RichText::new(l.pick("Model", "Модель"))
                .color(MUTED)
                .small(),
        );
        if let Some(list) = list {
            if !models.manual {
                let width = ui.available_width().min(470.);
                let title = if cfg.model.is_empty() {
                    l.pick("Select model…", "Выбрать модель…")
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
                            .selectable_label(false, l.pick("Enter manually…", "Ввести вручную…"))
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
                        l.pick(
                            format!("Models available: {}", list.len()),
                            format!("Доступно моделей: {}", list.len())
                        )
                    ),
                );
                if models.manual
                    && ui
                        .small_button(l.pick("Choose from list", "Выбрать из списка"))
                        .clicked()
                {
                    models.manual = false;
                }
            });
        } else {
            ui.add(
                TextEdit::singleline(&mut cfg.model)
                    .desired_width(ui.available_width())
                    .hint_text(l.pick("Enter a model ID", "Введите ID модели")),
            );
            match &models.result {
                Some(Err(reason)) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, reason.label(l));
                }
                Some(Ok(_)) => {
                    ui.colored_label(
                        MUTED,
                        l.pick(
                            "The server lists no models. Enter an ID above.",
                            "Сервер не перечислил модели. Введите ID выше.",
                        ),
                    );
                }
                _ => {}
            }
        }
        egui::CollapsingHeader::new(l.pick("Generation options", "Параметры генерации"))
            .id_salt("openai_generation")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(l.pick("Output token limit", "Лимит токенов ответа"));
                    ui.add(
                        egui::DragValue::new(&mut cfg.max_tokens)
                            .range(1024..=32768)
                            .speed(128.),
                    );
                });
                ui.checkbox(
                    &mut cfg.disable_thinking,
                    l.pick("Disable Qwen thinking", "Отключить рассуждения Qwen"),
                )
                .on_hover_text(l.pick("Requires server support.", "Если поддерживается сервером."));
            });
    }
    fn preferences_cards(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        card(ui, "gear", l.pick("Interface", "Интерфейс"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(l.pick("Language", "Язык"));
                for (choice, name) in [
                    (Language::English, "English"),
                    (Language::Russian, "Русский"),
                ] {
                    if ui.selectable_label(l == choice, name).clicked() && l != choice {
                        self.apply_language(ui.ctx(), choice);
                        self.pending_language = Some(choice);
                        self.send(ClientCommand::SetLanguage(choice));
                    }
                }
            });
        });
        let l = lang(ui);
        card(
            ui,
            "users",
            l.pick("Party profile", "Профиль пати"),
            |ui| {
                if let Some(snapshot) = &self.snapshot {
                    if let Some(command) =
                        self.party_ui.settings(ui, &snapshot.party, &mut self.icons)
                    {
                        if let PartyCommand::SetNickname(name) = &command {
                            self.settings_ui.pending_name = Some(name.clone());
                        }
                        self.send(ClientCommand::Party(command));
                    }
                } else {
                    ui.weak(l.pick("Connecting…", "Подключение…"));
                }
            },
        );
        card(ui, "eye", l.pick("Overlay", "Оверлей"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.overlay,
                    l.pick("Enable in Dota", "Включить в Dota"),
                )
                .on_hover_text("Alt+D");
                self.overlay_input_control(ui);
            });
            Self::opacity_control(ui, &mut self.prefs.opacity);
            if ui
                .small_button(l.pick("Reset position", "Сбросить положение"))
                .clicked()
            {
                self.prefs.position = [30., 70.];
                if let Some(viewport) = self.overlay_viewport {
                    ui.ctx().send_viewport_cmd_to(
                        viewport,
                        egui::ViewportCommand::OuterPosition(egui::pos2(30., 70.)),
                    );
                }
            }
        });
        card(
            ui,
            "chat-circle",
            l.pick("Match reports", "Отчёты о матчах"),
            |ui| {
                let Some(snapshot) = self.snapshot.as_ref() else {
                    ui.spinner();
                    return;
                };
                let saved = &snapshot.report_endpoint;
                let edit = self
                    .settings_ui
                    .report_endpoint
                    .get_or_insert_with(|| saved.clone());
                field(
                    ui,
                    l.pick("Report server", "Сервер отчётов"),
                    edit,
                    "iroh Endpoint ID",
                    false,
                );
                if ui
                    .add_enabled(
                        edit.trim() != saved,
                        egui::Button::new(l.pick("Save", "Сохранить")),
                    )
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
                        Err(_) => self.toasts.error(
                            l.pick("Invalid iroh Endpoint ID", "Неверный Endpoint ID iroh")
                                .into(),
                        ),
                    }
                }
            },
        );
        card(
            ui,
            "database",
            l.pick("Diagnostics", "Диагностика"),
            |ui| {
                if let Some(snapshot) = &self.snapshot {
                    let h = &snapshot.health;
                    let mut recording = h.recording;
                    let changed = ui
                        .checkbox(&mut recording, l.pick("Record matches", "Записывать матчи"))
                        .changed();
                    ui.label(l.pick(
                        format!(
                            "Received {} · Saved {} · Ignored {}",
                            h.received, h.saved, h.ignored
                        ),
                        format!(
                            "Получено {} · Сохранено {} · Пропущено {}",
                            h.received, h.saved, h.ignored
                        ),
                    ))
                    .on_hover_text(diagnostic(l, &h.message));
                    if !h.db_path.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(l.pick("Local database", "Локальная база"));
                            if ui
                                .small_button(l.pick("Copy path", "Копировать путь"))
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
                if ui.button(tr(ui,"Install / repair GSI","Установить / восстановить GSI"))
                .on_hover_text(l.pick("Enable -gamestateintegration in Steam and restart Dota after installation.",
                    "После установки включите -gamestateintegration в Steam и перезапустите Dota.")).clicked() {
                self.send(ClientCommand::InstallGsi);
            }
            },
        );
    }
}
