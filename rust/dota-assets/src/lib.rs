//! Public Valve images, independently cached; never shares the recorder auth token upstream.
pub mod knowledge;
pub mod reference;
use anyhow::{Context, Result};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

pub struct Assets {
    directory: PathBuf,
    client: reqwest::Client,
    permits: Arc<Semaphore>,
}

pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn valid(kind: &str, name: &str) -> bool {
    if kind == "avatars" {
        return valid_hash(name);
    }
    matches!(kind, "heroes" | "items" | "abilities")
        && !name.is_empty()
        && name.len() <= 120
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Assets {
    pub fn new(directory: PathBuf) -> Result<Self> {
        Ok(Self {
            directory,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            permits: Arc::new(Semaphore::new(4)),
        })
    }
    pub async fn get(&self, kind: &str, name: &str) -> Result<Vec<u8>> {
        anyhow::ensure!(valid(kind, name), "Invalid asset name");
        let path = self.directory.join(kind).join(format!("{name}.png"));
        if let Ok(bytes) = tokio::fs::read(&path).await {
            return Ok(bytes);
        }
        if kind == "avatars" {
            anyhow::bail!("Party avatar is unavailable");
        }
        let _permit = self.permits.acquire().await?;
        if let Ok(bytes) = tokio::fs::read(&path).await {
            return Ok(bytes);
        }
        let mut response=self.client.get(format!("https://cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react/{kind}/{name}.png"))
            .send().await.context("Valve CDN unavailable")?.error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= 2 * 1024 * 1024,
                "Icon too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        // Check actual image dimensions before persisting untrusted network bytes.
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()?
            .into_dimensions()
            .context("Invalid icon image")?;
        anyhow::ensure!(width <= 2048 && height <= 2048, "Icon dimensions too large");
        image::load_from_memory(&bytes).context("Invalid icon image")?;
        let parent = path.parent().context("Icon cache directory")?;
        tokio::fs::create_dir_all(parent).await?;
        let temporary = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
        // A cache write failure must not prevent displaying a successfully fetched image.
        if tokio::fs::write(&temporary, &bytes).await.is_ok() {
            let _ = tokio::fs::rename(&temporary, &path).await;
            let _ = tokio::fs::remove_file(&temporary).await;
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asset_paths_cannot_escape_cache_or_change_cdn_host() {
        assert!(valid("abilities", "axe_berserkers_call"));
        assert!(valid("items", "blink"));
        for (kind, name) in [
            ("../heroes", "axe"),
            ("heroes", "../axe"),
            ("heroes", "x?token=secret"),
            ("items", ""),
            ("heroes", "http://elsewhere"),
        ] {
            assert!(!valid(kind, name));
        }
    }
}
