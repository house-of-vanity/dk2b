//! Native desktop with external-window and Vulkan paint-bridge overlay backends.
mod desktop;
mod dev;
mod hotkeys;
mod kill_feed;
mod party;
mod recommendation_log;
mod review_activity;
mod review_draft;
mod review_graphs;
mod review_map;
mod review_scoreboard;
pub(crate) mod settings;
mod timeline;
mod timeline_analytics;
mod toasts;
mod tray;
mod vulkan;
use crate::i18n::{self, Language, diagnostic, lang, tr};
use tray::{Tray, create_tray};
macro_rules! localized_format {
    ($ui:expr, $key:literal $(, $arg:expr)* $(,)?) => {
        lang($ui).format($key, &[$(format!("{}", $arg)),*])
    };
}

mod archive_overlay;
pub(crate) use archive_overlay::viewport_id as archive_viewport_id;
mod overlay_composer;
pub(crate) mod overlay_contract;
pub(crate) mod overlay_document;
mod overlay_editor;
mod overlay_roshan;
mod overlay_view_rules;
mod overlay_views;
mod pause_review;
mod reports;
use crate::history_row::clock_label;
use crate::model::{
    AiConfig, ClientCommand, MatchDetail, MatchSelection, ReviewCursor, UiSnapshot,
};
use crate::overlay_tooltip::Hover as _;
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct OverlayPrefs {
    mode: crate::vulkan_overlay::Mode,
    vulkan_position: [f32; 2],
    enabled: bool,
    shop_expanded: bool,
    opacity: f32,
    position: [f32; 2],
    compact: bool,
    scale_percent: [i32; 2],
    layouts: overlay_document::Workspace,
    block_state: std::collections::BTreeMap<String, bool>,
}
impl Default for OverlayPrefs {
    fn default() -> Self {
        Self {
            mode: Default::default(),
            vulkan_position: [30., 70.],
            enabled: false,
            shop_expanded: false,
            opacity: 0.78,
            position: [30.0, 70.0],
            compact: false,
            scale_percent: [150, 150],
            layouts: Default::default(),
            block_state: Default::default(),
        }
    }
}

impl OverlayPrefs {
    fn install_compact_views(&mut self) {
        self.create_compact_profile();
        let Some(window) = self
            .layouts
            .profiles
            .iter_mut()
            .find(|p| p.id == "compact-hud")
            .and_then(|p| p.windows.iter_mut().find(|w| w.id == "main"))
        else {
            return;
        };
        // Upgrade only the automatic, flowing HUD. Leave manually sized layouts alone.
        if window.width.is_some() {
            return;
        }
        let Some(nodes) = window.scenes.get_mut("match") else {
            return;
        };
        let [players, shop, footer] = nodes.as_mut_slice() else {
            return;
        };
        if players.plugin != "players"
            || footer.plugin != "row"
            || footer.id != "footer"
            || players.settings.get("dense").is_some()
        {
            return;
        }
        window.width = Some(224.);
        players.settings["dense"] = true.into();
        if let Some(items) = shop
            .find_mut("purchases")
            .filter(|n| n.plugin == "recommendations")
        {
            items.settings["dense"] = true.into();
        }
        // Let the counters use the remaining space after all buttons are measured.
        if let Some(farm) = footer
            .children
            .iter_mut()
            .find(|n| n.plugin == "farm" && n.enabled)
        {
            farm.grow = true;
            footer
                .children
                .retain(|n| n.id != "footer_space" || n.plugin != "spacer");
        }
        for node in &mut footer.children {
            if node.plugin == "roshan" {
                node.settings["appearance"] = "icon".into();
            }
        }
    }

    // Older editor versions froze the stock rows at the size of the sample
    // party. Keep the hand-positioned profile intact, including its UI state.
    fn create_compact_profile(&mut self) {
        let layouts = &mut self.layouts;
        if layouts.active != "default"
            || layouts.profiles.len() >= 32
            || layouts.profiles.iter().any(|p| p.id == "compact-hud")
        {
            return;
        }
        let window = layouts.active_window();
        let Some(nodes) = window.scenes.get("match") else {
            return;
        };
        let [canvas] = nodes.as_slice() else { return };
        if window.id != "main"
            || canvas.plugin != "canvas"
            || !canvas.enabled
            || !["players", "recommendations", "footer"]
                .iter()
                .all(|id| canvas.children.iter().any(|n| n.id == *id))
            || canvas.children.iter().any(|n| {
                !matches!(
                    n.plugin.as_str(),
                    "players" | "collapse" | "canvas" | "roshan"
                )
            })
        {
            return;
        }
        let mut profile = layouts.active_profile().clone();
        profile.id = "compact-hud".into();
        profile.name = "Compact HUD".into();
        let mut flow = overlay_document::Workspace::default()
            .profiles
            .remove(0)
            .windows
            .remove(0)
            .scenes
            .remove("match")
            .unwrap();
        if let Some(players) = canvas
            .children
            .iter()
            .find(|n| n.id == "players" && n.plugin == "players")
        {
            flow[0].settings = players.settings.clone();
        }
        if let Some(ros) = canvas
            .children
            .iter()
            .find(|n| n.plugin == "roshan" && n.enabled)
        {
            let mut indicator = ros.clone();
            indicator.placement = None;
            indicator.settings["appearance"] = "icon".into();
            flow[2].children.insert(2, indicator);
        }
        profile.windows[0].scenes.insert("match".into(), flow);
        layouts.profiles.push(profile);
        if layouts.validate().is_err() {
            layouts.profiles.pop();
            return;
        }
        layouts.active = "compact-hud".into();
        self.shop_expanded = false;
        self.block_state
            .insert("compact-hud/main/recommendations".into(), false);
    }

    fn scale(&self) -> f32 {
        self.scale_percent[self.compact as usize].clamp(60, 250) as f32 / 100.
    }

    fn overlay_width(&self, spells: usize) -> f32 {
        if let Some(width) = self.layouts.active_window().width {
            return width;
        }
        let row = crate::overlay_dashboard::row_width(self.compact, spells.max(4));
        (row + 2. * self.panel_margin() + 1.4).ceil()
    }

