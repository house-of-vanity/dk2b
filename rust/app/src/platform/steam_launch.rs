//! Surgical KeyValues editing: preserve every byte outside Dota's LaunchOptions value.
use super::*;
use std::ops::Range;

#[derive(Debug)]
struct Node {
    name: String,
    value: Option<(String, Range<usize>)>,
    children: Vec<Node>,
    close: usize,
}
struct Parser<'a> {
    text: &'a str,
    at: usize,
}
impl Parser<'_> {
    fn whitespace(&mut self) {
        loop {
            while self
                .text
                .as_bytes()
                .get(self.at)
                .is_some_and(u8::is_ascii_whitespace)
            {
                self.at += 1;
            }
            if self.text[self.at..].starts_with("//") {
                self.at += self.text[self.at..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.at);
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> Result<(String, Range<usize>)> {
        self.whitespace();
        let start = self.at;
        let bytes = self.text.as_bytes();
        let mut value = Vec::new();
        if bytes.get(self.at) == Some(&b'"') {
            self.at += 1;
            while let Some(&byte) = bytes.get(self.at) {
                self.at += 1;
                if byte == b'"' {
                    return Ok((String::from_utf8(value)?, start..self.at));
                }
                if byte == b'\\' && matches!(bytes.get(self.at), Some(b'\\' | b'"')) {
                    value.push(bytes[self.at]);
                    self.at += 1;
                } else {
                    value.push(byte);
                }
            }
            bail!("Unterminated Steam config string");
        }
        while bytes
            .get(self.at)
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'{' | b'}'))
        {
            value.push(bytes[self.at]);
            self.at += 1;
        }
        anyhow::ensure!(!value.is_empty(), "Malformed Steam config");
        Ok((String::from_utf8(value)?, start..self.at))
    }
    fn nodes(&mut self, depth: usize) -> Result<(Vec<Node>, usize)> {
        anyhow::ensure!(depth <= 32, "Steam config nested too deeply");
        let mut nodes = vec![];
        loop {
            self.whitespace();
            match self.text.as_bytes().get(self.at) {
                None => {
                    anyhow::ensure!(depth == 0, "Unclosed Steam config block");
                    return Ok((nodes, self.at));
                }
                Some(b'}') => {
                    anyhow::ensure!(depth > 0, "Unexpected Steam config brace");
                    let close = self.at;
                    self.at += 1;
                    return Ok((nodes, close));
                }
                _ => {}
            }
            let (name, _) = self.word()?;
            self.whitespace();
            if self.text.as_bytes().get(self.at) == Some(&b'{') {
                self.at += 1;
                let (children, close) = self.nodes(depth + 1)?;
                nodes.push(Node {
                    name,
                    children,
                    close,
                    value: None,
                });
            } else {
                let value = self.word()?;
                nodes.push(Node {
                    name,
                    value: Some(value),
                    children: vec![],
                    close: 0,
                });
            }
        }
    }
}
fn options(old: &str, vulkan: bool) -> Result<String> {
    // Quoted argument values remain opaque. Never remove text inside +exec/file names.
    let bytes = old.as_bytes();
    let mut at = 0;
    let mut ranges = vec![];
    let mut has_gsi = false;
    let mut has_vulkan = false;
    let mut conflicts = false;
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let start = at;
        let mut quoted = false;
        while at < bytes.len() {
            match bytes[at] {
                b'\\' if bytes.get(at + 1) == Some(&b'"') => at += 2,
                b'"' => {
                    quoted = !quoted;
                    at += 1;
                }
                b if b.is_ascii_whitespace() && !quoted => break,
                _ => at += 1,
            }
        }
        anyhow::ensure!(!quoted, "Unbalanced quotes in Steam launch options");
        let arg = old[start..at].to_ascii_lowercase();
        has_gsi |= arg == "-gamestateintegration";
        has_vulkan |= arg == "-vulkan";
        let conflict = matches!(
            arg.as_str(),
            "-dx9" | "-dx11" | "-dx12" | "-d3d9" | "-d3d11" | "-d3d12" | "-gl" | "-opengl"
        );
        conflicts |= conflict;
        if vulkan && (conflict || arg == "-vulkan") {
            ranges.push(start..at);
        }
    }
    if has_gsi && (!vulkan || (has_vulkan && !conflicts)) {
        return Ok(old.to_owned());
    }
    let mut next = old.to_owned();
    for range in ranges.into_iter().rev() {
        next.replace_range(range, "");
    }
    next = next.trim().to_owned();
    if !has_gsi {
        if !next.is_empty() {
            next.push(' ');
        }
        next.push_str("-gamestateintegration");
    }
    if vulkan {
        if !next.is_empty() {
            next.push(' ');
        }
        next.push_str("-vulkan");
    }
    Ok(next)
}
fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(any(windows, test))]
fn vulkan_dlc_installed(text: &str) -> Option<bool> {
    let (nodes, _) = Parser { text, at: 0 }.nodes(0).ok()?;
    let app = nodes
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case("AppState"))?;
    let field = |n: &Node, key: &str, value: &str| {
        n.children.iter().any(|c| {
            c.name.eq_ignore_ascii_case(key) && c.value.as_ref().is_some_and(|(v, _)| v == value)
        })
    };
    if !field(app, "appid", "570") {
        return None;
    }
    let installed = app
        .children
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case("InstalledDepots") && n.value.is_none())?;
    // The common Vulkan depot contains the shaders. The Windows-specific depot can be empty.
    Some(
        installed
            .children
            .iter()
            .any(|d| d.name == "401535" && field(d, "dlcappid", "476580")),
    )
}

