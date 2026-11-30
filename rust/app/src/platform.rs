//! Steam discovery and GSI setup. This module never starts or modifies the game process.
use anyhow::{Context, Result, bail};
use std::{env, fs, io::Write, path::PathBuf};
mod steam_launch;
pub use steam_launch::configure_dota_launch;
#[cfg(windows)]
pub(crate) use steam_launch::vulkan_dlc_notice;

const CONFIG_NAME: &str = "gamestate_integration_doka2_buddy.cfg";
const CONFIG_MARKER: &str = "Doka2 Buddy Integration";
const STEAM64_BASE: u64 = 76_561_197_960_265_728;

pub fn data_dir() -> Result<PathBuf> {
    let path = if let Some(path) = env::var_os("DOKA_DATA_DIR") {
        PathBuf::from(path)
    } else {
        directories::ProjectDirs::from("io", "Doka", "Doka2 Buddy")
            .context("Cannot determine the local application data directory")?
            .data_local_dir()
            .to_path_buf()
    };
    fs::create_dir_all(&path).with_context(|| format!("Create {}", path.display()))?;
    Ok(path)
}

fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in ["DOKA_STEAM_DIR", "STEAM_PATH"] {
        if let Some(path) = env::var_os(key) {
            push_unique(&mut roots, path.into());
        }
    }
    if let Some(base) = directories::BaseDirs::new() {
        let home = base.home_dir();
        #[cfg(target_os = "windows")]
        {
            for key in ["ProgramFiles(x86)", "ProgramFiles"] {
                if let Some(path) = env::var_os(key) {
                    push_unique(&mut roots, PathBuf::from(path).join("Steam"));
                }
            }
            for drive in 'C'..='Z' {
                push_unique(&mut roots, PathBuf::from(format!("{drive}:\\Steam")));
                push_unique(
                    &mut roots,
                    PathBuf::from(format!("{drive}:\\Program Files (x86)\\Steam")),
                );
            }
            push_unique(&mut roots, home.join("Steam"));
        }
        #[cfg(target_os = "macos")]
        push_unique(&mut roots, home.join("Library/Application Support/Steam"));
        #[cfg(target_os = "linux")]
        for path in [
            ".steam/steam",
            ".steam/root",
            ".local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ] {
            push_unique(&mut roots, home.join(path));
        }
    }
    roots
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

// KeyValues uses quoted strings, braces and // comments. Decode escaped slashes/quotes,
// but preserve unknown escapes so a Windows path containing \t does not become a tab.
fn tokens(input: &str) -> Vec<Token> {
    let mut chars = input.chars().peekable();
    let mut result = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '{' => result.push(Token::Open),
            '}' => result.push(Token::Close),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut value = String::new();
                while let Some(c) = chars.next() {
                    if c == '"' {
                        break;
                    }
                    if c == '\\' && matches!(chars.peek(), Some('\\' | '"')) {
                        if let Some(escaped) = chars.next() {
                            value.push(escaped);
                        }
                    } else {
                        value.push(c);
                    }
                }
                result.push(Token::Text(value));
            }
            _ => {}
        }
    }
    result
}

fn library_paths(input: &str) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for pair in tokens(input).windows(2) {
        if let [Token::Text(key), Token::Text(value)] = pair {
            // Support current "path" entries and legacy numbered library paths.
            if key.eq_ignore_ascii_case("path")
                || (key.parse::<u32>().is_ok() && (value.contains('/') || value.contains('\\')))
            {
                push_unique(&mut result, PathBuf::from(value));
            }
        }
    }
    result
}

pub(crate) fn dota_dir() -> Option<PathBuf> {
    if let Some(path) = env::var_os("DOKA_DOTA_DIR") {
        let path = PathBuf::from(path);
        if path.join("game/dota").is_dir() {
            return Some(path);
        }
    }
    let roots = steam_roots();
    let mut libraries = roots.clone();
    for root in roots {
        for relative in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
            if let Ok(text) = fs::read_to_string(root.join(relative)) {
                for path in library_paths(&text) {
                    push_unique(&mut libraries, path);
                }
            }
        }
    }
    dota_from_libraries(&libraries)
}

fn dota_from_libraries(libraries: &[PathBuf]) -> Option<PathBuf> {
    // Removed/moved Steam games can leave a cfg/game directory behind. Prefer
    // an installation Steam still registers rather than the first stale folder.
    libraries
        .iter()
        .filter(|root| root.join("steamapps/appmanifest_570.acf").is_file())
        .chain(libraries.iter())
        .map(|root| root.join("steamapps/common/dota 2 beta"))
        .find(|path| path.join("game/dota").is_dir())
}

fn config_contents(port: u16, token: &str) -> Result<String> {
    if token.is_empty() || token.chars().any(char::is_control) {
        bail!("GSI token must be nonempty and contain no control characters");
    }
    let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!(
        r#""{CONFIG_MARKER}"
{{
    "uri" "http://127.0.0.1:{port}/gsi"
    "timeout" "5.0"
    "buffer" "0.1"
    "throttle" "0.1"
    "heartbeat" "10.0"
    "data"
    {{
        "provider" "1"
        "map" "1"
        "player" "1"
        "hero" "1"
        "abilities" "1"
        "items" "1"
        "couriers" "1"
        "buildings" "1"
        "draft" "1"
        "wearables" "1"
        "events" "1"
        "minimap" "1"
    }}
    "auth" {{ "token" "{escaped}" }}
}}
"#
    ))
}

