//! Platform-level language and AI preferences, with the same editor as standalone
//! Dota. No daemon is started to read, display, or save this configuration.
use super::{
    AiConfig, BuddyApp, ClientCommand, action, card, desktop, discovery, edit, heading, lang,
    property,
};
use crate::{
    i18n::{self, Language},
    model::AiProvider,
};
use eframe::egui::{self, Align, Button, Color32, Layout, Ui, vec2};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) enum Notice {
    Error(String),
    Warning(String),
    Success(&'static str),
}

pub(super) fn assistant_form(
    ui: &mut Ui,
    config: &mut AiConfig,
    models: &mut discovery::Discovery,
    saved: &AiConfig,
    pending: bool,
    notify: &mut dyn FnMut(Notice),
) -> Option<AiConfig> {
    let mut requested = None;
    let l = lang(ui);
    card(ui, |ui| {
        heading(
            ui,
            "brain",
            l.text("AI coach"),
            Some((&mut config.enabled, l.text("Enable AI coach"))),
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
                        Button::selectable(config.provider == provider, name),
                    )
                    .clicked()
                {
                    config.provider = provider;
                }
            }
        });
        if config.provider == AiProvider::Openai {
            openai_fields(ui, config, models, notify);
        } else {
            let (path, model, hint) = match config.provider {
                AiProvider::Claude => (&mut config.claude_path, &mut config.claude_model, "claude"),
                _ => (&mut config.codex_path, &mut config.codex_model, "codex"),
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
        ui.checkbox(&mut config.tools_enabled, l.text("History and reference"))
            .on_hover_text(l.text("Match history and game reference"));
        requested = ai_save(ui, config, saved, pending);
    });
    requested
}

fn openai_fields(
    ui: &mut Ui,
    cfg: &mut AiConfig,
    models: &mut discovery::Discovery,
    notify: &mut dyn FnMut(Notice),
) {
    let l = lang(ui);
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
            Some(Err(error)) => notify(Notice::Error(error.label(l))),
            Some(Ok(list)) if list.is_empty() => notify(Notice::Warning(
                l.text("The server lists no models. Enter an ID above.")
                    .into(),
            )),
            Some(Ok(_)) => notify(Notice::Success("Model list updated")),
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

fn ai_save(
    ui: &mut Ui,
    config: &mut AiConfig,
    saved: &AiConfig,
    pending: bool,
) -> Option<AiConfig> {
    let mut requested = None;
    let l = lang(ui);
    let dirty = config != saved;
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
                    config.base_url = config.base_url.trim().to_owned();
                    config.api_key = config.api_key.trim().to_owned();
                    requested = Some(config.clone());
                }
            })
        });
    });
    requested
}

pub(super) fn language_choice(
    ui: &mut Ui,
    selected: crate::i18n::Language,
) -> Option<crate::i18n::Language> {
    let mut requested = None;
    let l = selected;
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
                        if ui.selectable_label(l == choice, locale.name).clicked() && l != choice {
                            requested = Some(choice);
                        }
                    }
                });
        });
    });
    requested
}

/// Values consumed by all games. The host owns the persisted copy; adapters
/// decide how to apply the settings to their own game runtime.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    language: Language,
    ai: AiConfig,
    dev_mode: Option<bool>,
    report_endpoint: Option<String>,
}

/// Shared language is authoritative even when a Dota recorder sends a stale
/// snapshot or an inactive Dota viewer is created.
pub(crate) fn hosted_language(ctx: &egui::Context) -> Option<Language> {
    ctx.data(|d| d.get_temp(egui::Id::new("buddy-general-language")))
}

fn install_hosted_language(ctx: &egui::Context, language: Language) {
    if hosted_language(ctx) != Some(language) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("buddy-general-language"), language));
    }
    if i18n::current(ctx) != language {
        i18n::install(ctx, language);
        ctx.request_repaint();
    }
}

