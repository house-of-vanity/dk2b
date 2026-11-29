use crate::model::AiConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub port: u16,
    pub token: String,
    pub ai: AiConfig,
    #[serde(default)]
    pub language: crate::i18n::Language,
    #[serde(default)]
    pub report_endpoint: String,
}

pub struct ChatSettings {
    pub provider: AiConfig,
    pub language: crate::i18n::Language,
}

impl Config {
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
