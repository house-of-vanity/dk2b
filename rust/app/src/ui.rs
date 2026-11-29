//! Native desktop and external overlay. Neither window touches the game process.
mod party;
mod settings;
mod timeline;
mod toasts;
mod tray;
use crate::i18n::{self, Language, diagnostic, lang, tr};
use tray::{Tray, create_tray};
macro_rules! localized_format {
    ($ui:expr, $en:literal, $ru:literal $(, $arg:expr)* $(,)?) => {
        match lang($ui) {
            Language::English => format!($en $(, $arg)*),
            Language::Russian => format!($ru $(, $arg)*),
        }
    };
}
mod archive_overlay;
mod mini_overlay;
mod reports;
use crate::history_row::{clock_label, hero_name};
use crate::model::{
    AiConfig, ClientCommand, MatchDetail, MatchSelection, ReviewCursor, UiSnapshot,
};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct OverlayPrefs {
    opacity: f32,
    position: [f32; 2],
    compact: bool,
}
impl Default for OverlayPrefs {
    fn default() -> Self {
        Self {
            opacity: 0.78,
            position: [30.0, 70.0],
            compact: false,
        }
    }
}

impl OverlayPrefs {
    fn overlay_width(&self) -> f32 {
        if self.compact { 224.0 } else { 360.0 }
    }

    fn panel_margin(&self) -> f32 {
        if self.compact { 5.0 } else { 12.0 }
    }
}

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use tray_icon::menu::MenuEvent;

const GREEN: Color32 = Color32::from_rgb(104, 221, 170);
const MUTED: Color32 = Color32::from_rgb(154, 169, 186);

struct PendingQuestion {
    id: String,
    question: String,
    match_id: Option<i64>,
    cursor: Option<ReviewCursor>,
    sent: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Live,
    History,
    Settings,
}
struct BuddyApp {
    rx: crate::client::UiInbox,
    tx: Sender<ClientCommand>,
    snapshot: Option<std::sync::Arc<UiSnapshot>>,
    config: AiConfig,
    tab: Tab,
    party_ui: party::PartyUi,
    pending_language: Option<Language>,
    overlay: bool,
    game_focus: crate::game_focus::GameFocus,
    overlay_viewport: Option<egui::ViewportId>,
    interactive: bool,
    quitting: bool,
    question: String,
    settings_ui: settings::State,
    report_ui: reports::State,
    live_chat_match: Option<i64>,
    review_target: Option<MatchSelection>,
    raw_snapshot_open: bool,
    archive_overlay: Option<archive_overlay::ArchiveOverlay>,
    seek_pending: bool,
    last_seek: Instant,
    pending_questions: Vec<PendingQuestion>,
    last_refresh: Instant,
    toasts: toasts::Toasts,
    _hotkeys: Option<GlobalHotKeyManager>,
    overlay_key: u32,
    interact_key: u32,
    tray: Option<Tray>,
    menu_events: Receiver<MenuEvent>,
    exit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    icons: crate::icons::Icons,
    chat_text: crate::chat_text::ChatText,
    prefs: OverlayPrefs,
    saved_prefs: OverlayPrefs,
    prefs_path: PathBuf,
    prefs_checked: Instant,
    overlay_controls: bool,
    overlay_chat: bool,
    overlay_size: egui::Vec2,
    visual_proof: bool,
    test_preview: bool,
    native_opacity: crate::native_overlay::Opacity,
}

pub fn run(
    rx: crate::client::UiInbox,
    tx: Sender<ClientCommand>,
    config: crate::config::Config,
    directory: PathBuf,
) -> eframe::Result {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if std::env::var_os("DOKA_UI_PREVIEW").is_some() {
                "dk2b — TEST PREVIEW"
            } else {
                "dk2b"
            })
            // Glow selects one GL configuration for every viewport from these
            // root options. Request alpha here as well as on the overlay, or
            // secondary windows can blend their panel onto an opaque backing.
            // The desktop's panels still paint their normal opaque background.
            .with_transparent(true)
            .with_inner_size([1100.0, 820.0])
            .with_min_inner_size([640.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    if std::env::args().any(|a| a == "--ui-proof") {
        options.viewport = options.viewport.with_position([40.0, 80.0]);
    }
    #[cfg(windows)]
    crate::native_overlay::root_wake::install(&mut options);
    eframe::run_native(
        "dk2b",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            crate::native_overlay::root_wake::register(cc);
            install_font(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let mut style = (*cc.egui_ctx.style()).clone();
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.visuals.panel_fill = Color32::from_rgb(18, 24, 33);
            style.visuals.window_fill = Color32::from_rgb(23, 31, 43);
            style.visuals.selection.bg_fill = Color32::from_rgb(36, 93, 81);
            cc.egui_ctx.set_style(style);
            Ok(Box::new(BuddyApp::new(
                rx,
                tx,
                config,
                directory,
                &cc.egui_ctx,
            )))
        }),
    )
}

