#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![deny(unsafe_code)]

mod ai;
mod ai_cli;
mod ai_db;
mod ai_tools;
mod answer_guard;
mod assets;
mod chat_layout;
mod chat_text;
mod client;
mod config;
mod daemon;
mod entities;
mod entity_tooltip;
mod game_focus;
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
mod party;
mod party_avatar;
mod party_transport;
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

use anyhow::Result;

fn main() {
    if let Err(error) = run() {
        eprintln!("dk2b: {error:#}");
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
        println!(
            "dk2b\n  (no arguments)       Start recorder, tray app and egui desktop\n  --daemon             Run only the recorder\n  --data-dir PATH      Isolated config/SQLite directory\n  --install-gsi        Install GSI config, never launch Dota\n  --status             Print current daemon snapshot\n  --shutdown           Stop the daemon\n  --help               Show this help\n\nDOKA_DOTA_DIR overrides the Dota install root. Enable -gamestateintegration in Steam.\nOverlay hotkeys: Alt+D toggle; Alt+I interaction. Dota must use borderless window mode."
        );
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