#[cfg(windows)]
pub(crate) fn vulkan_dlc_notice() -> &'static str {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let installed = dota_dir()
        .and_then(|d| fs::read_to_string(d.parent()?.parent()?.join("appmanifest_570.acf")).ok())
        .and_then(|text| vulkan_dlc_installed(&text));
    if installed == Some(true) {
        return "Dota setup saved. Restart Dota.";
    }
    if installed == Some(false) {
        let url: Vec<u16> = "steam://install/476580\0".encode_utf16().collect();
        let null = std::ptr::null();
        // SAFETY: shell dispatch of a fixed, NUL-terminated URI. Optional arguments are null.
        #[allow(unsafe_code)]
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                null,
                url.as_ptr(),
                null,
                null,
                SW_SHOWNORMAL,
            )
        };
        if result as isize > 32 {
            return "Vulkan Support requested from Steam. If no download starts, enable it in Dota 2 → Properties → DLC.";
        }
    }
    "Dota setup saved. Check Vulkan Support in Steam → Dota 2 → Properties → DLC."
}

pub(super) fn edit(text: &str, vulkan: bool) -> Result<String> {
    anyhow::ensure!(text.len() < 16 * 1024 * 1024, "Steam config too large");
    let (nodes, _) = Parser { text, at: 0 }.nodes(0)?;
    let path = [
        "UserLocalConfigStore",
        "Software",
        "Valve",
        "Steam",
        "apps",
        "570",
    ];
    let mut current = &nodes;
    let mut parent = None;
    for (index, name) in path.iter().enumerate() {
        let matches: Vec<_> = current
            .iter()
            .filter(|n| n.name.eq_ignore_ascii_case(name))
            .collect();
        anyhow::ensure!(matches.len() <= 1, "Ambiguous Steam config section: {name}");
        if let Some(node) = matches.first() {
            anyhow::ensure!(node.value.is_none(), "Invalid Steam config section: {name}");
            current = &node.children;
            parent = Some(*node);
        } else {
            let parent = parent.context("UserLocalConfigStore missing from Steam config")?;
            let mut insertion = format!("\n\"LaunchOptions\" {}\n", quote(&options("", vulkan)?));
            for name in path[index..].iter().rev() {
                insertion = format!("\n{}\n{{{insertion}}}\n", quote(name));
            }
            let mut next = text.to_owned();
            next.insert_str(parent.close, &insertion);
            return Ok(next);
        }
    }
    let found: Vec<_> = current
        .iter()
        .filter(|n| n.name.eq_ignore_ascii_case("LaunchOptions"))
        .collect();
    anyhow::ensure!(found.len() <= 1, "Duplicate Dota LaunchOptions");
    let mut next = text.to_owned();
    if let Some(node) = found.first() {
        let (old, range) = node.value.as_ref().context("Invalid Dota LaunchOptions")?;
        let merged = options(old, vulkan)?;
        if merged != *old {
            next.replace_range(range.clone(), &quote(&merged));
        }
    } else {
        next.insert_str(
            parent.unwrap().close,
            &format!("\n\"LaunchOptions\" {}\n", quote(&options("", vulkan)?)),
        );
    }
    Ok(next)
}