    fn panel_margin(&self) -> f32 {
        if self.compact { 2.0 } else { 3.0 }
    }
}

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
    OverlayEditor,
}
pub struct BuddyApp {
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
    browsing_matches: bool,
    raw_snapshot_open: bool,
    archive_overlay: Option<archive_overlay::ArchiveOverlay>,
    seek_pending: bool,
    last_seek: Instant,
    pending_questions: Vec<PendingQuestion>,
    last_refresh: Instant,
    toasts: toasts::Toasts,
    hotkeys: Option<hotkeys::Global>,
    tray: Option<Tray>,
    menu_events: Receiver<MenuEvent>,
    exit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    icons: crate::icons::Icons,
    chat_text: crate::chat_text::ChatText,
    prefs: OverlayPrefs,
    saved_prefs: OverlayPrefs,
    prefs_path: PathBuf,
    prefs_checked: Instant,
    prefs_write: Option<std::thread::JoinHandle<anyhow::Result<OverlayPrefs>>>,
    pause_review: pause_review::PauseReview,
    overlay_chat: bool,
    overlay_size: egui::Vec2,
    overlay_spell_slots: usize,
    visual_proof: bool,
    test_preview: bool,
    native_opacity: crate::native_overlay::Opacity,
    vulkan: vulkan::State,
    dev_note: dev::Editor,
    overlay_editor: overlay_editor::State,
    last_overlay_tasks: Option<Vec<crate::model::OverlayTask>>,
}

pub fn run(
    rx: crate::client::UiInbox,
    tx: Sender<ClientCommand>,
    config: crate::config::Config,
    directory: PathBuf,
) -> eframe::Result {
    #[cfg(windows)]
    crate::app_icon::set_windows_identity();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(crate::app_icon::APP_ID)
            .with_icon(crate::app_icon::window_icon())
            .with_title(crate::app_icon::desktop_title())
            // Glow selects one GL configuration for every viewport from these
            // root options. Request alpha here as well as on the overlay, or
            // secondary windows can blend their panel onto an opaque backing.
            // The desktop's panels still paint their normal opaque background.
            .with_transparent(true)
            .with_inner_size([720.0, 560.0])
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
            BuddyApp::apply_theme(&cc.egui_ctx);
            Ok(Box::new(BuddyApp::new(
                rx,
                tx,
                config,
                directory,
                &cc.egui_ctx,
                false,
            )))
        }),
    )
}

