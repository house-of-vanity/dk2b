use crate::model::AiConfig;
pub use dk2b_ai_provider::cli::{Event, Session};
use serde_json::Value;

pub async fn start(
    config: &AiConfig,
    directory: &std::path::Path,
    messages: &[Value],
) -> anyhow::Result<Session> {
    let tools = if config.tools_enabled {
        crate::ai_tools::definitions()
    } else {
        serde_json::json!([])
    };
    dk2b_ai_provider::cli::start(config, directory, messages, &tools).await
}
