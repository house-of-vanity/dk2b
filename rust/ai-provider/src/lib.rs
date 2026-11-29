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
