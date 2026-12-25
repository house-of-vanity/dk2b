use egui::TextureId;
use serde_json::Value;
pub struct MapBackground {
    pub texture: TextureId,
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub label: String,
}

pub fn verified_build(raw: &Value) -> Option<&'static str> {
    crate::lanes::verified_742a_build(raw)
}
pub fn technical_label(raw: &Value) -> (String, String) {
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

use egui::ColorImage;
use sha2::{Digest, Sha256};
pub const URL: &str = "https://raw.githubusercontent.com/whanyu1212/gem-dota/bb923cbba476abe38ae8bcfe49d28074698878f1/assets/maps/Game_map_7.42.jpg";
pub const SHA256: &str = "cbc9590038d44ccb024f20dae10be198750e12b4fd8264aa208835947273d698";
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const CACHE_NAME: &str = "terrain-742-cbc9590038d4.jpg";
pub const MIN_X: f64 = 7487. - 16384.;
pub const MAX_X: f64 = 25809. - 16384.;
pub const MIN_Y: f64 = 7693. - 16384.;
pub const MAX_Y: f64 = 26015. - 16384.;

pub fn hash_matches(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= MAX_BYTES && format!("{:x}", Sha256::digest(bytes)) == SHA256
}

pub fn decode(bytes: &[u8]) -> anyhow::Result<ColorImage> {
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

pub fn background(texture: TextureId, raw: &Value) -> Option<MapBackground> {
    let build = verified_build(raw)?;
    Some(MapBackground {
        texture,
        min_x: MIN_X,
        max_x: MAX_X,
        min_y: MIN_Y,
        max_y: MAX_Y,
        label: format!("7.42 terrain reference / 7.42a build {build}"),
    })
}
