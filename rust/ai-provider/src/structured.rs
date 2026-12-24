//! Game-independent structured model calls. Callers own prompts, schemas,
//! game data, validation and lifecycle. No dependency on a game plugin.
use crate::{AiConfig, AiProvider};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

pub fn http_client(config: &AiConfig) -> Result<(reqwest::Client, reqwest::Url)> {
    let base = config.base_url.trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    };
    let url = reqwest::Url::parse(if config.provider == AiProvider::Openai {
        &endpoint
    } else {
        "http://localhost/"
    })
    .context("Invalid AI server URL")?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https"),
        "URL must use HTTP or HTTPS"
    );
    let mut client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(REQUEST_TIMEOUT)
        .http1_only()
        .pool_max_idle_per_host(0);
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    ) {
        client = client.no_proxy();
    }
    Ok((client.build()?, url))
}

/// Request a structured JSON answer using platform AI preferences.
/// The CLI workspace must be an isolated directory managed by the caller.
/// No game tools are granted for automated suggestions.
pub async fn structured_turn(
    config: &AiConfig,
    workspace: &Path,
    messages: &[Value],
    compact: bool,
) -> Result<Value> {
    tokio::time::timeout(
        REQUEST_TIMEOUT,
        structured_turn_inner(config, workspace, messages, compact),
    )
    .await
    .context("AI request timed out")?
}

async fn structured_turn_inner(
    config: &AiConfig,
    workspace: &Path,
    messages: &[Value],
    compact: bool,
) -> Result<Value> {
    anyhow::ensure!(config.enabled, "AI is disabled");
    let reply = if config.provider == AiProvider::Openai {
        anyhow::ensure!(!config.model.trim().is_empty(), "No model configured");
        let (client, url) = http_client(config)?;
        let started = std::time::Instant::now();
        let max_tokens = if compact && config.disable_thinking {
            config.max_tokens.clamp(1024, 4096)
        } else {
            config.max_tokens.clamp(8192, 16384)
        };
        let mut body = json!({"model": config.model, "messages": messages, "stream":false,
                "max_tokens": max_tokens});
        if config.disable_thinking && config.model.to_lowercase().contains("qwen") {
            body["chat_template_kwargs"] = json!({"enable_thinking":false});
        }
        let mut call = client.post(url).json(&body);
        if !config.api_key.is_empty() {
            call = call.bearer_auth(&config.api_key);
        }
        let mut response = call.send().await.context("Cannot reach AI provider")?;
        let status = response.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(
                bytes.len() + chunk.len() < 1024 * 1024,
                "Plan response is too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        anyhow::ensure!(
            status.is_success(),
            "AI server returned HTTP {status}: {}",
            String::from_utf8_lossy(&bytes)
                .chars()
                .take(250)
                .collect::<String>()
        );
        let reply: Value = serde_json::from_slice(&bytes).context("Invalid AI server response")?;
        if compact {
            // Only numeric telemetry, never prompts or API credentials. Standard
            // servers expose usage; llama.cpp also exposes cache/prefill timings.
            let metric = |path: &str| reply.pointer(path).and_then(Value::as_u64);
            eprintln!(
                "Overlay AI auto: elapsed_ms={} prompt_tokens={:?} prefill_tokens={:?} cached_tokens={:?} generated_tokens={:?}",
                started.elapsed().as_millis(),
                metric("/usage/prompt_tokens").or_else(
                    || metric("/timings/prompt_n")?.checked_add(metric("/timings/cache_n")?)
                ),
                metric("/timings/prompt_n"),
                metric("/usage/prompt_tokens_details/cached_tokens")
                    .or_else(|| metric("/timings/cache_n")),
                metric("/usage/completion_tokens").or_else(|| metric("/timings/predicted_n"))
            );
        }
        reply
    } else {
        let mut config = config.clone();
        config.tools_enabled = false;
        let mut session = crate::cli::start(&config, workspace, messages, &json!([])).await?;
        loop {
            let event = session
                .events
                .recv()
                .await
                .context("CLI ended without a plan")??;
            if let crate::cli::Event::Finished(reply) = event {
                session.finish().await?;
                break reply;
            }
        }
    };
    let text = reply
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .context("No plan in provider response")?
        .trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .unwrap_or(text)
        .trim_end_matches("```")
        .trim();
    serde_json::from_str(text).context("AI returned an invalid plan. Try again.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_ai_does_not_contact_provider() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = runtime
            .block_on(structured_turn(
                &AiConfig::default(),
                Path::new("unused"),
                &[],
                false,
            ))
            .unwrap_err();
        assert!(err.to_string().contains("AI is disabled"));
    }
}