impl BuddyApp {
    pub(crate) fn new(
        rx: crate::client::UiInbox,
        tx: Sender<ClientCommand>,
        config: crate::config::Config,
        directory: PathBuf,
        ctx: &egui::Context,
        offline: bool,
    ) -> Self {
        rx.attach(ctx);
        let mut toasts = toasts::Toasts::default();
        let test_preview = offline || std::env::var_os("DOKA_UI_PREVIEW").is_some();
        let hotkeys = (!test_preview && crate::plugin::controls(ctx).is_none())
            .then(|| hotkeys::Global::new(ctx, &mut toasts));
        let language = settings::general::hosted_language(ctx).unwrap_or(config.language);
        i18n::install(ctx, language);
        let tray = if offline {
            None
        } else {
            match create_tray(language) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    toasts.warning(format!(
                        "Tray unavailable: {error}. Closing the window will minimize it."
                    ));
                    None
                }
            }
        };
        let prefs_path = directory.join("ui.json");
        let mut prefs: OverlayPrefs = std::fs::read(&prefs_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let saved_prefs = prefs.clone();
        prefs.layouts.upgrade_legacy();
        if let Err(error) = prefs.layouts.validate() {
            toasts.error(format!("Overlay layout: {error}"));
            prefs.layouts = Default::default();
        }
        prefs.install_compact_views();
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
            prefs.overlay_width(4),
            if prefs.shop_expanded { 100. } else { 54. },
        ) * prefs.scale();
        Self {
            rx,
            tx,
            snapshot: None,
            config: ai.clone(),
            tab: Tab::Live,
            party_ui: Default::default(),
            pending_language: None,
            overlay: visual_proof || prefs.enabled,
            game_focus: Default::default(),
            overlay_viewport: None,
            interactive: false,
            quitting: false,
            question: String::new(),
            settings_ui: settings::State::with_saved(ai.clone()),
            report_ui: Default::default(),
            live_chat_match: None,
            review_target: None,
            browsing_matches: true,
            raw_snapshot_open: false,
            archive_overlay: None,
            seek_pending: false,
            last_seek: Instant::now(),
            pending_questions: Vec::new(),
            last_refresh: Instant::now() - Duration::from_secs(5),
            toasts,
            hotkeys,
            tray,
            menu_events,
            exit_requested,
            vulkan: vulkan::State::new(config.clone())
                .restore(prefs.mode, !visual_proof && !test_preview),
            icons: crate::icons::Icons::new(config),
            chat_text: crate::chat_text::ChatText::new(directory.join("knowledge")),
            saved_prefs,
            prefs,
            prefs_path,
            prefs_checked: Instant::now(),
            prefs_write: None,
            pause_review: Default::default(),
            overlay_chat: false,
            overlay_size,
            overlay_spell_slots: 4,
            visual_proof,
            test_preview,
            native_opacity: Default::default(),
            dev_note: Default::default(),
            overlay_editor: Default::default(),
            last_overlay_tasks: None,
        }
    }

    fn send(&mut self, command: ClientCommand) {
        if self.tx.send(command).is_err() {
            self.toasts.error("Daemon connection worker stopped".into());
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let batch = self.rx.take();
        let changed = batch.snapshot.is_some() || batch.live.is_some() || batch.team.is_some();
        let previous_match = self.snapshot.as_ref().and_then(|s| s.live_match_id);
        if let Some(snapshot) = batch.snapshot {
            self.report_updates(&snapshot, ctx);
            self.settings_ui.observe_save(&snapshot);
            self.party_ui
                .observe_presence(snapshot.party.invisible, snapshot.error.is_some());
            if snapshot.ai_settings_saved {
                self.toasts.success("AI settings saved");
            }
            if self.settings_ui.name_saved(&snapshot.party.nickname) {
                self.toasts.success("Nickname saved");
            }
            if snapshot.health.db_path.is_empty() && snapshot.error.is_some() {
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
                    self.apply_language(
                        ctx,
                        settings::general::hosted_language(ctx).unwrap_or(snapshot.language),
                    );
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
            let snapshot = std::sync::Arc::new(snapshot);
            self.snapshot = Some(snapshot);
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
            current.pause_stats = update.pause_stats;
            current.metrics = update.metrics;
            current.farm = update.farm;
            current.overlay_plan = update.plan;
        }
        if changed && let Some(current) = self.snapshot.as_ref() {
            self.pause_review.observe(current, ctx, &self.chat_text);
            if previous_match != current.live_match_id {
                self.overlay_spell_slots = 4;
            }
            if current.live_match_id.is_some() {
                // Reserve extra slots when a hero first needs them. Intermittent
                // party packets, deaths and shop updates must not shrink the HUD.
                for raw in current.live.iter().chain(
                    current
                        .teammates
                        .iter()
                        .filter(|p| !p.stale)
                        .map(|p| &p.frame.state),
                ) {
                    let slots = crate::readiness::spell_timing::visible_slots(&raw["abilities"]);
                    self.overlay_spell_slots = self.overlay_spell_slots.max(slots.len());
                }
            }
        }
        if let Some(error) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.overlay_plan.as_ref())
            .and_then(|p| p.error.as_ref())
        {
            self.toasts.error(error.clone());
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.send(ClientCommand::Shutdown);
        self.quitting = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }

    fn toggle_overlay_input(&mut self) {
        hotkeys::Shortcut::Mouse.apply(&mut self.overlay, &mut self.interactive);
    }

    fn native_events(&mut self, ctx: &egui::Context) {
        let hosted = crate::plugin::controls(ctx).is_some();
        if !hosted {
            let before_shortcut = (self.overlay, self.interactive);
            if let Some(global) = &mut self.hotkeys {
                global.dispatch(&mut self.overlay, &mut self.interactive);
            }
            hotkeys::focused(
                ctx,
                self.hotkeys.as_ref(),
                &mut self.overlay,
                &mut self.interactive,
            );
            if before_shortcut != (self.overlay, self.interactive) {
                self.vulkan.last_shortcut = Instant::now();
            }
        }
        while let Ok(event) = self.menu_events.try_recv() {
            if let Some(tray) = &self.tray {
                if event.id == tray.show {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                } else if hosted && (event.id == tray.overlay || event.id == tray.interactive) {
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("buddy-tray-action"),
                            event.id == tray.interactive,
                        )
                    });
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
        desktop_expanded: Option<bool>,
        review: Option<&MatchDetail>,
    ) -> bool {
        let compact = desktop_expanded.is_none();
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
        if desktop_expanded == Some(false) && !compact {
            let mut footer = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("review_composer", match_id))
                    .max_rect(ui.available_rect_before_wrap())
                    .layout(egui::Layout::bottom_up(egui::Align::Min)),
            );
            self.chat_composer(
                &mut footer,
                match_id,
                cursor,
                can_send,
                ai_enabled,
                Some(desktop_composer_id(match_id, review.is_some())),
            );
            ui.advance_cursor_after_rect(footer.min_rect());
            return false;
        }
        let mut toggle = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::phosphor::glyph("chat-circle")).color(GREEN));
            ui.strong(tr(ui, if compact { "AI" } else { "Assistant" }));
            ui.label(
                RichText::new(match match_id {
                    Some(id) => match review.and_then(|d| d.clock) {
                        Some(clock) => {
                            localized_format!(ui, "Match #{0} · {1}", id, clock_label(clock))
                        }
                        None => localized_format!(ui, "Match #{0}", id),
                    },
                    None => tr(ui, "No match selected").into(),
                })
                .size(11.0)
                .color(MUTED),
            );
            if let Some(expanded) = desktop_expanded {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (icon, label) = if expanded {
                        ("arrows-in", "Collapse chat")
                    } else {
                        ("arrows-out", "Expand chat")
                    };
                    toggle = desktop::icon_action(ui, icon, tr(ui, label), true).clicked();
                });
            }
        });
        let pinned_composer = if !compact {
            let mut footer = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("review_composer", match_id))
                    .max_rect(ui.available_rect_before_wrap())
                    .layout(egui::Layout::bottom_up(egui::Align::Min)),
            );
            self.chat_composer(
                &mut footer,
                match_id,
                cursor,
                can_send,
                ai_enabled,
                Some(desktop_composer_id(match_id, review.is_some())),
            );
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
                for job in &jobs {
                    if job.history_end_packet_id.is_some()
                        && let Some(time) = job.anchor_clock
                    {
                        ui.weak(localized_format!(ui, "Snapshot {0}", clock_label(time)));
                    }
                    if compact {
                        self.chat_question(ui, &job.id, &job.question);
                    } else {
                        desktop::surface().show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            self.chat_question(ui, &job.id, &job.question);
                        });
                    }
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
                                && ui.small_button(tr(ui, "Cancel")).clicked()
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
                                    "{0} Retry",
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
                        && self.dev_mode()
                        && let Some(trace) = job.tool_trace.as_array().filter(|t| !t.is_empty())
                    {
                        egui::CollapsingHeader::new(localized_format!(
                            ui,
                            "Context and tools: {0} steps",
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
                                                "Provider: {0} · Context: {1} bytes · Rounds: {2}",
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
                self.chat_composer(ui, match_id, cursor, can_send, ai_enabled, None);
            }
        }
        toggle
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
                )
            } else {
                tr(ui, "Submitting…")
            });
            if delayed && ui.small_button(tr(ui, "Resubmit")).clicked() {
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
        id: Option<egui::Id>,
    ) {
        ui.horizontal(|ui| {
            let hint = tr(ui, "Ask about this match…");
            let mut edit = egui::TextEdit::singleline(&mut self.question)
                .hint_text(hint)
                .desired_width(
                    (ui.available_width()
                        - 32.0
                        - ui.spacing().item_spacing.x
                        - 2.0 * ui.spacing().button_padding.x)
                        .max(48.0),
                );
            if let Some(id) = id {
                edit = edit.id(id);
            }
            let response = ui.add_enabled(can_send || id.is_some(), edit);
            let response = if !ai_enabled && id.is_some() {
                response.on_hover_text(tr(ui, "AI disabled — configure it in Settings"))
            } else {
                response
            };
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter && id.is_some() {
                response.request_focus();
            }
            if (ui
                .add_enabled(
                    can_send && !self.question.trim().is_empty(),
                    desktop::primary(crate::phosphor::glyph("arrow-up"))
                        .min_size(egui::vec2(32., 22.)),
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
        if !ai_enabled && id.is_none() {
            ui.label(
                RichText::new(tr(ui, "AI disabled — configure it in Settings"))
                    .size(11.0)
                    .color(MUTED),
            );
        }
    }

    fn review_actions(&mut self, ui: &mut egui::Ui, detail: &MatchDetail) {
        let l = lang(ui);
        if self.dev_mode()
            && desktop::icon_action(ui, "database", l.text("Raw snapshot"), true).clicked()
        {
            self.raw_snapshot_open = true;
        }
        let supported = self.selected_cursor_ready(detail)
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.protocol_version >= crate::model::PROTOCOL_VERSION);
        self.report_button(ui, detail, supported);
        if !detail.teammates.is_empty() {
            let team = desktop::icon_action(ui, "users", l.text("Teammates"), true);
            egui::Popup::from_toggle_button_response(&team)
                .width(350.)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .show(|ui| {
                    egui::ScrollArea::vertical()
                        .max_height(220.)
                        .show(ui, |ui| {
                            crate::overlay_dashboard::teammates(
                                ui,
                                &detail.teammates,
                                &detail.latest,
                                detail.requested_clock.or(detail.clock),
                                &mut self.icons,
                                &self.chat_text,
                            );
                        });
                });
        }
        if desktop::icon_action(
            ui,
            "game-controller",
            l.text("Open replay overlay"),
            supported,
        )
        .clicked()
        {
            self.open_archive_overlay(ui.ctx(), detail);
        }
    }

    fn review_timeline(&mut self, ui: &mut egui::Ui, detail: &MatchDetail, show_back: bool) {
        let mut target = self.review_target.unwrap_or(MatchSelection {
            id: detail.summary.id,
            clock: detail.requested_clock,
        });
        let before = target.clock;
        let mut back = false;
        let dragging = timeline(
            ui,
            detail,
            &mut target.clock,
            show_back.then_some(&mut back),
            self,
        );
        if let Some(time) = self.review_combat(ui, detail, target.clock) {
            target.clock = Some(time);
        }
        if back {
            self.browsing_matches = true;
        }
        self.review_target = Some(target);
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
            if ui.available_width() >= 760. {
                desktop::match_columns(ui, |ui, sidebar| {
                    if sidebar {
                        self.match_list(ui, &snapshot);
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label(tr(ui, "No recorded matches yet."))
                        });
                    }
                });
            } else {
                ui.label(tr(ui, "No recorded matches yet."));
            }
            return;
        }
        let narrow = ui.available_width() < 760.;
        if narrow && self.browsing_matches {
            self.match_list(ui, &snapshot);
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
        if narrow {
            self.history_detail(ui, &snapshot, true);
            return;
        }
        desktop::match_columns(ui, |ui, sidebar| {
            if sidebar {
                self.match_list(ui, &snapshot);
            } else {
                self.history_detail(ui, &snapshot, false);
            }
        });
    }

    fn history_detail(&mut self, ui: &mut egui::Ui, snapshot: &UiSnapshot, show_back: bool) {
        let detail = snapshot
            .selected
            .as_ref()
            .filter(|d| self.review_target.is_none_or(|t| t.id == d.summary.id));
        if let Some(detail) = detail {
            self.review_match(ui, detail, show_back);
        } else {
            if show_back && saved_matches_button(ui) {
                self.browsing_matches = true;
            }
            ui.centered_and_justified(|ui| {
                if self.review_target.is_some() {
                    ui.spinner();
                } else {
                    ui.label(tr(ui, "Select a recording to review or discuss it."));
                }
            });
        }
    }

    fn match_list(&mut self, ui: &mut egui::Ui, snapshot: &UiSnapshot) {
        let mut filter = ui
            .ctx()
            .data(|d| d.get_temp::<usize>(egui::Id::new("history_result")))
            .unwrap_or(0);
        let filters = ["All matches", "Victory", "Defeat"];
        let search_key = egui::Id::new("history_hero_search");
        let mut search = ui
            .ctx()
            .data(|d| d.get_temp::<String>(search_key))
            .unwrap_or_default();
        let hint = tr(ui, "Search heroes");
        ui.add_sized(
            [ui.available_width(), 26.],
            egui::TextEdit::singleline(&mut search).hint_text(hint),
        );
        ui.ctx()
            .data_mut(|d| d.insert_temp(search_key, search.clone()));
        let needle = search.trim().to_lowercase();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("history_filter")
                .selected_text(lang(ui).text(filters[filter]))
                .show_ui(ui, |ui| {
                    for (i, key) in filters.iter().enumerate() {
                        ui.selectable_value(&mut filter, i, lang(ui).text(key));
                    }
                });
            ui.weak(snapshot.matches.len().to_string());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(crate::phosphor::glyph("arrow-clockwise"))
                    .on_hover_text(tr(ui, "Refresh"))
                    .clicked()
                {
                    self.send(ClientCommand::Refresh);
                }
            });
        });
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("history_result"), filter));
        let matches: Vec<_> = snapshot
            .matches
            .iter()
            .filter(|m| match filter {
                1 => m.result == "Win",
                2 => m.result == "Loss",
                _ => true,
            })
            .filter(|m| {
                needle.is_empty()
                    || m.hero.to_lowercase().contains(&needle)
                    || crate::history_row::hero_name(&m.hero, &self.chat_text, lang(ui))
                        .to_lowercase()
                        .contains(&needle)
                    || m.dota_match_id.contains(&needle)
            })
            .collect();
        let selected = self
            .review_target
            .map(|t| t.id)
            .or_else(|| snapshot.selected.as_ref().map(|m| m.summary.id));
        egui::ScrollArea::vertical()
            .id_salt("history_sidebar")
            .show_rows(
                ui,
                crate::history_row::HEIGHT,
                matches.len(),
                |ui, range| {
                    for game in &matches[range] {
                        let top = ui.next_widget_position();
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
                            self.browsing_matches = false;
                            self.tab = Tab::History;
                            self.send(target.command());
                        }
                        if let Some(status) = snapshot.report_uploads.get(&game.id) {
                            let rect = egui::Rect::from_min_size(top, egui::vec2(14., 14.));
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                if status == "sent" {
                                    "✓"
                                } else if status == "failed" {
                                    "!"
                                } else {
                                    "↑"
                                },
                                egui::FontId::proportional(10.),
                                if status == "sent" { GREEN } else { MUTED },
                            );
                            ui.interact(
                                rect,
                                ui.id().with(("upload", game.id)),
                                egui::Sense::hover(),
                            )
                            .on_hover_text(tr(
                                ui,
                                if status == "sent" {
                                    "Report delivered"
                                } else if status == "failed" {
                                    "Report delivery failed"
                                } else {
                                    "Sending"
                                },
                            ));
                        }
                    }
                },
            );
    }

    fn review_match(&mut self, ui: &mut egui::Ui, detail: &MatchDetail, show_back: bool) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let id = detail.summary.id;
        self.review_timeline(ui, detail, show_back);
        self.overview_pane(ui, id, Some(detail), |app, ui| {
            desktop::overview_columns(ui, false, |ui, column| {
                if column == desktop::OverviewColumn::Stats {
                    let l = lang(ui);
                    desktop::surface().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let (outcome, color) =
                            crate::history_row::outcome(&detail.summary, false, l);
                        ui.horizontal(|ui| {
                            ui.colored_label(color, outcome);
                            ui.separator();
                            ui.label(crate::history_row::mode_label(&detail.summary, l));
                            if let Some(clock) = detail.summary.last_game_clock {
                                ui.monospace(clock_label(clock));
                            }
                        });
                        crate::hud::review_packet(
                            ui,
                            &detail.latest,
                            &mut app.icons,
                            &app.chat_text,
                            true,
                        );
                    });
                    app.scoreboard(
                        ui,
                        &detail.latest,
                        &detail.teammates,
                        Some(&detail.combat),
                        detail.clock,
                    );
                    if detail.analytics_pending {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.weak(tr(ui, "Loading snapshot…"));
                        });
                    } else if let Some(clock) = review_graphs::show(
                        ui,
                        &detail.graphs,
                        detail.requested_clock.or(detail.clock),
                        true,
                    ) {
                        let target = MatchSelection {
                            id,
                            clock: Some(clock),
                        };
                        app.review_target = Some(target);
                        app.seek_pending = false;
                        app.send(target.command());
                    }
                } else if detail.analytics_pending {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(tr(ui, "Loading snapshot…"));
                    });
                } else if column == desktop::OverviewColumn::Recommendations {
                    if let Some(clock) = recommendation_log::show(
                        ui,
                        &detail.recommendation_history,
                        detail.requested_clock.or(detail.clock),
                        &mut app.icons,
                        &app.chat_text,
                    ) {
                        let target = MatchSelection {
                            id,
                            clock: Some(clock),
                        };
                        app.review_target = Some(target);
                        app.seek_pending = false;
                        app.send(target.command());
                    }
                } else {
                    if column == desktop::OverviewColumn::MapWithLog {
                        if let Some(clock) = recommendation_log::compact(
                            ui,
                            &detail.recommendation_history,
                            detail.requested_clock.or(detail.clock),
                            &mut app.icons,
                            &app.chat_text,
                        ) {
                            let target = MatchSelection {
                                id,
                                clock: Some(clock),
                            };
                            app.review_target = Some(target);
                            app.seek_pending = false;
                            app.send(target.command());
                        }
                    }
                    let background =
                        review_map::background(ui, &detail.latest, Some(detail.summary.first_seen));
                    if let Some(clock) = review_activity::show(
                        ui,
                        &detail.activity,
                        detail.requested_clock.or(detail.clock),
                        true,
                        background.as_ref(),
                        &mut app.icons,
                        &app.chat_text,
                    ) {
                        let target = MatchSelection {
                            id,
                            clock: Some(clock),
                        };
                        app.review_target = Some(target);
                        app.seek_pending = false;
                        app.send(target.command());
                    }
                }
            });
        });

        if self.raw_snapshot_open && self.dev_mode() {
            egui::Window::new(tr(ui, "Raw snapshot"))
                .id(egui::Id::new("raw_snapshot_inspector"))
                .open(&mut self.raw_snapshot_open)
                .default_size([520.0, 360.0])
                .scroll([true, true])
                .show(ui.ctx(), |ui| {
                    ui.label(
                        egui::RichText::new(localized_format!(
                            ui,
                            "Match #{0} · Packet #{1}",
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
        let mut transparency = ((1.0 - *opacity) * 100.0).round() as i32;
        if Self::percent_input(ui, "drop", "Transparency", &mut transparency, 0..=80).changed() {
            *opacity = 1. - transparency as f32 / 100.;
        }
    }

    fn percent_input(
        ui: &mut egui::Ui,
        icon: &str,
        label: &'static str,
        value: &mut i32,
        range: std::ops::RangeInclusive<i32>,
    ) -> egui::Response {
        ui.scope(|ui| {
            ui.style_mut().drag_value_text_style = egui::TextStyle::Button;
            ui.style_mut().explanation_tooltips = false;
            let fill = ui.visuals().extreme_bg_color;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = fill;
            ui.add_sized(
                [68., 22.],
                egui::DragValue::new(value)
                    .speed(1.)
                    .range(range)
                    .prefix(format!("{}  ", crate::phosphor::glyph(icon)))
                    .suffix("%"),
            )
            .hud_hover(tr(ui, label))
        })
        .inner
    }

    fn persist_prefs(&mut self, exiting: bool) {
        if !self.visual_proof && !self.test_preview {
            self.prefs.enabled = self.overlay;
        }
        if let Some(task) = &self.prefs_write {
            if !exiting && !task.is_finished() {
                return;
            }
            let task = self.prefs_write.take().expect("pending preference write");
            match task.join() {
                Ok(Ok(saved)) => self.saved_prefs = saved,
                Ok(Err(error)) => self.toasts.error(format!("Overlay settings: {error}")),
                Err(_) => self.toasts.error("Overlay settings: worker stopped".into()),
            }
        }
        if self.prefs == self.saved_prefs {
            return;
        }
        let path = self.prefs_path.clone();
        let prefs = self.prefs.clone();
        let save = move || -> anyhow::Result<OverlayPrefs> {
            let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
            std::fs::write(&temporary, serde_json::to_vec_pretty(&prefs)?)?;
            std::fs::rename(temporary, path)?;
            Ok(prefs)
        };
        if exiting {
            if let Err(error) = save() {
                eprintln!("Overlay settings: {error}");
            }
        } else {
            match std::thread::Builder::new()
                .name("dk2b-save-overlay".into())
                .spawn(save)
            {
                Ok(worker) => self.prefs_write = Some(worker),
                Err(error) => self.toasts.error(format!("Overlay settings: {error}")),
            }
        }
    }

    fn overlay_panel(&mut self, ctx: &egui::Context) -> egui::Vec2 {
        let widget_bounds = ctx.content_rect();
        // Consume before child fields can interpret the same wheel as text scrolling.
        if self.interactive {
            let delta = ctx.input_mut(|i| {
                if (i.modifiers.ctrl || i.modifiers.shift)
                    && i.pointer
                        .hover_pos()
                        .is_some_and(|p| widget_bounds.contains(p))
                {
                    let delta = i.raw_scroll_delta.y + i.raw_scroll_delta.x;
                    i.raw_scroll_delta = egui::Vec2::ZERO;
                    i.smooth_scroll_delta = egui::Vec2::ZERO;
                    delta
                } else {
                    0.
                }
            });
            if delta != 0. {
                if ctx.input(|i| i.modifiers.ctrl) {
                    let index = self.prefs.compact as usize;
                    self.prefs.scale_percent[index] = (self.prefs.scale_percent[index]
                        + if delta > 0. { 5 } else { -5 })
                    .clamp(60, 250);
                } else {
                    self.prefs.opacity = (self.prefs.opacity
                        + if delta > 0. { 0.05 } else { -0.05 })
                    .clamp(0.35, 1.0);
                }
                ctx.request_repaint();
            }
        }
        let vulkan = crate::vulkan_overlay::is_context(ctx);
        let opacity = if vulkan {
            self.prefs.opacity
        } else {
            crate::native_overlay::paint_opacity(self.prefs.opacity)
        };
        let content_width = self.prefs.overlay_width(self.overlay_spell_slots)
            - 2.0 * self.prefs.panel_margin()
            - 1.4;
        let id = egui::Id::new("overlay_canvas");
        let panel = Self::hud_surface(
            ctx,
            id,
            egui::Pos2::ZERO,
            content_width,
            self.prefs.panel_margin(),
            opacity,
            self.interactive,
            |ui| {
                self.render_overlay_view(ui, None);
            },
        );
        self.finish_dev_note_view(ctx);
        // LWA_ALPHA composites the GL backing as well as the panel. Paint under
        // its antialiased corners; the native region supplies the outer silhouette.
        #[cfg(windows)]
        if !vulkan {
            ctx.layer_painter(egui::LayerId::background()).rect_filled(
                panel.response.rect,
                0.,
                Color32::from_rgb(12, 19, 28),
            );
        }
        if self.interactive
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
                if vulkan {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("vulkan_drag"), pos));
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }
        }
        let bounds_key = egui::Id::new(("hud_bounds", ctx.viewport_id()));
        ctx.data_mut(|d| d.insert_temp(bounds_key, panel.response.rect));
        panel.inner
    }

    fn hud_surface(
        ctx: &egui::Context,
        id: egui::Id,
        position: egui::Pos2,
        content_width: f32,
        margin: f32,
        opacity: f32,
        interactive: bool,
        draw: impl FnOnce(&mut egui::Ui),
    ) -> egui::InnerResponse<egui::Vec2> {
        egui::Area::new(id)
            .fixed_pos(position)
            .movable(false)
            .sense(egui::Sense::hover())
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(ctx.content_rect());
                // The Vulkan surface also contains separate popup layers. Fade the HUD locally.
                let opacity = if crate::vulkan_overlay::is_context(ctx) {
                    ui.multiply_opacity(opacity);
                    1.
                } else {
                    opacity
                };
                egui::Frame::new()
                    .fill(crate::hud::tint([12, 19, 28], opacity))
                    .stroke(egui::Stroke::new(
                        0.7_f32,
                        crate::hud::tint(
                            if interactive {
                                [151, 110, 125]
                            } else {
                                [82, 112, 137]
                            },
                            opacity,
                        ),
                    ))
                    .corner_radius(crate::native_overlay::CORNER_RADIUS)
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.set_width(content_width);
                        ui.style_mut().interaction.selectable_labels = false;
                        draw(ui);
                    })
                    .response
                    .rect
                    .size()
            })
    }
}