impl BuddyApp {
    fn new(
        rx: crate::client::UiInbox,
        tx: Sender<ClientCommand>,
        config: crate::config::Config,
        directory: PathBuf,
        ctx: &egui::Context,
    ) -> Self {
        rx.attach(ctx);
        let mut toasts = toasts::Toasts::default();
        let show = HotKey::new(Some(Modifiers::ALT), Code::KeyD);
        let interact = HotKey::new(Some(Modifiers::ALT), Code::KeyI);
        let hotkeys = match GlobalHotKeyManager::new() {
            Ok(manager) => {
                if let Err(error) = manager.register(show) {
                    toasts.warning(format!("Alt+D unavailable: {error}"));
                }
                if let Err(error) = manager.register(interact) {
                    toasts.warning(format!("Alt+I unavailable: {error}"));
                }
                Some(manager)
            }
            Err(error) => {
                toasts.warning(format!("Global hotkeys unavailable: {error}"));
                None
            }
        };
        i18n::install(ctx, config.language);
        let tray = match create_tray(config.language) {
            Ok(tray) => Some(tray),
            Err(error) => {
                toasts.warning(format!(
                    "Tray unavailable: {error}. Closing the window will minimize it."
                ));
                None
            }
        };
        let prefs_path = directory.join("ui.json");
        let mut prefs: OverlayPrefs = std::fs::read(&prefs_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if cfg!(windows) && prefs.opacity < 0.15 {
            prefs.opacity = 0.7;
        }
        prefs.opacity = if prefs.opacity.is_finite() {
            prefs
                .opacity
                .clamp(if cfg!(windows) { 0.2 } else { 0.0 }, 1.0)
        } else {
            0.78
        };
        if !prefs.position.iter().all(|n| n.is_finite()) {
            prefs.position = [30.0, 70.0];
        }
        let visual_proof = std::env::args().any(|a| a == "--ui-proof");
        if visual_proof {
            prefs.opacity = 0.35;
            prefs.position = [80.0, 160.0];
        }
        let ai = config.ai.clone();
        let (menu_tx, menu_events) = std::sync::mpsc::channel();
        let exit_requested = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(tray) = &tray {
            let show = tray.show.clone();
            let quit = tray.quit.clone();
            let ctx = ctx.clone();
            let commands = tx.clone();
            let exit = exit_requested.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                if event.id == show {
                    crate::native_overlay::desktop_window(false);
                    ctx.send_viewport_cmd_to(
                        egui::ViewportId::ROOT,
                        egui::ViewportCommand::Visible(true),
                    );
                    ctx.send_viewport_cmd_to(
                        egui::ViewportId::ROOT,
                        egui::ViewportCommand::Minimized(false),
                    );
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                } else if event.id == quit {
                    exit.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = commands.send(ClientCommand::Shutdown);
                    crate::native_overlay::desktop_window(true);
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                }
                let _ = menu_tx.send(event);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                #[cfg(windows)]
                crate::native_overlay::root_wake::wake();
            }));
        }
        let overlay_size = egui::vec2(
            prefs.overlay_width(),
            if prefs.compact { 80.0 } else { 300.0 },
        );
        Self {
            rx,
            tx,
            snapshot: None,
            config: ai,
            tab: Tab::Live,
            party_ui: Default::default(),
            pending_language: None,
            overlay: visual_proof,
            game_focus: Default::default(),
            overlay_viewport: None,
            interactive: false,
            quitting: false,
            question: String::new(),
            settings_ui: Default::default(),
            report_ui: Default::default(),
            live_chat_match: None,
            review_target: None,
            raw_snapshot_open: false,
            archive_overlay: None,
            seek_pending: false,
            last_seek: Instant::now(),
            pending_questions: Vec::new(),
            last_refresh: Instant::now() - Duration::from_secs(5),
            toasts,
            _hotkeys: hotkeys,
            overlay_key: show.id(),
            interact_key: interact.id(),
            tray,
            menu_events,
            exit_requested,
            icons: crate::icons::Icons::new(config),
            chat_text: crate::chat_text::ChatText::new(directory.join("knowledge")),
            saved_prefs: prefs.clone(),
            prefs,
            prefs_path,
            prefs_checked: Instant::now(),
            overlay_controls: false,
            overlay_chat: false,
            overlay_size,
            visual_proof,
            test_preview: std::env::var_os("DOKA_UI_PREVIEW").is_some(),
            native_opacity: Default::default(),
        }
    }

    fn send(&mut self, command: ClientCommand) {
        if self.tx.send(command).is_err() {
            self.toasts.error("Daemon connection worker stopped".into());
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let batch = self.rx.take();
        if let Some(snapshot) = batch.snapshot {
            self.report_updates(&snapshot, ctx);
            if snapshot.ai_settings_saved {
                self.toasts
                    .success("AI settings saved", "Настройки ИИ сохранены");
            }
            if self.settings_ui.name_saved(&snapshot.party.nickname) {
                self.toasts.success("Nickname saved", "Никнейм сохранён");
            }
            if let (Some(window), Some(run)) = (&mut self.archive_overlay, &snapshot.replay_run) {
                window.receive(run);
            }
            if snapshot.health.db_path.is_empty() && snapshot.error.is_some() {
                if let (Some(window), Some(error)) = (&mut self.archive_overlay, &snapshot.error) {
                    window.interrupted(error);
                }
                if let Some(error) = snapshot.error {
                    self.toasts.error(error);
                }
                if let Some(current) = &mut self.snapshot {
                    for member in &mut std::sync::Arc::make_mut(current).teammates {
                        member.stale = true;
                    }
                }
                return;
            }
            if let Some(id) = snapshot.live_match_id {
                self.live_chat_match = Some(id);
            }
            if let Some(error) = &snapshot.error {
                self.toasts.error(error.clone());
                if self.question.is_empty()
                    && let Some(pending) = self.pending_questions.first()
                {
                    self.question = pending.question.clone();
                }
                self.pending_questions.clear();
            }
            self.pending_questions
                .retain(|p| !snapshot.ai_requests.iter().any(|r| r.id == p.id));
            if snapshot.protocol_version >= 5 {
                if self.pending_language == Some(snapshot.language) || snapshot.error.is_some() {
                    self.pending_language = None;
                }
                if self.pending_language.is_none() {
                    self.apply_language(ctx, snapshot.language);
                }
            }
            if snapshot.protocol_version < crate::model::PROTOCOL_VERSION
                && self
                    .snapshot
                    .as_ref()
                    .is_none_or(|s| s.protocol_version != snapshot.protocol_version)
            {
                self.toasts.warning(
                    "An older daemon is running. Quit the agent and launch the updated binary."
                        .into(),
                );
            }
            self.snapshot = Some(std::sync::Arc::new(snapshot));
        }
        if let (Some(update), Some(current)) = (batch.team, &mut self.snapshot)
            && update.match_id == current.live_match_id
        {
            std::sync::Arc::make_mut(current).teammates = update.teammates;
        }
        if let (Some(update), Some(current)) = (batch.live, &mut self.snapshot)
            && update.match_id == current.live_match_id
        {
            let current = std::sync::Arc::make_mut(current);
            if let Some(received) = update.last_received {
                current.health.last_received = Some(received);
            }
            current.live = update.live;
            current.metrics = update.metrics;
            current.farm = update.farm;
            current.overlay_plan = update.plan;
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.send(ClientCommand::Shutdown);
        self.quitting = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    fn toggle_overlay_input(&mut self) {
        self.overlay = true;
        self.interactive = !self.interactive;
        self.overlay_controls = false;
    }

    fn native_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state != HotKeyState::Pressed {
                continue;
            }
            if event.id == self.overlay_key {
                self.overlay = !self.overlay;
            }
            if event.id == self.interact_key {
                self.toggle_overlay_input();
            }
        }
        while let Ok(event) = self.menu_events.try_recv() {
            if let Some(tray) = &self.tray {
                if event.id == tray.show {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                } else if event.id == tray.overlay {
                    self.overlay = !self.overlay;
                } else if event.id == tray.interactive {
                    self.toggle_overlay_input();
                } else if event.id == tray.quit {
                    self.quit(ctx);
                }
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        if self.test_preview {
            ui.colored_label(
                Color32::YELLOW,
                tr(
                    ui,
                    "TEST PREVIEW · synthetic data; demonstration text is not an AI response",
                    "Тестовый режим · показаны примеры игровых данных и текста",
                ),
            );
        }
        ui.horizontal(|ui| {
            ui.heading(RichText::new("DK2B").color(GREEN));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(localized_format!(
                        ui,
                        "{} Quit agent",
                        "{} Выйти",
                        crate::phosphor::glyph("sign-out")
                    ))
                    .clicked()
                {
                    self.quit(ui.ctx());
                }
                if ui
                    .button(if self.overlay {
                        tr(ui, "Disable game overlay", "Выключить оверлей")
                    } else {
                        tr(ui, "Enable game overlay", "Включить оверлей")
                    })
                    .clicked()
                {
                    self.overlay = !self.overlay;
                }
                self.overlay_input_control(ui);
            });
        });
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.tab,
                Tab::Live,
                localized_format!(
                    ui,
                    "{} Live match",
                    "{} Текущий матч",
                    crate::phosphor::glyph("lightning")
                ),
            );
            ui.selectable_value(
                &mut self.tab,
                Tab::History,
                localized_format!(
                    ui,
                    "{} Saved matches",
                    "{} История матчей",
                    crate::phosphor::glyph("clock-counter-clockwise")
                ),
            );
            ui.selectable_value(
                &mut self.tab,
                Tab::Settings,
                localized_format!(
                    ui,
                    "{} Settings",
                    "{} Настройки",
                    crate::phosphor::glyph("gear")
                ),
            );
            if self.tab == Tab::History
                && let Some(mut recording) = self.snapshot.as_ref().map(|s| s.health.recording)
            {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .checkbox(&mut recording, tr(ui, "Record", "Запись"))
                        .changed()
                    {
                        self.send(ClientCommand::SetRecording(recording));
                    }
                });
            }
        });
        if let Some(snapshot) = &self.snapshot
            && self.tab == Tab::Live
        {
            ui.separator();
            let mut recording = snapshot.health.recording;
            ui.horizontal(|ui| {
                ui.colored_label(
                    if recording { GREEN } else { Color32::YELLOW },
                    if recording {
                        tr(ui, "● Recording enabled", "● Запись включена")
                    } else {
                        tr(ui, "● Recording paused", "● Запись приостановлена")
                    },
                );
                ui.label(localized_format!(
                    ui,
                    "Received {} · Saved {} · Ignored {}",
                    "Получено {} · Сохранено {} · Пропущено {}",
                    snapshot.health.received,
                    snapshot.health.saved,
                    snapshot.health.ignored
                ));
                if ui
                    .checkbox(&mut recording, tr(ui, "Record", "Запись"))
                    .changed()
                {
                    let _ = self.tx.send(ClientCommand::SetRecording(recording));
                }
            });
            ui.label(RichText::new(diagnostic(lang(ui), &snapshot.health.message)).color(MUTED));
            if let Some(last) = snapshot.health.last_received {
                let age = (crate::model::now_ms() - last).max(0) / 1000;
                ui.label(
                    RichText::new(localized_format!(
                        ui,
                        "Last GSI packet {age}s ago",
                        "Последний пакет GSI — {age} с назад"
                    ))
                    .color(if age >= 20 { Color32::YELLOW } else { MUTED }),
                );
            }
        } else if self.snapshot.is_none() {
            ui.label(tr(
                ui,
                "Connecting to local agent…",
                "Подключение к агенту…",
            ));
        }
        ui.separator();
    }

    fn live_hud(&mut self, ui: &mut egui::Ui) {
        ui.set_max_width(370.0);
        self.dashboard(ui, true);
        if self.snapshot.as_ref().is_some_and(|s| s.live.is_some()) {
            ui.separator();
            ui.collapsing(
                tr(ui, "Hero stats and inventory", "Герой и инвентарь"),
                |ui| {
                    crate::hud::render(
                        ui,
                        self.snapshot.as_ref().and_then(|s| s.live.as_ref()),
                        self.snapshot.as_ref().map(|s| &s.health),
                        &mut self.icons,
                        1.0,
                        false,
                        &self.chat_text,
                    );
                },
            );
        }
    }

    fn dashboard(&mut self, ui: &mut egui::Ui, interactive: bool) {
        if let Some(command) = crate::overlay_dashboard::show(
            ui,
            self.snapshot.as_deref(),
            &mut self.icons,
            &self.chat_text,
            interactive,
        ) {
            self.send(command);
        }
    }

    fn shared_live(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() >= 760.0 {
            ui.columns(2, |columns| {
                egui::ScrollArea::vertical()
                    .id_salt("live_hud")
                    .show(&mut columns[0], |ui| self.live_hud(ui));
                self.chat_panel(&mut columns[1], self.live_chat_match, false, None);
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("narrow_live")
                .show(ui, |ui| {
                    ui.scope(|ui| self.live_hud(ui));
                    ui.separator();
                    self.chat_panel(ui, self.live_chat_match, false, None);
                });
        }
    }

    fn chat_question(&mut self, ui: &mut egui::Ui, id: &str, text: &str) {
        let message = ui.make_persistent_id(("question", id));
        ui.scope(|ui| {
            ui.visuals_mut().override_text_color = Some(GREEN);
            self.chat_text.show(ui, &mut self.icons, message, text);
        });
    }

    fn chat_panel(
        &mut self,
        ui: &mut egui::Ui,
        match_id: Option<i64>,
        compact: bool,
        review: Option<&MatchDetail>,
    ) {
        let snapshot = self.snapshot.clone();
        let mut jobs = snapshot
            .as_ref()
            .map(|s| {
                s.ai_requests
                    .iter()
                    .filter(|r| r.match_id == match_id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let busy = jobs.iter().any(|r| r.active())
            || self
                .pending_questions
                .iter()
                .any(|p| p.match_id == match_id);
        let available = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.protocol_version >= 3);
        let cursor = review
            .filter(|d| {
                d.packet_id > 0
                    && self
                        .review_target
                        .is_none_or(|t| t.id == d.summary.id && t.clock == d.requested_clock)
            })
            .map(|d| ReviewCursor {
                packet_id: d.packet_id,
                requested_clock: d.requested_clock,
            });
        let ai_enabled = snapshot
            .as_ref()
            .filter(|s| s.protocol_version >= 4)
            .map_or(self.config.enabled, |s| s.overlay_ai_enabled);
        let can_send = ai_enabled && !busy && available && (review.is_none() || cursor.is_some());
        if compact && jobs.len() > 1 {
            jobs.drain(..jobs.len() - 1);
        }
        ui.horizontal(|ui| {
            ui.strong(tr(ui, "AI", "ИИ"));
            ui.label(
                RichText::new(match match_id {
                    Some(id) => match review.and_then(|d| d.clock) {
                        Some(clock) => localized_format!(
                            ui,
                            "Match #{id} · {}",
                            "Матч №{id} · {}",
                            clock_label(clock)
                        ),
                        None => localized_format!(ui, "Match #{id}", "Матч №{id}"),
                    },
                    None => tr(ui, "No match selected", "Матч не выбран").into(),
                })
                .size(11.0)
                .color(MUTED),
            );
        });
        let pinned_composer = if review.is_some() {
            let mut footer = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("review_composer", match_id))
                    .max_rect(ui.available_rect_before_wrap())
                    .layout(egui::Layout::bottom_up(egui::Align::Min)),
            );
            self.chat_composer(&mut footer, match_id, cursor, can_send, ai_enabled);
            Some(footer.min_rect())
        } else {
            None
        };
        let chat_height = if compact {
            let monitor = ui
                .ctx()
                .input(|i| i.viewport().monitor_size)
                .map_or(1080.0, |s| s.y);
            420.0_f32.min((monitor - self.prefs.position[1] - 125.0).max(200.0))
        } else if let Some(footer) = pinned_composer {
            (footer.top() - ui.available_rect_before_wrap().top() - ui.spacing().item_spacing.y)
                .max(0.0)
        } else {
            (ui.available_height() - 100.0).max(120.0)
        };
        conversation_area(
            ui,
            egui::Id::new(("ai_jobs", match_id, compact)),
            chat_height,
            compact,
            |ui| {
                if jobs.is_empty() && !busy {
                    ui.label(
                        RichText::new(tr(ui, "Ask about this match", "Задайте вопрос о матче"))
                            .color(MUTED),
                    );
                }
                for job in &jobs {
                    if job.history_end_packet_id.is_some()
                        && let Some(time) = job.anchor_clock
                    {
                        ui.weak(localized_format!(
                            ui,
                            "Snapshot {}",
                            "Снимок {}",
                            clock_label(time)
                        ));
                    }
                    self.chat_question(ui, &job.id, &job.question);
                    if !job.answer.is_empty() {
                        let message = ui.make_persistent_id(("answer", &job.id));
                        self.chat_text
                            .show(ui, &mut self.icons, message, &job.answer);
                    }
                    if job.active() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            let seconds = (crate::model::now_ms() - job.created_at).max(0) / 1000;
                            ui.label(
                                RichText::new(format!("{}:{:02}", seconds / 60, seconds % 60))
                                    .size(11.0)
                                    .color(MUTED),
                            );
                            if (!compact || self.interactive)
                                && ui.small_button(tr(ui, "Cancel", "Отменить")).clicked()
                            {
                                self.send(ClientCommand::CancelAi {
                                    request_id: job.id.clone(),
                                });
                            }
                        });
                    }
                    if let Some(error) = &job.error {
                        ui.label(
                            RichText::new(diagnostic(lang(ui), error)).color(Color32::LIGHT_RED),
                        );
                    }
                    if matches!(job.status.as_str(), "failed" | "interrupted" | "cancelled")
                        && (!compact || self.interactive)
                        && ui
                            .add_enabled(
                                ai_enabled && !busy && available,
                                egui::Button::new(localized_format!(
                                    ui,
                                    "{} Retry",
                                    "{} Повторить",
                                    crate::phosphor::glyph("arrow-clockwise")
                                ))
                                .small(),
                            )
                            .clicked()
                    {
                        self.send(ClientCommand::RetryAi {
                            request_id: job.id.clone(),
                        });
                    }
                    if !compact
                        && let Some(trace) = job.tool_trace.as_array().filter(|t| !t.is_empty())
                    {
                        egui::CollapsingHeader::new(localized_format!(
                            ui,
                            "Context and tools: {} steps",
                            "Контекст и инструменты · шагов: {}",
                            trace.len()
                        ))
                        .id_salt(&job.id)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(160.0)
                                .show(ui, |ui| {
                                    for step in trace {
                                        ui.label(i18n::tool_name(
                                            lang(ui),
                                            step["name"].as_str().unwrap_or("tool"),
                                        ));
                                        if step["name"] == "automatic_context" {
                                            ui.label(localized_format!(
                                                ui,
                                                "Provider: {} · Context: {} bytes · Rounds: {}",
                                                "Провайдер: {} · Контекст: {} байт · Обращений: {}",
                                                step["provider"],
                                                step["prompt_bytes"],
                                                step["rounds"]
                                            ));
                                        } else {
                                            ui.monospace(
                                                serde_json::to_string_pretty(
                                                    step.get("result").unwrap_or(step),
                                                )
                                                .unwrap_or_default()
                                                .chars()
                                                .take(6000)
                                                .collect::<String>(),
                                            );
                                        }
                                    }
                                });
                        });
                    }
                    ui.add_space(5.0);
                }
                self.pending_question(ui, match_id);
            },
        );
        if let Some(footer) = pinned_composer {
            ui.advance_cursor_after_rect(footer);
        } else {
            if !compact || self.interactive {
                self.chat_composer(ui, match_id, cursor, can_send, ai_enabled);
            }
        }
    }

    fn pending_question(&mut self, ui: &mut egui::Ui, match_id: Option<i64>) {
        if let Some(pending) = self
            .pending_questions
            .iter()
            .find(|p| p.match_id == match_id)
        {
            let id = pending.id.clone();
            let question = pending.question.clone();
            let saved_cursor = pending.cursor;
            let delayed = pending.sent.elapsed() > Duration::from_secs(15);
            self.chat_question(ui, &id, &question);
            ui.label(if delayed {
                tr(
                    ui,
                    "No acknowledgement from the agent. The question is retained as a draft.",
                    "Агент пока не подтвердил получение. Вопрос сохранён как черновик.",
                )
            } else {
                tr(ui, "Submitting…", "Отправка…")
            });
            if delayed
                && ui
                    .small_button(tr(ui, "Resubmit", "Отправить ещё раз"))
                    .clicked()
            {
                self.send(ClientCommand::AskAi {
                    question,
                    match_id,
                    request_id: Some(id),
                    cursor: saved_cursor,
                });
            }
        }
    }

    fn chat_composer(
        &mut self,
        ui: &mut egui::Ui,
        match_id: Option<i64>,
        cursor: Option<ReviewCursor>,
        can_send: bool,
        ai_enabled: bool,
    ) {
        ui.horizontal(|ui| {
            let response = ui.add_enabled(
                can_send,
                egui::TextEdit::singleline(&mut self.question)
                    .hint_text(tr(ui, "Ask about this match…", "Вопрос об этом матче…"))
                    .desired_width((ui.available_width() - 65.0).max(80.0)),
            );
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .add_enabled(
                    can_send,
                    egui::Button::new(crate::phosphor::glyph("arrow-up")),
                )
                .clicked()
                || enter)
                && !self.question.trim().is_empty()
                && can_send
            {
                let question = std::mem::take(&mut self.question).trim().to_owned();
                let request_id = uuid::Uuid::new_v4().to_string();
                self.pending_questions.push(PendingQuestion {
                    id: request_id.clone(),
                    question: question.clone(),
                    match_id,
                    cursor,
                    sent: Instant::now(),
                });
                self.send(ClientCommand::AskAi {
                    question,
                    match_id,
                    request_id: Some(request_id),
                    cursor,
                });
            }
        });
        if !ai_enabled {
            ui.label(
                RichText::new(tr(
                    ui,
                    "AI disabled — configure it in Settings",
                    "ИИ выключен. Включите его в настройках.",
                ))
                .size(11.0)
                .color(MUTED),
            );
        }
    }

    fn review_timeline(&mut self, ui: &mut egui::Ui, detail: &MatchDetail) {
        let target = self.review_target.get_or_insert(MatchSelection {
            id: detail.summary.id,
            clock: detail.requested_clock,
        });
        let before = target.clock;
        let dragging = timeline(ui, detail, &mut target.clock);
        self.seek_pending |= before != target.clock;
        if self.seek_pending
            && (!dragging || self.last_seek.elapsed() >= Duration::from_millis(150))
        {
            let command = target.command();
            self.send(command);
            self.seek_pending = false;
            self.last_seek = Instant::now();
        }
    }

    fn history(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            ui.spinner();
            return;
        };
        if snapshot.matches.is_empty() {
            ui.label(tr(
                ui,
                "No recorded matches yet.",
                "Сохранённых матчей пока нет.",
            ));
            return;
        }
        if self.review_target.is_none() && snapshot.selected.is_none() {
            let target = MatchSelection {
                id: snapshot.matches[0].id,
                clock: None,
            };
            self.review_target = Some(target);
            self.send(target.command());
        }
        let height = ui.available_height();
        let sidebar = 288.0_f32.min(ui.available_width() * 0.32);
        let layout = egui::Layout::top_down(egui::Align::Min);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(sidebar, height), layout, |ui| {
                ui.set_width(sidebar);
                self.match_list(ui, &snapshot);
            });
            ui.separator();
            ui.allocate_ui_with_layout(ui.available_size(), layout, |ui| {
                let detail = snapshot
                    .selected
                    .as_ref()
                    .filter(|d| self.review_target.is_none_or(|t| t.id == d.summary.id));
                if let Some(detail) = detail {
                    self.review_match(ui, detail);
                } else {
                    ui.centered_and_justified(|ui| {
                        if self.review_target.is_some() {
                            ui.spinner();
                        } else {
                            ui.label(tr(
                                ui,
                                "Select a recording to review or discuss it.",
                                "Выберите матч для просмотра и обсуждения.",
                            ));
                        }
                    });
                }
            });
        });
    }

    fn match_list(&mut self, ui: &mut egui::Ui, snapshot: &UiSnapshot) {
        ui.horizontal(|ui| {
            ui.strong(tr(ui, "Saved matches", "История матчей"));
            ui.weak(snapshot.matches.len().to_string());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(crate::phosphor::glyph("arrow-clockwise"))
                    .on_hover_text(tr(ui, "Refresh", "Обновить"))
                    .clicked()
                {
                    self.send(ClientCommand::Refresh);
                }
            });
        });
        let selected = self
            .review_target
            .map(|t| t.id)
            .or_else(|| snapshot.selected.as_ref().map(|m| m.summary.id));
        egui::ScrollArea::vertical()
            .id_salt("history_sidebar")
            .show_rows(
                ui,
                crate::history_row::HEIGHT,
                snapshot.matches.len(),
                |ui, range| {
                    for game in &snapshot.matches[range] {
                        if crate::history_row::show(
                            ui,
                            game,
                            selected == Some(game.id),
                            snapshot.live_match_id == Some(game.id),
                            &mut self.icons,
                            &self.chat_text,
                        ) {
                            let target = MatchSelection {
                                id: game.id,
                                clock: None,
                            };
                            self.review_target = Some(target);
                            self.seek_pending = false;
                            self.send(target.command());
                        }
                    }
                },
            );
    }

    fn review_match(&mut self, ui: &mut egui::Ui, detail: &MatchDetail) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            let recording = ui.strong(localized_format!(
                ui,
                "Match #{}",
                "Матч №{}",
                detail.summary.id
            ));
            if !detail.summary.dota_match_id.starts_with("local:") {
                recording.on_hover_text(localized_format!(
                    ui,
                    "Dota match ID: {}",
                    "ID матча Dota: {}",
                    detail.summary.dota_match_id
                ));
            }
            ui.weak(localized_format!(
                ui,
                "{} packets",
                "Пакетов: {}",
                detail.summary.packets
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(tr(ui, "Raw snapshot", "Исходные данные"))
                    .clicked()
                {
                    self.raw_snapshot_open = true;
                }
                let supported = self.selected_cursor_ready(detail)
                    && self.snapshot.as_ref().is_some_and(|snapshot| {
                        snapshot.protocol_version >= crate::model::PROTOCOL_VERSION
                    });
                self.report_button(ui, detail, supported);
                if ui
                    .add_enabled(
                        supported,
                        egui::Button::new(tr(ui, "Archive overlay", "Архивный оверлей")).small(),
                    )
                    .clicked()
                {
                    self.open_archive_overlay(ui.ctx(), detail);
                }
            });
        });
        self.review_timeline(ui, detail);
        ui.separator();
        crate::hud::archive(ui, &detail.latest, &mut self.icons, &self.chat_text);
        crate::overlay_dashboard::teammates(
            ui,
            &detail.teammates,
            detail.requested_clock.or(detail.clock),
            &mut self.icons,
            &self.chat_text,
        );
        ui.separator();
        self.chat_panel(ui, Some(detail.summary.id), false, Some(detail));

        if self.raw_snapshot_open {
            egui::Window::new(tr(ui, "Raw snapshot", "Исходные данные"))
                .id(egui::Id::new("raw_snapshot_inspector"))
                .open(&mut self.raw_snapshot_open)
                .default_size([520.0, 360.0])
                .scroll([true, true])
                .show(ui.ctx(), |ui| {
                    ui.label(
                        egui::RichText::new(localized_format!(
                            ui,
                            "Match #{} · Packet #{}",
                            "Матч №{} · Пакет №{}",
                            detail.summary.id,
                            detail.packet_id
                        ))
                        .strong(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                serde_json::to_string_pretty(&detail.latest).unwrap_or_default(),
                            )
                            .monospace(),
                        )
                        .extend(),
                    );
                });
        }
    }

    fn apply_language(&mut self, ctx: &egui::Context, language: Language) {
        if i18n::current(ctx) != language {
            i18n::install(ctx, language);
            if let Some(tray) = &self.tray {
                tray.set_language(language);
            }
            ctx.request_repaint();
        }
    }

    fn opacity_control(ui: &mut egui::Ui, opacity: &mut f32) {
        let mut transparency = (1.0 - *opacity) * 100.0;
        if ui
            .add(
                egui::Slider::new(
                    &mut transparency,
                    0.0..=if cfg!(windows) { 80.0 } else { 100.0 },
                )
                .text(if cfg!(windows) {
                    tr(ui, "Widget transparency", "Прозрачность виджета")
                } else {
                    tr(ui, "Background transparency", "Прозрачность фона")
                })
                .suffix("%")
                .integer(),
            )
            .changed()
        {
            *opacity = 1.0 - transparency / 100.0;
        }
    }

    fn overlay_input_control(&mut self, ui: &mut egui::Ui) {
        let response = ui.checkbox(
            &mut self.interactive,
            tr(ui, "Use mouse in overlay", "Управлять оверлеем мышью"),
        );
        if response.changed() {
            self.overlay_controls = false;
        }
        response.on_hover_text(tr(
            ui,
            "Turn off to use the mouse in Dota. Alt+I switches between game and overlay.",
            "Выключите, чтобы управлять игрой. Alt+I переключает мышь между игрой и оверлеем.",
        ));
    }

    fn overlay_controls_popup(&mut self, ui: &mut egui::Ui) {
        let anchor =
            ui.small_button("···")
                .on_hover_text(tr(ui, "Overlay settings", "Настройки оверлея"));
        if anchor.clicked() {
            self.overlay_controls = !self.overlay_controls;
        }
        let popup = egui::Popup::from_response(&anchor)
            .id(anchor.id.with("overlay_settings"))
            .open_bool(&mut self.overlay_controls)
            .align(egui::emath::RectAlign::BOTTOM_END)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(2.0)
            .frame(egui::Frame::popup(ui.style()).inner_margin(5))
            .width(260.0)
            .show(|ui| {
                ui.set_width(260.0);
                ui.spacing_mut().slider_width = 78.0;
                Self::opacity_control(ui, &mut self.prefs.opacity);
                ui.add(
                    egui::Button::new(tr(ui, "Return mouse to game", "Вернуть мышь в игру"))
                        .shortcut_text("Alt+I")
                        .min_size(egui::vec2(ui.available_width(), 19.0)),
                )
                .clicked()
            });
        if popup.is_some_and(|p| p.inner) {
            self.interactive = false;
            self.overlay_controls = false;
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    fn persist_prefs(&mut self) {
        if self.prefs == self.saved_prefs {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let temporary = self
                .prefs_path
                .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
            std::fs::write(&temporary, serde_json::to_vec_pretty(&self.prefs)?)?;
            std::fs::rename(temporary, &self.prefs_path)?;
            Ok(())
        })();
        match result {
            Ok(()) => self.saved_prefs = self.prefs.clone(),
            Err(e) => self.toasts.error(format!("Overlay settings: {e}")),
        }
    }

    fn overlay_panel(&mut self, ctx: &egui::Context) -> f32 {
        let opacity = crate::native_overlay::paint_opacity(self.prefs.opacity);
        let content_width = self.prefs.overlay_width() - 2.0 * self.prefs.panel_margin() - 1.4;
        let panel = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::hud::tint([12, 19, 28], opacity))
                    .stroke(egui::Stroke::new(
                        0.7_f32,
                        crate::hud::tint([82, 112, 137], opacity),
                    ))
                    .corner_radius(crate::native_overlay::CORNER_RADIUS)
                    .inner_margin(self.prefs.panel_margin()),
            )
            .show(ctx, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                ui.allocate_ui_with_layout(
                    egui::vec2(content_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(content_width);
                        if self.prefs.compact {
                            self.compact_overlay(ui);
                        } else {
                            self.overlay_content(ui);
                        }
                    },
                )
                .response
                .rect
                .height()
            });
        if self.interactive
            && !self.overlay_controls
            && let Some(pos) = ctx.input(|i| {
                (i.pointer.primary_pressed() && i.pointer.primary_down())
                    .then(|| i.pointer.press_origin())
                    .flatten()
            })
            && panel.response.rect.contains(pos)
            && ctx.layer_id_at(pos) == Some(panel.response.layer_id)
            && !ctx.is_using_pointer()
        {
            // Disabled controls still occupy their normal hit boxes, even though egui
            // cannot give them the press. Keep those boxes reserved for their controls.
            let under_pointer = ctx.interaction_snapshot(|s| s.contains_pointer.clone());
            let over_disabled_control = under_pointer.iter().any(|&id| {
                ctx.read_response(id)
                    .is_some_and(|r| !r.enabled() && r.sense.interactive())
            });
            if !over_disabled_control {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        panel.inner
    }

    fn overlay_content(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
        if !self.interactive {
            self.overlay_controls = false;
        }
        let title_text = self
            .snapshot
            .as_ref()
            .and_then(|s| s.live.as_ref())
            .and_then(|live| {
                let hero = live
                    .pointer("/hero/name")?
                    .as_str()?
                    .strip_prefix("npc_dota_hero_")?;
                let name = hero_name(hero, &self.chat_text, lang(ui));
                Some(format!("{name}   {}", crate::hud::game_clock(live)))
            })
            .unwrap_or_else(|| "DK2B".to_owned());
        ui.horizontal(|ui| {
            ui.label(RichText::new(title_text).size(12.0).color(GREEN).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.interactive {
                    if ui
                        .small_button("×")
                        .on_hover_text(tr(ui, "Hide · Alt+D", "Скрыть · Alt+D"))
                        .clicked()
                    {
                        self.overlay = false;
                    }
                    self.overlay_controls_popup(ui);
                    self.overlay_size_button(ui);
                    if ui
                        .small_button(if self.overlay_chat {
                            tr(ui, "Dashboard", "Обзор")
                        } else {
                            crate::phosphor::glyph("chat-circle")
                        })
                        .on_hover_text(if self.overlay_chat {
                            tr(ui, "Return to match dashboard", "К обзору матча")
                        } else {
                            tr(ui, "Open match chat", "Открыть чат матча")
                        })
                        .clicked()
                    {
                        self.overlay_chat = !self.overlay_chat;
                    }
                } else {
                    ui.label(
                        RichText::new(tr(ui, "Alt+I · Use overlay", "Alt+I · Управлять оверлеем"))
                            .size(10.0)
                            .color(MUTED),
                    );
                }
            });
        });
        ui.add_space(2.0);
        if self.overlay_chat {
            self.chat_panel(ui, self.live_chat_match, true, None);
        } else {
            self.dashboard(ui, self.interactive);
        }
    }
}