fn legacy_path() -> Option<PathBuf> {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(i) = args.iter().position(|a| a == "--data-dir") {
        return args
            .get(i + 1)
            .map(|p| PathBuf::from(p).join("config.json"));
    }
    std::env::var_os("DOKA_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            directories::ProjectDirs::from("io", "Doka", "Doka2 Buddy")
                .map(|dir| dir.data_local_dir().to_owned())
        })
        .map(|dir| dir.join("config.json"))
}

fn read_preferences(path: &Path) -> anyhow::Result<Option<Preferences>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn save_preferences(path: &Path, config: &Preferences) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("No settings directory"))?;
    fs::create_dir_all(parent)?;
    // A temp file is private on Unix and inherits the user directory's ACL on
    // Windows. Never print the API key or serialized settings.
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), config)?;
    tmp.as_file_mut().write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

pub struct GeneralSettings {
    saved: Preferences,
    draft: AiConfig,
    models: discovery::Discovery,
    path: Option<PathBuf>,
    // Absent path is allowed only for explicitly created test fixtures.
    memory_only: bool,
    active: bool,
    load_failed: bool,
    notice: Option<Notice>,
    last_ai_attempt: Cell<Option<Instant>>,
    last_language_attempt: Cell<Option<Instant>>,
    last_dev_attempt: Cell<Option<Instant>>,
    last_report_attempt: Cell<Option<Instant>>,
    report_draft: Option<String>,
    report_probe: super::report_probe::Probe,
}

impl GeneralSettings {
    /// Load without launching a game, opening a game database, or writing to
    /// the Dota recorder's config. The first user save creates general.json.
    pub fn load(ctx: &egui::Context) -> Self {
        let path = directories::ProjectDirs::from("io", "Buddy", "Buddy")
            .map(|dir| dir.data_local_dir().join("general.json"));
        Self::from_paths(ctx, path, legacy_path())
    }

    fn from_paths(ctx: &egui::Context, path: Option<PathBuf>, legacy: Option<PathBuf>) -> Self {
        let loaded = path.as_deref().map(read_preferences).transpose();
        let mut settings = Self::in_memory(ctx);
        settings.path = path;
        settings.memory_only = false;
        let mut saved = match loaded {
            Ok(Some(Some(saved))) => saved,
            Ok(_) => match legacy.as_deref().map(read_preferences).transpose() {
                Ok(Some(Some(saved))) => saved,
                Ok(_) => Preferences::default(),
                Err(_) => {
                    // A broken legacy Dota config cannot disable General in
                    // Ravenswatch. Never change that legacy file or propagate
                    // defaults to Dota until the user actually saves.
                    settings.notice = Some(Notice::Warning(
                        "Unable to import previous Dota settings. Existing configuration was preserved."
                            .into(),
                    ));
                    return settings;
                }
            },
            Err(_) => {
                // A malformed existing shared file is never overwritten with defaults.
                settings.load_failed = true;
                settings.notice = Some(Notice::Error(
                    "Unable to read Buddy General settings. Existing configuration was preserved."
                        .into(),
                ));
                return settings;
            }
        };
        // Old general.json did not own this setting. Import only the existing
        // value from the legacy recorder without changing recording or retention.
        if saved.dev_mode.is_none() {
            saved.dev_mode = legacy
                .as_deref()
                .and_then(|path| read_preferences(path).ok().flatten())
                .and_then(|p| p.dev_mode);
        }
        if saved.report_endpoint.is_none() {
            saved.report_endpoint = legacy
                .as_deref()
                .and_then(|p| read_preferences(p).ok().flatten())
                .and_then(|p| p.report_endpoint)
                .filter(|value| {
                    value.is_empty() || dk2b_report_wire::ReportTarget::parse(value).is_ok()
                });
        }
        settings.saved = saved;
        settings.draft = settings.saved.ai.clone();
        settings.active = true;
        install_hosted_language(ctx, settings.saved.language);
        settings
    }