impl BuddyApp {
    pub fn apply_theme(ctx: &egui::Context) {
        ctx.set_visuals(egui::Visuals::dark());
        ctx.style_mut(desktop::theme);
    }

    pub fn overlay_action(&mut self, mouse: bool) {
        if mouse {
            self.toggle_overlay_input();
        } else {
            self.overlay = !self.overlay;
        }
        self.vulkan.last_shortcut = Instant::now();
    }

    pub fn take_settings_request(&mut self) -> bool {
        if self.tab != Tab::Settings {
            return false;
        }
        self.tab = Tab::Live;
        true
    }

    pub fn agents(&mut self, ctx: &egui::Context, devices: &mut dyn FnMut(&mut egui::Ui, bool)) {
        let party = self.snapshot.as_ref().map(|s| &s.party);
        if let Some(command) = self.party_ui.agent_bar(
            ctx,
            party.unwrap_or(&Default::default()),
            &mut self.icons,
            Some(devices),
        ) {
            self.send(ClientCommand::Party(command));
        }
    }

    pub fn request_dota_setup(&mut self) {
        self.send(ClientCommand::InstallGsi);
    }

    pub fn show_notifications(&mut self, ctx: &egui::Context) {
        self.toasts.show(ctx);
    }

    pub fn suspend(&mut self, ctx: &egui::Context) {
        self.paint_vulkan_overlay(ctx, false);
        self.persist_prefs(false);
    }

