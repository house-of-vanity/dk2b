//! Publish one small portrait from the selected Steam account. Peers exchange
//! content hashes and normalized PNGs; local Steam IDs and paths stay local.
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageFormat, ImageReader, imageops::FilterType};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub const MAX_BYTES: usize = 11 * 1024;
const SIDE: u32 = 48;
const MAX_SOURCE: u64 = 4 * 1024 * 1024;

pub use dk2b_dota_assets::valid_hash;

#[derive(Clone)]
pub struct AvatarStore {
    directory: PathBuf,
}

impl AvatarStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            directory: data_dir.join("icons/avatars"),
        }
    }

    fn path(&self, hash: &str) -> Result<PathBuf> {
        ensure!(valid_hash(hash), "Invalid avatar hash");
        Ok(self.directory.join(format!("{hash}.png")))
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.path(hash).is_ok_and(|p| p.is_file())
    }

    pub fn get(&self, hash: &str) -> Result<Vec<u8>> {
        let bytes = bounded_read(&self.path(hash)?, MAX_BYTES as u64)?;
        ensure!(
            blake3::hash(&bytes).to_hex().as_str() == hash,
            "Avatar checksum mismatch"
        );
        Ok(bytes)
    }

    pub fn put(&self, hash: &str, png: &[u8]) -> Result<()> {
        let path = self.path(hash)?;
        ensure!(
            png.len() <= MAX_BYTES && blake3::hash(png).to_hex().as_str() == hash,
            "Invalid avatar size or checksum"
        );
        ensure!(
            ImageReader::with_format(Cursor::new(png), ImageFormat::Png).into_dimensions()?
                == (SIDE, SIDE),
            "Invalid avatar dimensions"
        );
        let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(2 * 1024 * 1024);
        reader.limits(limits);
        reader.decode().context("Invalid avatar image")?;
        if self.get(hash).is_ok() {
            return Ok(());
        }
        fs::create_dir_all(&self.directory)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        temp.write_all(png)?;
        temp.persist(path)?;
        Ok(())
    }
}

fn bounded_read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "Avatar image too large");
    Ok(data)
}

fn normalize(data: &[u8]) -> Result<Vec<u8>> {
    let reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let (width, height) = reader.into_dimensions()?;
    ensure!(
        width > 0 && height > 0 && width <= 2048 && height <= 2048,
        "Unexpected Steam avatar dimensions"
    );
    let thumb = image::load_from_memory(data)?
        .resize_to_fill(SIDE, SIDE, FilterType::Lanczos3)
        .to_rgb8();
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(thumb).write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

type Fingerprint = (PathBuf, u64, Option<SystemTime>);

fn refresh(
    store: &AvatarStore,
    last: &mut Option<Fingerprint>,
    path: Option<PathBuf>,
) -> Result<Option<String>> {
    let Some(path) = path else {
        *last = None;
        return Ok(None);
    };
    let meta = fs::metadata(&path)?;
    let fingerprint = (path.clone(), meta.len(), meta.modified().ok());
    if last.as_ref() == Some(&fingerprint) {
        return Ok(None);
    }
    let png = normalize(&bounded_read(&path, MAX_SOURCE)?)?;
    let hash = blake3::hash(&png).to_hex().to_string();
    store.put(&hash, &png)?;
    *last = Some(fingerprint);
    Ok(Some(hash))
}

pub fn watch_local(dir: PathBuf, quit: CancellationToken) -> watch::Receiver<Option<String>> {
    let (sender, receiver) = watch::channel(None);
    tokio::spawn(async move {
        let mut last = None;
        let store = AvatarStore::new(&dir);
        loop {
            let scan_store = store.clone();
            let work = tokio::task::spawn_blocking(move || {
                let mut seen = last;
                let path = crate::platform::avatar_cache_entry();
                let missing = path.is_none();
                let result = refresh(&scan_store, &mut seen, path);
                (seen, missing, result)
            })
            .await;
            let Ok((seen, missing, result)) = work else {
                break;
            };
            last = seen;
            match result {
                Ok(Some(hash)) => {
                    sender.send_if_modified(|value| {
                        if value.as_ref() == Some(&hash) {
                            false
                        } else {
                            *value = Some(hash);
                            true
                        }
                    });
                }
                Ok(None) if missing => {
                    sender.send_if_modified(|value| value.take().is_some());
                }
                _ => {}
            }
            tokio::select! {
                _ = quit.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            }
        }
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_thumbnail_is_portable_and_corrupt_transfers_are_rejected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = AvatarStore::new(dir.path());
        let mut jpeg = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(180, 120).write_to(&mut jpeg, ImageFormat::Jpeg)?;
        let png = normalize(&jpeg.into_inner())?;
        let hash = blake3::hash(&png).to_hex().to_string();
        store.put(&hash, &png)?;
        assert_eq!(store.get(&hash)?, png);
        assert!(store.put(&hash, b"invalid").is_err());
        assert!(!store.contains("../icons"));
        assert!(
            store
                .put(&blake3::hash(b"bad png").to_hex(), b"bad png")
                .is_err()
        );
        Ok(())
    }
}
