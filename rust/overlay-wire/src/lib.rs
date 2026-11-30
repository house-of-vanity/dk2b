//! Versioned, bounded local transport. The game receives paint data, never daemon credentials.
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

pub const VERSION: u32 = 2;
pub const MAX_PACKET: u64 = 64 * 1024 * 1024;
pub const LAYER_NAME: &str = "VK_LAYER_DK2B_overlay";

pub fn endpoint_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DK2B_VULKAN_ENDPOINT") {
        return Some(path.into());
    }
    Some(
        directories::ProjectDirs::from("io", "Doka", "Doka2 Buddy")?
            .data_local_dir()
            .join("vulkan-endpoint.json"),
    )
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    pub version: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Input {
    pub token: String,
    pub version: u32,
    pub extent: [u32; 2],
    pub events: Vec<egui::Event>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Texture {
    pub id: egui::TextureId,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub options: egui::TextureOptions,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Frame {
    pub sequence: u64,
    pub visible: bool,
    pub interactive: bool,
    pub pixels_per_point: f32,
    pub origin: [f32; 2],
    pub size: [f32; 2],
    /// Interactive popups in swapchain pixels, in addition to the HUD rectangle.
    pub popup_rects: Vec<egui::Rect>,
    pub wants_keyboard: bool,
    pub opacity: f32,
    pub meshes: Vec<(egui::Rect, egui::Mesh)>,
    pub texture_version: u64,
    pub textures: std::sync::Arc<Vec<Texture>>,
}

pub fn write<T: Serialize>(out: &mut impl Write, value: &T) -> io::Result<()> {
    let bytes = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PACKET)
        .serialize(value)
        .map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX_PACKET {
        return Err(io::Error::other("overlay packet too large"));
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)
}

pub fn read<T: serde::de::DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length as u64 > MAX_PACKET {
        return Err(io::Error::other("overlay packet too large"));
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes)?;
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PACKET)
        .reject_trailing_bytes()
        .deserialize(&bytes)
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_oversized_packets_before_reading_body() {
        assert!(read::<Frame>(&mut (MAX_PACKET as u32 + 1).to_le_bytes().as_slice()).is_err());
    }
    #[test]
    fn frame_round_trip() {
        let mut data = Vec::new();
        write(
            &mut data,
            &Frame {
                visible: true,
                opacity: 0.78,
                ..Default::default()
            },
        )
        .unwrap();
        let frame: Frame = read(&mut data.as_slice()).unwrap();
        assert!(frame.visible);
        assert_eq!(frame.opacity, 0.78);
    }
}