    pub fn background(&mut self, ctx: &egui::Context) {
        self.poll_services(ctx);
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn poll_services(&mut self, ctx: &egui::Context) {
        if self
            .exit_requested
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            self.quitting = true;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        self.receive(ctx);
        let tasks = self.prefs.layouts.ai_tasks();
        if self.last_overlay_tasks.as_ref() != Some(&tasks) {
            self.send(ClientCommand::SetOverlayTasks(tasks.clone()));
            self.last_overlay_tasks = Some(tasks);
        }
        self.native_events(ctx);
        self.poll_dota_setup();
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
    }
}

impl BuddyApp {
    pub fn draw(&mut self, ctx: &egui::Context, switcher: Option<&mut dyn FnMut(&mut egui::Ui)>) {
        self.poll_services(ctx);
        let hosted = switcher.is_some();
        egui::TopBottomPanel::top("header")
            .frame(if hosted {
                desktop::header_frame(ctx)
            } else {
                egui::Frame::side_top_panel(&ctx.style())
            })
            .show(ctx, |ui| {
                if self.visual_proof {
                    ui.horizontal(|ui| {
                        ui.heading(tr(ui, "dk2b · native transparency proof"));
                        if ui.button(tr(ui, "Quit preview")).clicked() {
                            self.quit(ui.ctx());
                        }
                    });
                } else if let Some(switcher) = switcher {
                    self.hosted_top_bar(ui, Some(switcher));
                } else {
                    self.top_bar(ui);
                }
            });
        if !self.visual_proof {
            self.status_bar(ctx);
        }
        if !hosted
            && !self.visual_proof
            && let Some(snapshot) = self.snapshot.clone()
            && let Some(command) = self.party_ui.footer(ctx, &snapshot.party, &mut self.icons)
        {
            self.send(ClientCommand::Party(command));
        }
        let panel = egui::CentralPanel::default();
        let panel = if hosted {
            panel.frame(desktop::content_frame(ctx))
        } else {
            panel
        };
        panel.show(ctx, |ui| {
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
                    ))
                    .color(Color32::WHITE)
                    .strong(),
                );
                return;
            }
            // The inset frame leaves the layout and every hit target intact.
            let chrome = ui.max_rect().expand(8.);
            let painter = ctx.layer_painter(ui.layer_id()).with_clip_rect(chrome);
            match self.tab {
                Tab::Live => self.shared_live(ui),
                Tab::History => self.history(ui),
                Tab::OverlayEditor => self.overlay_editor_page(ui),
                Tab::Settings => {
                    self.settings(ui);
                }
            }
            desktop::ornamental_border(&painter, chrome);
        });
        self.chat_text.show_active_card(ctx, &mut self.icons);
        if self.archive_overlay.is_some() && !self.quitting {
            self.archive_viewport(ctx);
        }
        let vulkan_mode = self.prefs.mode == crate::vulkan_overlay::Mode::Vulkan
            && !self.visual_proof
            && !self.test_preview;
        let native_controls = vulkan_mode && cfg!(target_os = "linux") && self.interactive;
        let enabled = self.overlay && !self.quitting && (!vulkan_mode || native_controls);
        let show_overlay = if self.visual_proof || self.test_preview {
            enabled
        } else {
            self.game_focus.show_overlay(ctx, enabled)
        };
        // The X11 focus monitor and the native viewport both start asynchronously.
        // Keep the game-side HUD on screen until the controls have a visible window.
        if !native_controls || !show_overlay {
            self.vulkan.native_mapped = false;
        }
        self.paint_vulkan_overlay(ctx, vulkan_mode && !self.vulkan.native_mapped);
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
                self.overlay_size.x =
                    self.prefs.overlay_width(self.overlay_spell_slots) * self.prefs.scale();
                builder = builder
                    .with_position(self.prefs.position)
                    .with_inner_size(self.overlay_size);
                if native_controls
                    && let Some(surface) = crate::game_focus::game_rect(ctx)
                        .and_then(|game| self.vulkan.surface_mapping(game))
                {
                    builder = builder.with_position(surface.desktop(self.prefs.vulkan_position));
                }
                self.overlay_viewport = Some(viewport);
            }
            crate::overlay_scale::configure(ctx, viewport, self.prefs.scale());
            ctx.show_viewport_immediate(viewport, builder, |ctx, _| {
                hotkeys::focused(
                    ctx,
                    self.hotkeys.as_ref(),
                    &mut self.overlay,
                    &mut self.interactive,
                );
                let compact = self.prefs.compact;
                let panel_size = self.overlay_panel(ctx);
                let panel_pixels = ctx.pixels_per_point();
                if let Err(e) =
                    self.native_opacity
                        .apply(self.prefs.opacity, panel_pixels, panel_size)
                {
                    self.toasts.error(format!("Windows transparency: {e}"));
                }
                if !self.visual_proof && !self.test_preview {
                    #[cfg(windows)]
                    if let Err(e) = self.native_opacity.confine_to_game() {
                        self.toasts.error(format!(
                            "{}: {e}",
                            i18n::current(ctx).text("Overlay position")
                        ));
                    }
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    crate::game_focus::confine_viewport(ctx);
                }
                if ctx.input(|input| input.viewport().close_requested()) {
                    self.overlay = false;
                }
                if compact == self.prefs.compact {
                    let height = panel_size.y.ceil().clamp(24.0, 850.0);
                    let mut target =
                        egui::vec2(self.prefs.overlay_width(self.overlay_spell_slots), height)
                            * self.prefs.scale();
                    // A shrinking native window must not push the active popup under the cursor.
                    // Rendering follows the drag immediately; shrink the surface on release.
                    if ctx.input(|i| i.pointer.any_down()) {
                        target = target.max(self.overlay_size);
                    }
                    if (target - self.overlay_size).abs().max_elem() >= 1.0 {
                        self.overlay_size = target;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
                    }
                }
                self.chat_text.show_active_card(ctx, &mut self.icons);
                self.toasts.show(ctx);
                self.vulkan.native_mapped = native_controls
                    && ctx.input(|i| {
                        let view = i.viewport();
                        view.minimized != Some(true)
                            && view.outer_rect.is_some_and(|r| r.is_positive())
                    });
                if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                    if native_controls {
                        if self.vulkan.native_mapped
                            && let Some(surface) = crate::game_focus::game_rect(ctx)
                                .and_then(|game| self.vulkan.surface_mapping(game))
                        {
                            self.prefs.vulkan_position = surface.pixels(rect.min);
                        }
                    } else {
                        self.prefs.position = [rect.min.x, rect.min.y];
                    }
                }
            });
        } else {
            #[cfg(target_os = "linux")]
            if self.overlay_viewport.is_some() {
                self.interactive = false;
            }
            self.overlay_viewport = None;
            self.native_opacity = Default::default();
            if !vulkan_mode {
                self.close_dev_note();
            }
        }
        if self.prefs_checked.elapsed() > Duration::from_millis(600)
            && !ctx.input(|i| i.pointer.any_down())
        {
            self.persist_prefs(false);
            self.prefs_checked = Instant::now();
        }
        self.toasts.show(ctx);
        // Native tray/hotkey events and socket snapshots must also be polled while hidden.
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

