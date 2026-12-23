//! Versioned, bounded local transport. The game receives paint data, never daemon credentials.
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::PathBuf,
    sync::{Arc, Weak},
};

pub const VERSION: u32 = 3;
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

pub fn raven_endpoint() -> Option<PathBuf> {
    Some(endpoint_path()?.with_file_name("ravenswatch-vulkan.json"))
}

pub fn raven_enabled() -> bool {
    raven_endpoint().is_some_and(|p| p.with_extension("enabled").is_file())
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
    #[serde(with = "serde_bytes")]
    pub rgba: Vec<u8>,
    pub options: egui::TextureOptions,
    /// Only present on a patch in transit. Snapshots always contain complete pixels.
    pub pos: Option<[usize; 2]>,
    #[serde(skip)]
    pub change: Option<(Weak<Texture>, Arc<Texture>)>,
}

impl Texture {
    pub fn apply(self: &Arc<Self>, previous: Option<&Arc<Self>>) -> io::Result<Arc<Self>> {
        let invalid = || io::Error::other("invalid HUD texture");
        let [w, h] = self.size;
        if w == 0
            || h == 0
            || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(self.rgba.len())
        {
            return Err(invalid());
        }
        let Some([x, y]) = self.pos else {
            return Ok(self.clone());
        };
        let old = previous.ok_or_else(invalid)?;
        let [width, height] = old.size;
        if x > width || y > height || w > width - x || h > height - y || self.id != old.id {
            return Err(invalid());
        }
        let mut next = (**old).clone();
        for (row, src) in self.rgba.chunks_exact(w * 4).enumerate() {
            let start = ((row + y) * width + x) * 4;
            next.rgba[start..start + src.len()].copy_from_slice(src);
        }
        next.options = self.options;
        next.change = Some((Arc::downgrade(old), self.clone()));
        Ok(Arc::new(next))
    }

    /// Both the network and GPU can skip frames independently. A patch is
    /// usable only on its exact base, including after a reconnect.
    pub fn upload(&self, base: &Weak<Self>) -> &Self {
        if let Some((old, patch)) = &self.change
            && old.ptr_eq(base)
        {
            return patch;
        }
        self
    }
}

pub type Meshes = Vec<(egui::Rect, Arc<egui::Mesh>)>;
pub type Textures = Vec<Arc<Texture>>;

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
    pub meshes: Arc<Meshes>,
    pub texture_version: u64,
    pub textures: Arc<Textures>,
    pub reuse_meshes: bool,
    /// Meshes reused by draw index, with the current clipping rectangle.
    pub reused: Vec<(u32, egui::Rect)>,
    pub removed: Vec<egui::TextureId>,
}

impl Frame {
    pub fn delta(&self, previous: Option<&Self>) -> Self {
        let mut out = self.clone();
        let Some(old) = previous else { return out };
        if Arc::ptr_eq(&old.meshes, &self.meshes) {
            out.meshes = Arc::default();
            out.reuse_meshes = true;
        } else {
            let mut changed = Vec::new();
            let mut same = old.meshes.len() == self.meshes.len();
            for (i, (clip, mesh)) in self.meshes.iter().enumerate() {
                if let Some((old_clip, prev)) = old.meshes.get(i)
                    && prev == mesh
                {
                    out.reused.push((i as u32, *clip));
                    same &= clip == old_clip;
                } else {
                    same = false;
                    changed.push((*clip, mesh.clone()));
                }
            }
            if same {
                out.reused.clear();
                out.reuse_meshes = true;
            }
            out.meshes = Arc::new(changed);
        }
        if Arc::ptr_eq(&old.textures, &self.textures) {
            out.textures = Arc::default();
        } else {
            let mut changed = Vec::new();
            for t in self.textures.iter() {
                if let Some(prev) = old.textures.iter().find(|p| p.id == t.id) {
                    if Arc::ptr_eq(prev, t) {
                        continue;
                    }
                    if let Some((base, patch)) = &t.change
                        && base.ptr_eq(&Arc::downgrade(prev))
                    {
                        changed.push(patch.clone());
                        continue;
                    }
                }
                changed.push(t.clone());
            }
            out.textures = Arc::new(changed);
            out.removed = old
                .textures
                .iter()
                .filter(|t| !self.textures.iter().any(|n| n.id == t.id))
                .map(|t| t.id)
                .collect();
        }
        out
    }

