#![deny(unsafe_code)]

mod ai;
mod ai_cli;
mod ai_db;
mod ai_dialogue;
mod ai_tools;
mod answer_guard;
mod app_icon;
mod assets;
mod chat_layout;
mod chat_text;
mod client;
mod config;
mod daemon;
mod dev_notes;
mod draft;
mod entities;
mod entity_tooltip;
mod game_focus;
mod game_reference;
mod history_row;
mod hud;
mod i18n;
mod icons;
mod kill_events;
mod knowledge;
mod matchup;
mod model;
#[allow(unsafe_code)] // Audited Win32 calls operate only on our own overlay HWND.
mod native_overlay;
mod observed_enemies;
mod overlay_coach;
mod overlay_dashboard;
mod overlay_metrics;
mod overlay_scale;
mod overlay_tooltip;
mod party;
mod party_avatar;
use buddy_net as party_transport;
mod phosphor;
mod platform;
mod presentation;
mod purchase_context;
mod purchase_progress;
mod readiness;
mod replay;
mod report_export;
#[path = "../../stats-rs/src/port.rs"]
mod stats_port;
mod store;
mod tavern;
mod team_state;
mod threat_reference;
mod ui;
mod vulkan_overlay;

use anyhow::Result;

fn cli_language() -> i18n::Language {
    let args: Vec<_> = std::env::args().collect();
    let directory = args
        .iter()
        .position(|s| s == "--data-dir")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from)
        .or_else(|| platform::data_dir().ok());
    directory
        .and_then(|p| std::fs::read(p.join("config.json")).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["language"].as_str().and_then(i18n::Language::from_code))
        .unwrap_or_default()
}

pub fn standalone() {
    if let Err(error) = run() {
        eprintln!(
            "dk2b: {}",
            i18n::diagnostic(cli_language(), &format!("{error:#}"))
        );
        // A release Windows application has no console; retain startup failures on disk.
        if let Ok(dir) = platform::data_dir() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("startup-error.log"), format!("{error:#}"));
        }
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|s| s == "--help" || s == "-h") {
        println!("{}", cli_language().text("cli.help").replace("\\n", "\n"));
        return Ok(());
    }
    let dir = if let Some(index) = args.iter().position(|s| s == "--data-dir") {
        std::path::PathBuf::from(
            args.get(index + 1)
                .ok_or_else(|| anyhow::anyhow!("Missing --data-dir value"))?,
        )
    } else {
        platform::data_dir()?
    };
    let cfg = config::load(&dir)?;
    if args.iter().any(|s| s == "--install-gsi") {
        println!("{}", platform::install_gsi(cfg.port, &cfg.token)?.display());
        return Ok(());
    }
    if args.iter().any(|s| s == "--status" || s == "--shutdown") {
        let mut socket = client::connect(&cfg)?;
        let command = if args.iter().any(|s| s == "--shutdown") {
            model::ClientCommand::Shutdown
        } else {
            model::ClientCommand::Refresh
        };
        socket.send(tungstenite::Message::Text(
            serde_json::to_string(&command)?.into(),
        ))?;
        if !matches!(command, model::ClientCommand::Shutdown) {
            socket
                .get_mut()
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            println!("{}", socket.read()?.into_text()?);
        }
        return Ok(());
    }
    if args.iter().any(|s| s == "--daemon") {
        let runtime = tokio::runtime::Runtime::new()?;
        let result = runtime.block_on(daemon::run(dir, cfg));
        // The recorder has checkpointed and joined its services. Platform DNS
        // or discovery workers can still be waiting on a system call at exit.
        runtime.shutdown_timeout(std::time::Duration::from_secs(1));
        return result;
    }
    client::ensure_daemon(&dir, &cfg)?;
    let (command_tx, command_rx) = std::sync::mpsc::channel();
    let inbox = client::UiInbox::default();
    let worker = client::start(cfg.clone(), command_rx, inbox.clone());
    let result =
        ui::run(inbox, command_tx, cfg, dir).map_err(|e| anyhow::anyhow!("GUI startup: {e}"));
    let _ = worker.join();
    result
}

/// Native desktop integration used by the multi-game host. Game data, the
/// recorder protocol and all Dota commands stay private to this crate.
pub mod plugin {
    use super::*;
    pub use crate::ui::settings::general::GeneralSettings;
    pub use crate::ui::{BuddyApp as Desktop, font_definitions};
    pub use crate::vulkan_overlay::{Bridge, Mode, register_raven};
    /// Shared AI provider, callable by any game plugin using General preferences.
    pub use dk2b_ai_provider as ai;
    use eframe::egui;

    pub fn wake() {
        #[cfg(windows)]
        crate::native_overlay::root_wake::wake();
    }
    pub type KeyName = fn(egui::Key, egui::Modifiers) -> Option<String>;
    pub fn install_controls(ctx: &egui::Context, names: [String; 2], key: KeyName) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("buddy-controls"), (names, key)));
    }
    pub(crate) fn controls(ctx: &egui::Context) -> Option<([String; 2], KeyName)> {
        ctx.data(|d| d.get_temp(egui::Id::new("buddy-controls")))
    }
    pub fn take_tray_action(ctx: &egui::Context) -> Option<bool> {
        ctx.data_mut(|d| d.remove_temp(egui::Id::new("buddy-tray-action")))
    }
    pub fn install_locale(ctx: &egui::Context, code: &str) {
        if let Some(language) = i18n::Language::from_code(code) {
            i18n::install(ctx, language);
        }
    }
    pub use crate::phosphor::glyph;
    pub fn russian(ctx: &egui::Context) -> bool {
        i18n::current(ctx) == i18n::Language::Russian
    }

    pub fn icon() -> egui::IconData {
        app_icon::window_icon()
    }

    pub fn configure(_options: &mut eframe::NativeOptions) {
        #[cfg(windows)]
        native_overlay::root_wake::install(_options);
    }

    pub fn attach(_cc: &eframe::CreationContext<'_>) {
        #[cfg(windows)]
        native_overlay::root_wake::register(_cc);
    }

    pub struct Prepared {
        config: config::Config,
        directory: std::path::PathBuf,
    }

    /// Open an offline editor without connecting to a recorder or modifying Steam.
    pub fn offline(ctx: &egui::Context, dir: std::path::PathBuf) -> Desktop {
        let (tx, _) = std::sync::mpsc::channel();
        Desktop::new(Default::default(), tx, Default::default(), dir, ctx, true)
    }

    pub fn prepare() -> Result<Prepared> {
        let args: Vec<_> = std::env::args_os().collect();
        let directory = if let Some(i) = args.iter().position(|a| a == "--data-dir") {
            std::path::PathBuf::from(
                args.get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("Missing --data-dir value"))?,
            )
        } else {
            platform::data_dir()?
        };
        let config = config::load(&directory)?;
        client::ensure_daemon(&directory, &config)?;
        Ok(Prepared { config, directory })
    }

    impl Prepared {
        pub fn open(self, ctx: &egui::Context) -> Desktop {
            let (tx, rx) = std::sync::mpsc::channel();
            let inbox = client::UiInbox::default();
            client::start(self.config.clone(), rx, inbox.clone());
            Desktop::new(inbox, tx, self.config, self.directory, ctx, false)
        }
    }
}
