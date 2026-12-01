#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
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

fn main() {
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