    pub fn restore(&mut self, previous: &Self) -> io::Result<()> {
        if std::mem::take(&mut self.reuse_meshes) {
            self.meshes = previous.meshes.clone();
        } else if self.meshes.iter().any(|(_, mesh)| !mesh.is_valid()) {
            return Err(io::Error::other("invalid HUD geometry"));
        } else if !self.reused.is_empty() {
            let mut meshes = Vec::with_capacity(self.meshes.len() + self.reused.len());
            let mut changed = self.meshes.iter();
            for (i, clip) in self.reused.drain(..) {
                let i = i as usize;
                if i < meshes.len()
                    || i >= previous.meshes.len()
                    || i - meshes.len() > changed.len()
                {
                    return Err(io::Error::other("invalid HUD mesh index"));
                }
                meshes.extend(changed.by_ref().take(i - meshes.len()).cloned());
                meshes.push((clip, previous.meshes[i].1.clone()));
            }
            meshes.extend(changed.cloned());
            self.meshes = Arc::new(meshes);
        }
        if self.textures.is_empty() && self.removed.is_empty() {
            self.textures = previous.textures.clone();
        } else {
            let mut all = previous.textures.as_ref().clone();
            all.retain(|t| !self.removed.contains(&t.id));
            self.removed.clear();
            for t in self.textures.iter() {
                if let Some(slot) = all.iter_mut().find(|old| old.id == t.id) {
                    *slot = t.apply(Some(slot))?;
                } else {
                    all.push(t.apply(None)?);
                }
            }
            self.textures = Arc::new(all);
        }
        Ok(())
    }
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

    fn texture(pos: Option<[usize; 2]>, size: [usize; 2], value: u8) -> Arc<Texture> {
        Arc::new(Texture {
            id: egui::TextureId::Managed(0),
            size,
            pos,
            options: Default::default(),
            change: None,
            rgba: vec![value; size[0] * size[1] * 4],
        })
    }

    fn exchange(frame: &Frame, old: Option<&Frame>, received: &Frame) -> Frame {
        let mut bytes = vec![];
        write(&mut bytes, &frame.delta(old)).unwrap();
        let mut next: Frame = read(&mut bytes.as_slice()).unwrap();
        next.restore(received).unwrap();
        next
    }

    #[test]
    fn atlas_patch_survives_skipped_updates_and_reconnect() {
        let frame = |t| Frame {
            textures: Arc::new(vec![t]),
            ..Default::default()
        };
        let a = frame(texture(None, [4, 3], 0));
        let b = frame(
            texture(Some([1, 1]), [1, 2], 7)
                .apply(Some(&a.textures[0]))
                .unwrap(),
        );
        let c = frame(
            texture(Some([3, 0]), [1, 1], 9)
                .apply(Some(&b.textures[0]))
                .unwrap(),
        );
        let first = exchange(&a, None, &Frame::default());
        let second = exchange(&b, Some(&a), &first);
        let third = exchange(&c, Some(&b), &second);
        let t = &third.textures[0];
        assert_eq!(&t.rgba[12..16], &[9; 4]);
        assert_eq!(&t.rgba[20..24], &[7; 4]);
        assert_eq!(&t.rgba[36..40], &[7; 4]);
        assert_eq!(t.upload(&Arc::downgrade(&second.textures[0])).rgba.len(), 4);
        assert_eq!(t.upload(&Arc::downgrade(&first.textures[0])).rgba.len(), 48);
        assert_eq!(c.delta(Some(&a)).textures[0].pos, None);
        assert_eq!(exchange(&c, Some(&a), &first).textures[0].rgba, t.rgba);
        assert_eq!(
            exchange(&c, None, &Frame::default()).textures[0].rgba,
            t.rgba
        );
        assert!(
            exchange(&Frame::default(), Some(&c), &third)
                .textures
                .is_empty()
        );
    }

    #[test]
    fn invalid_patches_never_reach_the_gpu() {
        let base = texture(None, [4, 3], 0);
        for pos in [[usize::MAX, 0], [4, 1], [0, 2]] {
            assert!(texture(Some(pos), [1, 2], 1).apply(Some(&base)).is_err());
        }
        assert!(texture(Some([0, 0]), [1, 1], 1).apply(None).is_err());
    }

    #[test]
    fn motion_clipping_and_changing_one_mesh_preserve_the_other_buffers() {
        let mesh = |id| {
            (
                egui::Rect::EVERYTHING,
                Arc::new(egui::Mesh::with_texture(egui::TextureId::Managed(id))),
            )
        };
        let first = Frame {
            meshes: Arc::new(vec![mesh(0), mesh(1), mesh(2)]),
            ..Default::default()
        };
        let mut next = first.clone();
        next.origin = [18., 31.];
        next.pixels_per_point = 1.5;
        assert!(next.delta(Some(&first)).reuse_meshes);
        let received = exchange(&next, Some(&first), &first);
        assert!(Arc::ptr_eq(&received.meshes, &first.meshes));
        let mut changed = vec![mesh(0), mesh(3), mesh(2)];
        changed[0].0 = egui::Rect::ZERO;
        next.meshes = Arc::new(changed);
        assert_eq!(next.delta(Some(&first)).meshes.len(), 1);
        let received = exchange(&next, Some(&first), &first);
        assert_eq!(received.meshes, next.meshes);
        assert!(Arc::ptr_eq(&received.meshes[2].1, &first.meshes[2].1));
        next.meshes = Arc::default();
        assert!(exchange(&next, Some(&first), &first).meshes.is_empty());
    }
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