    pub fn in_memory(ctx: &egui::Context) -> Self {
        let saved = Preferences {
            language: i18n::current(ctx),
            ..Default::default()
        };
        Self {
            draft: saved.ai.clone(),
            saved,
            models: Default::default(),
            path: None,
            memory_only: true,
            active: false,
            load_failed: false,
            notice: None,
            last_ai_attempt: Cell::new(None),
            last_language_attempt: Cell::new(None),
            last_dev_attempt: Cell::new(None),
            last_report_attempt: Cell::new(None),
            report_draft: None,
            report_probe: Default::default(),
        }
    }

    fn save(&mut self, next: Preferences) -> bool {
        let result = if self.load_failed {
            Err(anyhow::anyhow!("Invalid existing settings"))
        } else if let Some(path) = self.path.as_deref() {
            save_preferences(path, &next)
        } else if self.memory_only {
            Ok(())
        } else {
            Err(anyhow::anyhow!("No settings directory"))
        };
        if result.is_err() {
            self.notice = Some(Notice::Error(
                "Unable to save Buddy General settings. Existing configuration was preserved."
                    .into(),
            ));
            return false;
        }
        self.saved = next;
        self.notice = None;
        self.active = true;
        self.last_ai_attempt.set(None);
        self.last_language_attempt.set(None);
        self.last_dev_attempt.set(None);
        self.last_report_attempt.set(None);
        true
    }

    pub fn language_ui(&mut self, ui: &mut Ui) {
        let selected = if self.active {
            self.saved.language
        } else {
            i18n::current(ui.ctx())
        };
        if let Some(choice) = language_choice(ui, selected) {
            let next = Preferences {
                language: choice,
                ..self.saved.clone()
            };
            if self.save(next) {
                install_hosted_language(ui.ctx(), choice);
            }
        }
    }

    pub fn assistant_ui(&mut self, ui: &mut Ui) {
        let request = assistant_form(
            ui,
            &mut self.draft,
            &mut self.models,
            &self.saved.ai,
            self.load_failed,
            &mut |notice| self.notice = Some(notice),
        );
        if let Some(ai) = request {
            // If language hasn't been set (an in-memory fixture), preserve
            // the locale of the active host context.
            let language = if self.active {
                self.saved.language
            } else {
                i18n::current(ui.ctx())
            };
            if self.save(Preferences {
                ai,
                language,
                ..self.saved.clone()
            }) {
                install_hosted_language(ui.ctx(), self.saved.language);
                self.notice = Some(Notice::Success("AI settings saved"));
            }
        }
        if let Some(notice) = &self.notice {
            let (colour, message) = match notice {
                Notice::Error(message) => (Color32::LIGHT_RED, message.as_str()),
                Notice::Warning(message) => (Color32::YELLOW, message.as_str()),
                Notice::Success(label) => (Color32::LIGHT_GREEN, lang(ui).text(*label)),
            };
            buddy_widgets::settings::notice(
                ui,
                crate::phosphor::glyph("warning-circle"),
                message,
                colour,
            );
        }
    }