impl eframe::App for BuddyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx, None);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        crate::native_overlay::root_wake::unregister();
        MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
        self.persist_prefs(true);
    }
}

fn saved_matches_button(ui: &mut egui::Ui) -> bool {
    ui.small_button(format!("‹  {}", tr(ui, "Saved matches")))
        .clicked()
}

fn timeline(
    ui: &mut egui::Ui,
    detail: &MatchDetail,
    target: &mut Option<f64>,
    back: Option<&mut bool>,
    app: &mut BuddyApp,
) -> bool {
    let mut position = target.or(detail.clock);
    let label = ui
        .horizontal(|ui| {
            if let Some(back) = back {
                *back = saved_matches_button(ui);
            }
            let title = ui.strong(localized_format!(ui, "Match #{0}", detail.summary.id));
            let title_id = title.id;
            let count = detail.summary.packets;
            let badge = match detail.snapshot_bytes {
                Some(bytes) => localized_format!(
                    ui,
                    "{0} · {1} MB",
                    count,
                    format!("{:.1}", bytes as f64 / 1_000_000.)
                ),
                None => count.to_string(),
            };
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(4, 1))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(badge).small().monospace().color(MUTED))
                })
                .response
                .on_hover_text(tr(ui, "Recorded snapshots and their total size"));
            if !detail.summary.dota_match_id.starts_with("local:") {
                title.on_hover_text(localized_format!(
                    ui,
                    "Dota match ID: {0}",
                    detail.summary.dota_match_id
                ));
            }
            if let Some([first, last]) = detail.clock_bounds.filter(|[a, b]| a <= b) {
                let time = position.unwrap_or(last).clamp(first, last);
                position = Some(time);
                let hint = match detail.clock {
                    Some(observed) if time != observed => {
                        localized_format!(ui, "Showing snapshot {0}", clock_label(observed))
                    }
                    Some(_) => tr(ui, "Game clock").to_owned(),
                    None => tr(ui, "Shown snapshot has no clock").to_owned(),
                };
                ui.monospace(clock_label(time)).on_hover_text(hint);
                if desktop::icon_action(
                    ui,
                    "clock-counter-clockwise",
                    tr(ui, "Latest"),
                    target.is_some(),
                )
                .clicked()
                {
                    *target = None;
                    position = Some(last);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                app.review_actions(ui, detail)
            });
            title_id
        })
        .inner;
    let Some([first, last]) = detail.clock_bounds else {
        ui.weak(tr(ui, "Game clock unavailable in this recording"));
        return false;
    };
    let position = position.unwrap_or(last);
    if first > last
        || (first == last
            && detail.timeline.events.is_empty()
            && detail.timeline.tavern.is_empty()
            && detail.timeline.notes.is_empty()
            && detail.activity.items.is_empty()
            && detail.death_analytics.deaths.is_empty())
    {
        return false;
    }
    let (seek, dragging) = timeline::rail(
        ui,
        [first, last],
        position,
        &detail.timeline,
        &detail.combat.heroes,
        label,
        Some(timeline_analytics::Analytics {
            items: &detail.activity.items,
            deaths: &detail.death_analytics.deaths,
            icons: &mut app.icons,
            chat: &app.chat_text,
            local_hero: detail
                .latest
                .pointer("/hero/name")
                .and_then(serde_json::Value::as_str)
                .or(Some(detail.summary.hero.as_str()))
                .filter(|name| !name.is_empty()),
        }),
    );
    if let Some(time) = seek {
        *target = Some(time);
    }
    dragging
}

fn desktop_composer_id(match_id: Option<i64>, archive: bool) -> egui::Id {
    egui::Id::new(("match_question", match_id, archive))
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
    ctx.set_fonts(font_definitions());
}

pub fn font_definitions() -> egui::FontDefinitions {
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
    i18n::fonts::append(&mut fonts);
    desktop::add_display_font(&mut fonts);
    fonts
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