pub fn install_gsi(port: u16, token: &str) -> Result<PathBuf> {
    let contents = config_contents(port, token)?;
    let dota = dota_dir().context("Dota 2 not found. Set DOKA_DOTA_DIR to the 'dota 2 beta' directory, or DOKA_STEAM_DIR to the Steam directory")?;
    let dir = dota.join("game/dota/cfg/gamestate_integration");
    fs::create_dir_all(&dir).with_context(|| format!("Create {}", dir.display()))?;
    let target = dir.join(CONFIG_NAME);
    if target.exists() {
        let old =
            fs::read_to_string(&target).with_context(|| format!("Read {}", target.display()))?;
        if old == contents {
            return Ok(target);
        }
        if !old.starts_with(&format!("\"{CONFIG_MARKER}\"")) {
            bail!(
                "Refusing to overwrite unrecognized config {}",
                target.display()
            );
        }
    }
    let temp = dir.join(format!(".{CONFIG_NAME}.{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("Install GSI config {}", target.display()))?;
    Ok(target)
}

fn steam64_to_account_id(value: &str) -> Option<String> {
    let account = value.parse::<u64>().ok()?.checked_sub(STEAM64_BASE)?;
    u32::try_from(account).ok().map(|id| id.to_string())
}

fn account_from_loginusers(text: &str) -> Option<String> {
    let tokens = tokens(text);
    let mut best: Option<(bool, u64, String)> = None;
    let mut index = 0;
    while index + 1 < tokens.len() {
        if let (Token::Text(steam), Token::Open) = (&tokens[index], &tokens[index + 1])
            && let Some(account) = steam64_to_account_id(steam)
        {
            let mut recent = false;
            let mut timestamp = 0;
            let mut end = index + 2;
            while end < tokens.len() && tokens[end] != Token::Close {
                if let (Some(Token::Text(key)), Some(Token::Text(value))) =
                    (tokens.get(end), tokens.get(end + 1))
                {
                    if key.eq_ignore_ascii_case("MostRecent") {
                        recent = value == "1";
                    }
                    if key.eq_ignore_ascii_case("Timestamp") {
                        timestamp = value.parse().unwrap_or(0);
                    }
                }
                end += 1;
            }
            if best
                .as_ref()
                .is_none_or(|(r, t, _)| (recent, timestamp) > (*r, *t))
            {
                best = Some((recent, timestamp, account));
            }
            index = end;
        }
        index += 1;
    }
    best.map(|(_, _, account)| account)
}

fn steam_login() -> Option<(PathBuf, String)> {
    steam_roots().into_iter().find_map(|root| {
        let text = fs::read_to_string(root.join("config/loginusers.vdf")).ok()?;
        Some((root, account_from_loginusers(&text)?))
    })
}

pub fn local_account_id() -> Option<String> {
    steam_login().map(|(_, account)| account)
}

pub fn avatar_cache_entry() -> Option<PathBuf> {
    let (root, account) = steam_login()?;
    let steam_id = STEAM64_BASE + account.parse::<u32>().ok()? as u64;
    let directory = root.join("config/avatarcache");
    ["png", "jpg", "jpeg"]
        .into_iter()
        .map(|extension| directory.join(format!("{steam_id}.{extension}")))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_installation_wins_over_leftover_folder() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let stale = temp.path().join("old Steam");
        let current = temp.path().join("current Steam library");
        for root in [&stale, &current] {
            fs::create_dir_all(root.join("steamapps/common/dota 2 beta/game/dota/cfg"))?;
        }
        fs::write(
            current.join("steamapps/appmanifest_570.acf"),
            "\"AppState\" { \"appid\" \"570\" }",
        )?;
        assert_eq!(
            dota_from_libraries(&[stale, current.clone()]),
            Some(current.join("steamapps/common/dota 2 beta"))
        );
        Ok(())
    }
    #[test]
    fn parses_library_paths_and_escapes() {
        let text = r#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" } "1" { "path" "D:\\Games with spaces\\SteamLibrary" } }"#;
        assert_eq!(
            library_paths(text),
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\Games with spaces\SteamLibrary")
            ]
        );
        assert_eq!(
            library_paths(r#""1" "/mnt/Games/Steam""#),
            vec![PathBuf::from("/mnt/Games/Steam")]
        );
    }
    #[test]
    fn account_ids_are_exact_and_bounded() {
        assert_eq!(
            steam64_to_account_id("76561198000265728"),
            Some("40000000".into())
        );
        assert_eq!(steam64_to_account_id("76561197960265727"), None);
        assert_eq!(steam64_to_account_id("invalid"), None);
        assert_eq!(steam64_to_account_id("18446744073709551615"), None);
    }
    #[test]
    fn selects_recent_account_before_timestamp() {
        let text = r#""users" { "76561197960265729" { "Timestamp" "999" "MostRecent" "0" } "76561197960265730" { "Timestamp" "1" "MostRecent" "1" } }"#;
        assert_eq!(account_from_loginusers(text), Some("2".into()));
        assert_eq!(
            account_from_loginusers(&text.replace("\"MostRecent\" \"1\"", "\"MostRecent\" \"0\"")),
            Some("1".into())
        );
    }
    #[test]
    fn config_escapes_tokens_and_uses_loopback() {
        let cfg = config_contents(3001, "abc\"\\def").expect("valid token");
        assert!(cfg.contains("http://127.0.0.1:3001/gsi"));
        assert!(cfg.contains(r#""token" "abc\"\\def""#));
        assert!(config_contents(3001, "abc\nxyz").is_err());
        assert!(config_contents(3001, "").is_err());
    }
}
