use crate::model::AiConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub dev_mode: bool,
    #[serde(default = "default_history_mb")]
    pub history_limit_mb: u32,
    #[serde(default = "default_record_matches")]
    pub record_matches: bool,
    pub port: u16,
    pub token: String,
    pub ai: AiConfig,
    #[serde(default)]
    pub language: crate::i18n::Language,
    #[serde(default)]
    pub report_endpoint: String,
}

pub const MAX_HISTORY_MB: u32 = 128_000;
fn default_record_matches() -> bool {
    true
}
pub const fn default_history_mb() -> u32 {
    1_000
}

pub struct ChatSettings {
    pub provider: AiConfig,
    pub language: crate::i18n::Language,
}

impl Config {
    pub fn history_mb(&self) -> u32 {
        self.history_limit_mb
            .clamp(default_history_mb(), MAX_HISTORY_MB)
    }
    pub fn chat_settings(&self) -> ChatSettings {
        ChatSettings {
            provider: self.ai.clone(),
            language: self.language,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            dev_mode: false,
            history_limit_mb: default_history_mb(),
            record_matches: true,
            port: 3001,
            token: uuid::Uuid::new_v4().to_string(),
            ai: AiConfig::default(),
            language: Default::default(),
            report_endpoint: String::new(),
        }
    }
}

pub fn load(dir: &Path) -> Result<Config> {
    fs::create_dir_all(dir)?;
    let path = dir.join("config.json");
    if path.exists() {
        let config: Config = serde_json::from_slice(&fs::read(&path)?)
            .context("Invalid config.json; file was preserved")?;
        anyhow::ensure!(
            config.port != 0 && !config.token.is_empty(),
            "Invalid port or empty token in config.json"
        );
        Ok(config)
    } else {
        let config = Config::default();
        save(dir, &config)?;
        Ok(config)
    }
}

pub fn save(dir: &Path, config: &Config) -> Result<()> {
    let path = dir.join("config.json");
    // A single daemon owns config writes; readers never observe a partial JSON file.
    let tmp: PathBuf = dir.join("config.json.tmp");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)?;
    use std::io::Write;
    file.write_all(&serde_json::to_vec_pretty(config)?)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn developer_mode_does_not_change_storage_or_recording_preference() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config {
            history_limit_mb: 12_500,
            record_matches: false,
            dev_mode: true,
            ..Default::default()
        };
        cfg.dev_mode = false;
        assert_eq!(cfg.history_mb(), 12_500);
        save(dir.path(), &cfg).unwrap();
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.history_mb(), 12_500);
        assert!(!loaded.record_matches);
        let mut old = serde_json::to_value(&loaded).unwrap();
        old.as_object_mut().unwrap().remove("record_matches");
        assert!(
            serde_json::from_value::<Config>(old)
                .unwrap()
                .record_matches
        );
    }
}