impl eframe::App for BuddyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self
            .exit_requested
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            self.quitting = true;
            self.overlay = false;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        self.receive(ctx);
        self.native_events(ctx);
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.send(ClientCommand::Refresh);
            self.last_refresh = Instant::now();
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            let can_hide = self.tray.is_some();
            ctx.send_viewport_cmd(if can_hide {
                egui::ViewportCommand::Visible(false)
            } else {
                egui::ViewportCommand::Minimized(true)
            });
        }
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            if self.visual_proof {
                ui.horizontal(|ui| {
                    ui.heading(tr(
                        ui,
                        "dk2b · native transparency proof",
                        "dk2b · проверка прозрачности",
                    ));
                    if ui
                        .button(tr(ui, "Quit preview", "Закрыть просмотр"))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                    }
                });
            } else {
                self.top_bar(ui);
            }
        });
        if !self.visual_proof
            && let Some(snapshot) = self.snapshot.clone()
            && let Some(command) = self.party_ui.footer(ctx, &snapshot.party, &mut self.icons)
        {
            self.send(ClientCommand::Party(command));
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.visual_proof {
                let rect = ui.max_rect();
                for row in 0..40 {
                    for col in 0..60 {
                        let min = rect.min + egui::vec2(col as f32 * 24.0, row as f32 * 24.0);
                        let color = if (row + col) % 2 == 0 {
                            Color32::from_rgb(240, 175, 45)
                        } else {
                            Color32::from_rgb(35, 120, 210)
                        };
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(min, egui::vec2(24.0, 24.0)),
                            0.0,
                            color,
                        );
                    }
                }
                ui.label(
                    RichText::new(tr(
                        ui,
                        "TRANSPARENCY PROOF: checkerboard must remain visible behind the HUD",
                        "Проверка прозрачности: за оверлеем видна клетчатая подложка",
                    ))
                    .color(Color32::WHITE)
                    .strong(),
                );
                return;
            }
            match self.tab {
                Tab::Live => self.shared_live(ui),
                Tab::History => self.history(ui),
                Tab::Settings => {
                    egui::ScrollArea::vertical().show(ui, |ui| self.settings(ui));
                }
            }
        });
        self.chat_text.show_active_card(ctx, &mut self.icons);
        if self.archive_overlay.is_some() && !self.quitting {
            self.archive_viewport(ctx);
        }
        let enabled = self.overlay && !self.quitting;
        let show_overlay = if self.visual_proof || self.test_preview {
            enabled
        } else {
            self.game_focus.show_overlay(ctx, enabled)
        };
        if show_overlay {
            let mut builder = egui::ViewportBuilder::default()
                .with_title(crate::game_focus::OVERLAY_TITLE)
                .with_resizable(false)
                .with_decorations(false)
                .with_transparent(true)
                .with_always_on_top()
                .with_mouse_passthrough(!self.interactive)
                .with_active(false)
                .with_taskbar(false);
            let viewport = egui::ViewportId::from_hash_of("doka_overlay");
            #[cfg(target_os = "linux")]
            let viewport = {
                // Map the passive HUD as a dock so Xfwm leaves focus with Dota.
                // A separate, focusable viewport lets the game release its mouse
                // grab when the user explicitly switches to overlay controls.
                if self.interactive {
                    builder = builder.with_active(true);
                    egui::ViewportId::from_hash_of("doka_overlay_interactive")
                } else {
                    builder = builder.with_window_type(egui::X11WindowType::Dock);
                    viewport
                }
            };
            if self.overlay_viewport != Some(viewport) {
                builder = builder
                    .with_position(self.prefs.position)
                    .with_inner_size(self.overlay_size);
                self.overlay_viewport = Some(viewport);
            }
            ctx.show_viewport_immediate(viewport, builder, |ctx, _| {
                if let Err(e) = self
                    .native_opacity
                    .apply(self.prefs.opacity, ctx.pixels_per_point())
                {
                    self.toasts.error(format!("Windows transparency: {e}"));
                }
                if !self.visual_proof && !self.test_preview {
                    #[cfg(windows)]
                    if let Err(e) = self.native_opacity.confine_to_game() {
                        self.toasts.error(format!(
                            "{}: {e}",
                            i18n::current(ctx).pick("Overlay position", "Положение оверлея")
                        ));
                    }
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    crate::game_focus::confine_viewport(ctx);
                }
                if ctx.input(|input| input.viewport().close_requested()) {
                    self.overlay = false;
                }
                let compact = self.prefs.compact;
                let content_height = self.overlay_panel(ctx);
                if compact == self.prefs.compact {
                    let min_height = if compact { 32.0 } else { 85.0 };
                    let height = (content_height + 2.0 * self.prefs.panel_margin() + 1.4)
                        .ceil()
                        .clamp(min_height, 850.0);
                    let target = egui::vec2(self.prefs.overlay_width(), height);
                    if (target - self.overlay_size).abs().max_elem() >= 1.0 {
                        self.overlay_size = target;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
                    }
                }
                self.chat_text.show_active_card(ctx, &mut self.icons);
                if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                    self.prefs.position = [rect.min.x, rect.min.y];
                }
            });
        } else {
            #[cfg(target_os = "linux")]
            if self.overlay_viewport.is_some() {
                self.interactive = false;
            }
            self.overlay_viewport = None;
            self.overlay_controls = false;
            self.native_opacity = Default::default();
        }
        if self.prefs_checked.elapsed() > Duration::from_millis(600) {
            self.persist_prefs();
            self.prefs_checked = Instant::now();
        }
        self.toasts.show(ctx);
        // Native tray/hotkey events and socket snapshots must also be polled while hidden.
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        crate::native_overlay::root_wake::unregister();
        MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
        self.persist_prefs();
    }
}

