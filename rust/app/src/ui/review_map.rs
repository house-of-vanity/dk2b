//! Patch-bound terrain background for replay analysis.
//!
//! The public 7.42 terrain render is NOT proven pixel-identical to the 7.42a
//! hotfix. Valve's Nov 24 2026 notes mention terrain/pathing and visual-gap
//! corrections, so the UI identifies both the reference art and recorded build.
//! Never choose the current patch for an unknown historical build.
//!
//! Provenance:
//! - Valve 7.42 and 7.42a: https://www.dota2.com/patches/7.42 and
//!   https://www.dota2.com/news/updates/16749/
//! - Build identity: SteamTracking/GameTracking-Dota2 steam.inf at commits
//!   cc10a90fad3acf670f994feda0ab1b704a9a9ce4 (7047),
//!   42a295bc4f2764ecb82c8a80c5e9207167c0559a (7048),
//!   1151a0e9a7b96a5939ef259e7c0b99f480939556 (7049),
//!   e191b762894441f1742a056d0c7ea36ea74cc3f0 (7052).
//! - Map: https://github.com/whanyu1212/gem-dota/blob/bb923cbba476abe38ae8bcfe49d28074698878f1/assets/maps/README.md
//!   Render copyright Valve, all rights reserved. Fetch a pinned, hash-checked
//!   public copy on the user's machine; do not redistribute it in the package.
//! - Calibration: same commit src/gem/catalog/map.py, fitted to replay landmarks;
//!   conversion to signed GSI coordinates subtracts 16384 on both axes, as in
//!   crates/gem-core/src/collectors/players/inventory/teleport.rs. Its centered
//!   square has a small measured calibration error (7.41 landmarks <= 60 units).
use eframe::egui::{self, ColorImage, TextureHandle, TextureId};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const URL: &str = "https://raw.githubusercontent.com/whanyu1212/gem-dota/bb923cbba476abe38ae8bcfe49d28074698878f1/assets/maps/Game_map_7.42.jpg";
const SHA256: &str = "cbc9590038d44ccb024f20dae10be198750e12b4fd8264aa208835947273d698";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const CACHE_NAME: &str = "terrain-742-cbc9590038d4.jpg";
const MIN_X: f64 = 7487. - 16384.;
const MAX_X: f64 = 25809. - 16384.;
const MIN_Y: f64 = 7693. - 16384.;
const MAX_Y: f64 = 26015. - 16384.;

pub(super) struct MapBackground {
    pub texture: TextureId,
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub label: String,
}

fn verified_build(raw: &Value) -> Option<&'static str> {
    if raw["map"]["name"]
        .as_str()
        .is_some_and(|name| !matches!(name, "dota" | "dota_8" | "start"))
        || raw["map"]["customgamename"]
            .as_str()
            .is_some_and(|name| !name.is_empty())
    {
        return None;
    }
    let v = &raw["dk2b_game_version"];
    match (
        v["client"].as_str()?,
        v["server"].as_str()?,
        v["revision"].as_str()?,
    ) {
        ("7047", "7047", "11363779") => Some("7047"),
        ("7048", "7048", "11364761") => Some("7048"),
        ("7049", "7049", "11364989") => Some("7049"),
        ("7052", "7052", "11365878") => Some("7052"),
        _ => None,
    }
}

pub(super) fn technical_label(raw: &Value) -> (String, String) {
    let build = raw["dk2b_game_version"]["client"]
        .as_str()
        .filter(|v| !v.is_empty());
    let label = match (verified_build(raw), build) {
        (Some(build), _) => format!("Dota 7.42a · {build}"),
        (_, Some(build)) => format!("Dota · {build}"),
        _ => "Dota · —".into(),
    };
    let detail = if let Some(build) = verified_build(raw) {
        format!("7.42 terrain reference / 7.42a build {build}")
    } else {
        "World-coordinate schematic (+/- 10000, not game terrain)".into()
    };
    (label, detail)
}

fn hash_matches(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= MAX_BYTES && format!("{:x}", Sha256::digest(bytes)) == SHA256
}

fn read_bounded(reader: impl Read) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(hash_matches(&bytes), "Map reference fingerprint mismatch");
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> anyhow::Result<ColorImage> {
    anyhow::ensure!(hash_matches(bytes), "Map reference fingerprint mismatch");
    let source = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)?;
    // The published full frame is rectangular; the calibrated world window is
    // its centered square of side 2259. Crop, never stretch, then downsample
    // locally to limit GUI texture memory. Integer crop introduces <1 px error.
    anyhow::ensure!(
        source.width() == 2400 && source.height() == 2259,
        "Unexpected map dimensions"
    );
    let side = source.height();
    let square = source
        .crop_imm((source.width() - side) / 2, 0, side, side)
        .resize_exact(768, 768, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [square.width() as usize, square.height() as usize],
        square.as_raw(),
    ))
}

