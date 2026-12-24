mod structured;
pub use structured::{REQUEST_TIMEOUT, http_client, structured_turn};
pub mod cli;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub claude_path: String,
    pub codex_path: String,
    pub claude_model: String,
    pub codex_model: String,
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub max_tokens: u32,
    pub tools_enabled: bool,
    pub disable_thinking: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::Openai,
            claude_path: "claude".into(),
            codex_path: "codex".into(),
            claude_model: String::new(),
            codex_model: String::new(),
            enabled: false,
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: String::new(),
            api_key: String::new(),
            max_tokens: 8192,
            tools_enabled: true,
            disable_thinking: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    Openai,
    Claude,
    Codex,
}

impl AiConfig {
    pub fn selected_model_label(&self) -> String {
        match self.provider {
            AiProvider::Openai => self.model.clone(),
            AiProvider::Claude => format!(
                "claude:{}",
                if self.claude_model.is_empty() {
                    "default"
                } else {
                    &self.claude_model
                }
            ),
            AiProvider::Codex => format!(
                "codex:{}",
                if self.codex_model.is_empty() {
                    "default"
                } else {
                    &self.codex_model
                }
            ),
        }
    }
}

/// Platform-owned capability for in-process game plugins. A retained clone
/// sees later General settings changes, without exposing API credentials.
#[derive(Clone)]
pub struct AiAccess {
    config: std::sync::Arc<std::sync::RwLock<AiConfig>>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
}
impl Default for AiAccess {
    fn default() -> Self {
        Self {
            config: Default::default(),
            slots: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}
impl AiAccess {
    pub fn update(&self, config: &AiConfig) {
        if let Ok(mut saved) = self.config.write() {
            if *saved != *config {
                *saved = config.clone();
            }
        }
    }
    pub fn enabled(&self) -> bool {
        self.config.read().is_ok_and(|config| config.enabled)
    }
    pub async fn structured_turn(
        &self,
        workspace: &std::path::Path,
        messages: &[serde_json::Value],
        compact: bool,
    ) -> anyhow::Result<serde_json::Value> {
        let _slot = self.slots.acquire().await?;
        // Read after admission; a disabled provider cannot start a queued request.
        let config = self
            .config
            .read()
            .map_err(|_| anyhow::anyhow!("AI settings unavailable"))?
            .clone();
        structured_turn(&config, workspace, messages, compact).await
    }
}
#[cfg(test)]
mod access_tests {
    #[test]
    fn retained_plugin_access_observes_general_changes() {
        let service = super::AiAccess::default();
        let plugin = service.clone();
        assert!(!plugin.enabled());
        service.update(&super::AiConfig {
            enabled: true,
            ..Default::default()
        });
        assert!(plugin.enabled());
        service.update(&super::AiConfig::default());
        assert!(!plugin.enabled());
    }
}
