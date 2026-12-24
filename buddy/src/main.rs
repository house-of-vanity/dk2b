#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod devices;
mod games;
mod platform;
mod raven;
mod shortcuts;
mod widgets;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "--rw-record" | "bridge" | "overlay" | "play"))
    {
        ravenswatch_buddy::plugin::install_sink(raven::paint);
        return ravenswatch_buddy::standalone();
    }
    if args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--daemon" | "--status" | "--shutdown" | "--install-gsi"
        )
    }) {
        dk2b::standalone();
        return Ok(());
    }

    let mut registry = platform::Registry::default();
    let enabled = enabled_plugins();
    let allowed = |id: &str| enabled.as_ref().is_none_or(|ids| ids.iter().any(|s| s == id));
    if allowed("dota2") {
        registry.register(games::dota());
    }
    if allowed("ravenswatch") {
        registry.register(games::ravenswatch());
    }
    let game = args
        .windows(2)
        .find(|a| a[0] == "--game")
        .map(|a| a[1].as_str());
    registry.run(game)
}

/// Game plugins chosen in the Windows installer, one id per line in
/// `plugins.txt` next to the executable. `None` (no file or no ids) keeps all.
fn enabled_plugins() -> Option<Vec<String>> {
    let path = std::env::current_exe().ok()?.with_file_name("plugins.txt");
    parse_plugins(&std::fs::read_to_string(path).ok()?)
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