fn timeline(ui: &mut egui::Ui, detail: &MatchDetail, target: &mut Option<f64>) -> bool {
    let Some([first, last]) = detail.clock_bounds else {
        ui.weak(tr(
            ui,
            "Game clock unavailable in this recording",
            "В записи нет игрового времени",
        ));
        return false;
    };
    let mut position = target.or(detail.clock).unwrap_or(last).clamp(first, last);
    let label = ui
        .horizontal_wrapped(|ui| {
            let label = ui.strong(tr(ui, "Game clock", "Время матча")).id;
            ui.monospace(clock_label(position));
            if let Some(observed) = detail.clock {
                if Some(position) != detail.clock {
                    ui.weak(localized_format!(
                        ui,
                        "Showing snapshot {}",
                        "Показан снимок {}",
                        clock_label(observed)
                    ));
                }
            } else {
                ui.weak(tr(
                    ui,
                    "Shown snapshot has no clock",
                    "В этом снимке нет игрового времени",
                ));
            }
            if target.is_some() && ui.small_button(tr(ui, "Latest", "К последнему")).clicked()
            {
                *target = None;
                position = detail.clock.unwrap_or(last).clamp(first, last);
            }
            label
        })
        .inner;
    if first > last
        || (first == last && detail.timeline.events.is_empty() && detail.timeline.tavern.is_empty())
    {
        return false;
    }
    let (seek, dragging) = timeline::rail(ui, [first, last], position, &detail.timeline, label);
    if let Some(time) = seek {
        *target = Some(time);
    }
    dragging
}