    pub fn report_endpoint(&self) -> &str {
        self.saved.report_endpoint.as_deref().unwrap_or("")
    }
    fn report_ui(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let saved = self.report_endpoint().to_owned();
        let mut draft = self.report_draft.clone().unwrap_or_else(|| saved.clone());
        let mut commit = false;
        ui.separator();
        ui.label(l.text("Report Server Endpoint"))
            .on_hover_text(l.text("Report uploads require plugin support."));
        ui.horizontal(|ui| {
            let field = edit(
                ui,
                "general_report_endpoint",
                &mut draft,
                "iroh Endpoint ID",
                false,
                52. + 2. * ui.spacing().item_spacing.x,
            );
            self.report_probe.button(ui, &draft);
            let dirty = draft.trim() != saved;
            commit = action(ui, "check", l.text("Save"), dirty && !self.load_failed).clicked()
                || (dirty
                    && !self.load_failed
                    && field.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        });
        self.report_probe.status(ui, &draft);
        if commit {
            let value = if draft.trim().is_empty() {
                Ok(String::new())
            } else {
                dk2b_report_wire::ReportTarget::parse(&draft).map(|target| target.id())
            };
            match value {
                Ok(endpoint) => {
                    if self.save(Preferences {
                        report_endpoint: Some(endpoint),
                        ..self.saved.clone()
                    }) {
                        self.report_draft = None;
                        self.notice = Some(Notice::Success("Settings saved"));
                    } else {
                        self.report_draft = Some(draft);
                    }
                }
                Err(_) => {
                    self.report_draft = Some(draft);
                    self.notice = Some(Notice::Error(l.text("Invalid iroh Endpoint ID").into()));
                }
            }
        } else {
            self.report_draft = (draft != saved).then_some(draft);
        }
    }

    pub fn developer_ui(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        let mut enabled = self.saved.dev_mode.unwrap_or(false);
        if ui
            .add_enabled(
                !self.load_failed,
                egui::Checkbox::new(&mut enabled, l.text("Developer mode")),
            )
            .changed()
        {
            let _ = self.set_developer_mode(enabled);
        }
        if self.saved.dev_mode == Some(true) {
            self.report_ui(ui);
        }
    }
    pub fn set_developer_mode(&mut self, enabled: bool) -> bool {
        self.save(Preferences {
            dev_mode: Some(enabled),
            ..self.saved.clone()
        })
    }
    pub fn developer_mode(&self) -> Option<bool> {
        self.saved.dev_mode
    }

    /// The persisted common settings win only after a successful local save.
    /// The recorder remains the sole writer of its own config.json. Send commands
    /// through the existing transport and allow its acknowledgements to settle
    /// before sending a newer value.
    pub fn sync_dota(&self, app: &mut BuddyApp, ctx: &egui::Context) {
        if !self.active {
            return;
        }
        let target = self.saved.language;
        install_hosted_language(ctx, target);
        let Some(snapshot) = app.snapshot.as_ref() else {
            return;
        };
        let connected = !snapshot.health.db_path.is_empty() && snapshot.error.is_none();
        if !connected {
            return;
        }
        if snapshot.protocol_version >= 5
            && snapshot.language != target
            && app.pending_language.is_none()
            && due(&self.last_language_attempt)
        {
            if let Some(tray) = &app.tray {
                tray.set_language(target);
            }
            if app.tx.send(ClientCommand::SetLanguage(target)).is_ok() {
                app.pending_language = Some(target);
            }
        }
        if let Some(target) = self.saved.dev_mode
            && snapshot.dev_mode != target
            && snapshot.history_confirmation.is_none()
            && app.settings_ui.pending_dev_mode.is_none()
            && due(&self.last_dev_attempt)
        {
            if app.tx.send(ClientCommand::SetDevMode(target)).is_ok() {
                app.settings_ui.pending_dev_mode = Some(target);
            }
        }
        if let Some(target) = self.saved.report_endpoint.as_ref()
            && snapshot.report_endpoint != *target
            && app.settings_ui.pending_endpoint.is_none()
            && due(&self.last_report_attempt)
        {
            if app
                .tx
                .send(ClientCommand::SetReportEndpoint(target.clone()))
                .is_ok()
            {
                app.settings_ui.pending_endpoint = Some(target.clone());
            }
        }
        if app.settings_ui.saved_ai != self.saved.ai
            && app.settings_ui.saving_ai.is_none()
            && due(&self.last_ai_attempt)
        {
            let config = self.saved.ai.clone();
            if app.tx.send(ClientCommand::SaveAi(config.clone())).is_ok() {
                app.config = config.clone();
                app.settings_ui.saving_ai = Some(config);
            }
        }
    }

    pub fn language_code(&self) -> &'static str {
        self.saved.language.code()
    }

    pub fn ai_config(&self) -> &AiConfig {
        &self.saved.ai
    }
}