fn steam_running() -> Result<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("tasklist.exe")
            .args(["/FI", "IMAGENAME eq steam.exe", "/FO", "CSV", "/NH"])
            .creation_flags(0x08000000)
            .output()?;
        anyhow::ensure!(
            out.status.success(),
            "Cannot check whether Steam is running"
        );
        return Ok(String::from_utf8_lossy(&out.stdout)
            .to_ascii_lowercase()
            .contains("\"steam.exe\""));
    }
    #[cfg(target_os = "linux")]
    {
        for entry in fs::read_dir("/proc")?.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
                && fs::read_to_string(entry.path().join("comm")).is_ok_and(|s| s.trim() == "steam")
            {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        bail!("Steam setup unavailable on this platform");
    }
}

pub fn configure_dota_launch(vulkan: bool) -> Result<()> {
    let (root, account) =
        steam_login().context("Steam account not found. Sign into Steam once first.")?;
    let path = root
        .join("userdata")
        .join(account)
        .join("config/localconfig.vdf");
    let original = fs::read_to_string(&path)
        .with_context(|| format!("Read Steam config {}", path.display()))?;
    let next = edit(&original, vulkan)?;
    if next == original {
        return Ok(());
    }
    if steam_running()? {
        bail!(
            "Close Steam, then save Dota setup again. Or add -gamestateintegration{} in Dota → Properties → Launch Options.",
            if vulkan { " -vulkan" } else { "" }
        );
    }
    let backup = path.with_extension(format!("vdf.dk2b-{}.bak", uuid::Uuid::new_v4()));
    fs::copy(&path, &backup).context("Back up Steam launch options")?;
    // Check again immediately before replacement; never overwrite unrelated concurrent changes.
    anyhow::ensure!(
        fs::read_to_string(&path)? == original && !steam_running()?,
        "Steam config changed; close Steam and retry"
    );
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(next.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vulkan_dlc_checks_installed_payload_in_the_dota_manifest() {
        let manifest = |depots: &str| {
            format!(
                r#""AppState" {{ "appid" "570" "InstalledDepots" {{ {depots} }} "UserConfig" {{ "optionaldlc" "476580" }} }}"#
            )
        };
        assert_eq!(
            vulkan_dlc_installed(&manifest(r#""401535" { "dlcappid" "476580" }"#)),
            Some(true)
        );
        assert_eq!(
            vulkan_dlc_installed(&manifest(r#""401536" { "dlcappid" "476580" }"#)),
            Some(false)
        );
        assert_eq!(vulkan_dlc_installed(&manifest("")), Some(false));
        assert_eq!(vulkan_dlc_installed(r#""AppState" {"#), None);
    }
    #[test]
    fn surgical_edit_preserves_other_games_and_arguments() {
        let text = r#"// header
"UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" {
"123" { "LaunchOptions" "-dx11" }
"570" { "Other" "keep" "LaunchOptions" "+exec \"my -dx11 config.cfg\" -dx11 -novid" }
} } } } } // tail"#;
        let next = edit(text, true).unwrap();
        assert!(next.contains(r#""123" { "LaunchOptions" "-dx11" }"#));
        assert!(
            next.contains(r#"+exec \"my -dx11 config.cfg\"  -novid -gamestateintegration -vulkan"#)
        );
        assert!(next.ends_with("// tail"));
        assert_eq!(edit(&next, true).unwrap(), next);
    }
    #[test]
    fn inserts_missing_dota_without_rewriting_other_sections() {
        let old = "\"UserLocalConfigStore\" { \"Other\" \"untouched\" }";
        let next = edit(old, true).unwrap();
        assert!(next.starts_with("\"UserLocalConfigStore\" { \"Other\" \"untouched\" "));
        assert!(next.contains("-gamestateintegration -vulkan"));
        assert_eq!(edit(&next, true).unwrap(), next);
    }
    #[test]
    fn window_mode_keeps_user_graphics_api() {
        assert_eq!(
            options("-vulkan -novid", false).unwrap(),
            "-vulkan -novid -gamestateintegration"
        );
        assert_eq!(
            options("-dx11 -gamestateintegration", false).unwrap(),
            "-dx11 -gamestateintegration"
        );
        assert!(options("+exec \"broken", true).is_err());
        assert!(edit("\"UserLocalConfigStore\" {", true).is_err());
    }
}