fn conversation_area<R>(
    ui: &mut egui::Ui,
    id: egui::Id,
    height: f32,
    overlay: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    egui::ScrollArea::vertical()
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: !overlay,
            ..Default::default()
        })
        .id_salt(id)
        .min_scrolled_height(height)
        .max_height(height)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(1000.0));
            contents(ui)
        })
}

pub(crate) fn install_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    crate::phosphor::install(&mut fonts);
    for (dir, regular, emphasis) in [
        ("C:/Windows/Fonts", "segoeui.ttf", "seguisb.ttf"),
        (
            "/System/Library/Fonts/Supplemental",
            "Arial.ttf",
            "Arial Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/dejavu",
            "DejaVuSans.ttf",
            "DejaVuSans-Bold.ttf",
        ),
        (
            "/usr/share/fonts/TTF",
            "DejaVuSans.ttf",
            "DejaVuSans-Bold.ttf",
        ),
    ] {
        let dir = std::path::Path::new(dir);
        let Ok(data) = std::fs::read(dir.join(regular)) else {
            continue;
        };
        fonts.font_data.insert(
            "system_text".into(),
            egui::FontData::from_owned(data).into(),
        );
        let proportional = fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default();
        proportional.insert(0, "system_text".into());
        if let Ok(data) = std::fs::read(dir.join(emphasis)) {
            let name = crate::chat_text::EMPHASIS_FAMILY;
            let mut fallbacks = proportional.clone();
            fallbacks.insert(0, name.to_owned());
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(data).into());
            fonts
                .families
                .insert(egui::FontFamily::Name(name.into()), fallbacks);
        }
        break;
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod review_layout_tests;

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn narrow_chat_wraps_and_reserves_overlay_reading_height() {
        let ctx = egui::Context::default();
        let directory = tempfile::tempdir().unwrap();
        let chat = crate::chat_text::ChatText::new(directory.path().to_owned());
        let mut icons = crate::icons::Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(360.0,180.0))),..Default::default()},|ctx|{
            egui::CentralPanel::default().show(ctx,|ui|{
                ui.allocate_ui_with_layout(egui::vec2(320.0,160.0),egui::Layout::top_down(egui::Align::Min),|ui| {
                ui.set_max_width(320.0);let right=ui.max_rect().right();
                let output=conversation_area(ui,egui::Id::new("narrow-chat-regression"),360.0,true,|ui|{
                    chat.show(ui,&mut icons,egui::Id::new("answer"),"Power Treads and Dragon Lance are examples of entity labels. This long sentence must wrap inside the right column and must not enlarge its width.");
                });
                assert!(output.inner_rect.width()<=320.0,"Chat expanded past its column");
                assert!(output.inner_rect.height()>=359.0,"Overlay chat collapsed to remaining viewport height");
                assert!(ui.min_rect().right()<=right+1.0,"Rendered message overflowed the column");
                assert!(ui.min_rect().height()>=360.0,"Overlay cannot measure expanded chat height");
                });
            });
        });
    }
}