fn due(last: &Cell<Option<Instant>>) -> bool {
    let now = Instant::now();
    if last
        .get()
        .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(3))
    {
        last.set(Some(now));
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_endpoint_is_visible_only_in_developer_mode_and_is_retained() {
        let ctx = egui::Context::default();
        let mut settings = GeneralSettings::in_memory(&ctx);
        let endpoint = iroh::SecretKey::generate().public().to_string();
        settings.saved.report_endpoint = Some(endpoint.clone());
        for enabled in [false, true, false, true] {
            assert!(settings.set_developer_mode(enabled));
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| settings.developer_ui(ui));
            });
            let has_endpoint = out.shapes.iter().any(|s| match &s.shape {
                egui::Shape::Text(text) => text.galley.job.text == "Report Server Endpoint",
                _ => false,
            });
            assert_eq!(has_endpoint, enabled);
            assert_eq!(settings.report_endpoint(), endpoint);
        }
    }
    #[test]
    fn migrates_only_general_values_and_saves_without_rewriting_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy.json");
        let common = dir.path().join("buddy").join("general.json");
        let contents = br#"{"language":"ru","ai":{"enabled":true,"api_key":"test-only","provider":"codex"},"port":4321,"token":"legacy-token"}"#;
        fs::write(&legacy, contents).unwrap();
        let ctx = egui::Context::default();
        let mut settings =
            GeneralSettings::from_paths(&ctx, Some(common.clone()), Some(legacy.clone()));
        assert_eq!(hosted_language(&ctx), Some(Language::Russian));
        assert_eq!(settings.ai_config().provider, AiProvider::Codex);
        assert!(settings.ai_config().enabled);
        assert!(!common.exists());
        let next = Preferences {
            language: Language::Japanese,
            ..settings.saved.clone()
        };
        assert!(settings.save(next));
        let migrated: serde_json::Value =
            serde_json::from_slice(&fs::read(&common).unwrap()).unwrap();
        assert_eq!(migrated["language"], "ja");
        assert!(migrated.get("token").is_none());
        assert!(migrated.get("port").is_none());
        assert_eq!(fs::read(&legacy).unwrap(), contents);
        let reopened = GeneralSettings::from_paths(&ctx, Some(common), Some(legacy));
        assert_eq!(reopened.saved.language, Language::Japanese);
        assert_eq!(reopened.ai_config().provider, AiProvider::Codex);
    }

    #[test]
    fn old_common_settings_adopt_legacy_developer_mode_without_turning_it_off() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy.json");
        let common = dir.path().join("general.json");
        let endpoint = iroh::SecretKey::generate().public().to_string();
        fs::write(
            &legacy,
            serde_json::to_vec(&serde_json::json!({"dev_mode":true,"report_endpoint":endpoint}))
                .unwrap(),
        )
        .unwrap();
        fs::write(&common, br#"{"language":"ru"}"#).unwrap();
        let ctx = egui::Context::default();
        let mut settings =
            GeneralSettings::from_paths(&ctx, Some(common.clone()), Some(legacy.clone()));
        assert_eq!(settings.developer_mode(), Some(true));
        assert_eq!(settings.report_endpoint(), endpoint);
        assert!(settings.set_developer_mode(true));
        assert_eq!(
            GeneralSettings::from_paths(&ctx, Some(common), Some(legacy)).developer_mode(),
            Some(true)
        );
    }

    #[test]
    fn malformed_dota_config_cannot_disable_general() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("legacy.json");
        let common = dir.path().join("general.json");
        fs::write(&legacy, "broken").unwrap();
        let ctx = egui::Context::default();
        let mut settings =
            GeneralSettings::from_paths(&ctx, Some(common.clone()), Some(legacy.clone()));
        assert!(!settings.active);
        assert!(settings.save(Preferences {
            language: Language::Russian,
            ..Default::default()
        }));
        assert!(settings.active);
        assert!(common.exists());
        assert_eq!(fs::read_to_string(legacy).unwrap(), "broken");
    }

    #[test]
    fn malformed_common_preferences_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("general.json");
        fs::write(&path, "broken").unwrap();
        let ctx = egui::Context::default();
        let mut settings = GeneralSettings::from_paths(&ctx, Some(path.clone()), None);
        assert!(settings.load_failed);
        assert!(!settings.save(Preferences::default()));
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}