fn cache_write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(hash_matches(bytes), "Map reference fingerprint mismatch");
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("No map cache directory"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

fn load() -> anyhow::Result<ColorImage> {
    let cache = crate::platform::data_dir()?.join("maps").join(CACHE_NAME);
    if let Ok(bytes) = fs::File::open(&cache)
        .map_err(Into::into)
        .and_then(read_bounded)
    {
        return decode(&bytes);
    }
    // Fixed public source: no match ID, player information, local token or
    // authorization header leaves the machine. Do not follow redirects.
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client.get(URL).send()?.error_for_status()?;
    let bytes = read_bounded(response)?;
    let image = decode(&bytes)?;
    // A read-only cache directory doesn't prevent use for this run.
    let _ = cache_write(&cache, &bytes);
    Ok(image)
}

enum Cached {
    Missing,
    Loading,
    Decoded(ColorImage),
    Uploaded(TextureHandle),
    Failed(Instant),
}

fn result(texture: TextureId, build: &str) -> MapBackground {
    MapBackground {
        texture,
        min_x: MIN_X,
        max_x: MAX_X,
        min_y: MIN_Y,
        max_y: MAX_Y,
        label: format!("7.42 terrain reference / 7.42a build {build}"),
    }
}

/// Loads/decompresses the map off the UI thread; holds a single uploaded
/// texture in the egui context. A missing/failed/unknown patch falls back.
pub(super) fn background(
    ui: &egui::Ui,
    raw: &Value,
    _match_start_ms: Option<i64>,
) -> Option<MapBackground> {
    // Recording date and provider.version alone cannot prove a map version.
    let build = verified_build(raw)?;
    if cfg!(test) {
        // Rendering tests never create real user cache or network requests.
        return None;
    }
    let ctx = ui.ctx();
    let cache = ctx.data_mut(|data| {
        let id = egui::Id::new(("review-map-background", SHA256));
        data.get_temp::<Arc<Mutex<Cached>>>(id).unwrap_or_else(|| {
            let cache = Arc::new(Mutex::new(Cached::Missing));
            data.insert_temp(id, cache.clone());
            cache
        })
    });
    let mut state = cache.lock().ok()?;
    if let Cached::Uploaded(texture) = &*state {
        return Some(result(texture.id(), build));
    }
    if matches!(*state, Cached::Decoded(_)) {
        let Cached::Decoded(image) = std::mem::replace(&mut *state, Cached::Missing) else {
            unreachable!()
        };
        let texture = ctx.load_texture("dota-7.42-terrain", image, egui::TextureOptions::LINEAR);
        let id = texture.id();
        *state = Cached::Uploaded(texture);
        return Some(result(id, build));
    }
    if matches!(*state, Cached::Loading)
        || matches!(*state, Cached::Failed(at) if at.elapsed() < Duration::from_secs(120))
    {
        return None;
    }
    *state = Cached::Loading;
    drop(state);
    let repaint = ctx.clone();
    let worker_cache = cache.clone();
    if std::thread::Builder::new()
        .name("dota-map-reference".into())
        .spawn(move || {
            let loaded = load()
                .map(Cached::Decoded)
                .unwrap_or_else(|_| Cached::Failed(Instant::now()));
            if let Ok(mut state) = worker_cache.lock() {
                *state = loaded;
            }
            repaint.request_repaint();
        })
        .is_err()
        && let Ok(mut state) = cache.lock()
    {
        *state = Cached::Failed(Instant::now());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build(client: &str, revision: &str) -> Value {
        json!({"map":{"name":"dota"},"dk2b_game_version":{"client":client,"server":client,"revision":revision},"provider":{"version":48}})
    }

    #[test]
    fn patch_reference_requires_exact_recorded_build() {
        assert_eq!(verified_build(&build("7047", "11363779")), Some("7047"));
        assert_eq!(verified_build(&build("7048", "11364761")), Some("7048"));
        assert_eq!(verified_build(&build("7049", "11364989")), Some("7049"));
        assert_eq!(verified_build(&build("7052", "11365878")), Some("7052"));
        assert_eq!(verified_build(&build("7052", "11363779")), None);
        assert_eq!(verified_build(&build("7053", "11365878")), None);
        assert_eq!(verified_build(&json!({"provider":{"version":48}})), None);
        let mut raw = build("7049", "11364989");
        raw["map"]["customgamename"] = json!("custom");
        assert_eq!(verified_build(&raw), None);
    }

    #[test]
    fn calibrated_square_is_fixed_and_signed() {
        assert_eq!((MIN_X, MAX_X, MIN_Y, MAX_Y), (-8897., 9425., -8691., 9631.));
        assert_eq!(MAX_X - MIN_X, MAX_Y - MIN_Y);
        assert!((MIN_X..=MAX_X).contains(&0.));
        assert!((MIN_Y..=MAX_Y).contains(&0.));
        assert!(!hash_matches(b"invalid"));
        assert!(decode(b"invalid").is_err());
    }
}
