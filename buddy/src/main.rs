#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod devices;
mod games;
mod platform;
mod raven;
mod shortcuts;
mod widgets;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let enabled = enabled_plugins();
    let allowed = |id: &str| {
        enabled
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|s| s == id))
    };
    if args.iter().any(|s| s == "--list-plugins") {
        for id in ["dota2", "ravenswatch"] {
            if allowed(id) {
                println!("{id}");
            }
        }
        return Ok(());
    }
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "--rw-record" | "bridge" | "overlay" | "play"))
    {
        if !allowed("ravenswatch") {
            return Err("Ravenswatch plugin is not installed".into());
        }
        ravenswatch_buddy::plugin::install_sink(raven::paint);
        return ravenswatch_buddy::standalone();
    }
    if args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--daemon" | "--status" | "--shutdown" | "--install-gsi"
        )
    }) {
        if !allowed("dota2") {
            return Err("Dota 2 plugin is not installed".into());
        }
        dk2b::standalone();
        return Ok(());
    }

    let game = args
        .windows(2)
        .find(|a| a[0] == "--game")
        .map(|a| a[1].as_str());
    let gamescope = ravenswatch_buddy::plugin::gamescope_mode();
    let deck = deck_mode(
        &args,
        game,
        gamescope,
        allowed("dota2"),
        allowed("ravenswatch"),
    );
    if deck && (!allowed("ravenswatch") || game.is_some_and(|id| id != "ravenswatch")) {
        return Err("Steam Deck mode requires the Ravenswatch plugin".into());
    }
    let mut registry = platform::Registry::default();
    if enabled.as_ref().is_some_and(|ids| ids.is_empty()) {
        return Err("No game plugins installed. Install dk2b-dota2 or dk2b-ravenswatch.".into());
    }
    if !deck && allowed("dota2") {
        registry.register(games::dota());
    }
    if allowed("ravenswatch") {
        registry.register(games::ravenswatch());
    }
    registry.run(
        if deck { Some("ravenswatch") } else { game },
        deck,
        gamescope,
    )
}

fn deck_mode(
    args: &[String],
    game: Option<&str>,
    gamescope: bool,
    dota: bool,
    raven: bool,
) -> bool {
    args.iter().any(|arg| arg == "--steam-deck")
        || (gamescope && raven && (game == Some("ravenswatch") || (!dota && game.is_none())))
}

#[test]
fn steam_deck_mode_does_not_start_dota_for_ravenswatch() {
    assert!(deck_mode(&["--steam-deck".into()], None, false, true, true));
    assert!(deck_mode(&[], Some("ravenswatch"), true, true, true));
    assert!(deck_mode(&[], None, true, false, true));
    assert!(!deck_mode(&[], Some("dota2"), true, true, true));
    assert!(!deck_mode(&[], Some("ravenswatch"), false, true, true));
    assert!(!deck_mode(&[], None, true, true, false));
}

/// The Arch base package installs a marker under share/buddy/plugins. Only
/// separately installed game packages register their plugins. Portable builds
/// and macOS continue to default to both; Windows honors its installer list.
fn enabled_plugins() -> Option<Vec<String>> {
    let exe = std::env::current_exe().ok()?;
    #[cfg(target_os = "linux")]
    if let Some(bin) = exe
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "bin"))
        && let Some(prefix) = bin.parent()
        && let Some(ids) = managed_plugins(&prefix.join("share/buddy/plugins"))
    {
        return Some(ids);
    }
    let path = exe.with_file_name("plugins.txt");
    parse_plugins(&std::fs::read_to_string(path).ok()?)
}

#[cfg(any(target_os = "linux", test))]
fn managed_plugins(path: &std::path::Path) -> Option<Vec<String>> {
    if !path.join(".managed").is_file() {
        return None;
    }
    Some(
        ["dota2", "ravenswatch"]
            .into_iter()
            .filter(|id| path.join(id).is_file())
            .map(str::to_owned)
            .collect(),
    )
}

fn parse_plugins(text: &str) -> Option<Vec<String>> {
    let ids: Vec<String> = text
        .lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    (!ids.is_empty()).then_some(ids)
}

#[test]
fn plugin_list_ignores_blank_lines_and_bom() {
    assert_eq!(
        parse_plugins("\u{feff}Ravenswatch\r\n\r\n# comment\n"),
        Some(vec!["ravenswatch".to_owned()])
    );
    assert_eq!(parse_plugins("\n  \n"), None);
}

#[test]
fn managed_linux_plugins_only_expose_installed_packages() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    assert_eq!(managed_plugins(dir.path()), None);
    std::fs::write(dir.path().join(".managed"), "")?;
    assert_eq!(managed_plugins(dir.path()), Some(vec![]));
    std::fs::write(dir.path().join("ravenswatch"), "")?;
    assert_eq!(
        managed_plugins(dir.path()),
        Some(vec!["ravenswatch".into()])
    );
    std::fs::write(dir.path().join("dota2"), "")?;
    assert_eq!(
        managed_plugins(dir.path()),
        Some(vec!["dota2".into(), "ravenswatch".into()])
    );
    Ok(())
}
