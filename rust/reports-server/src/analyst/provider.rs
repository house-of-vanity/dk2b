use super::Job;
use anyhow::{Context, Result, ensure};
use dk2b_ai_provider::{AiConfig, AiProvider, cli};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const MAX_REPLY: usize = 256_000;
const MAX_FRAGMENT: usize = 2 * 1024 * 1024;

fn completions_url(base: &str) -> Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(base.trim()).context("Invalid AI server URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "AI server URL must use HTTP or HTTPS"
    );
    let path = url.path().trim_end_matches('/');
    if !path.ends_with("/chat/completions") {
        url.set_path(&format!("{path}/chat/completions"));
    } else if path.len() != url.path().len() {
        let path = path.to_owned();
        url.set_path(&path);
    }
    Ok(url)
}

pub(super) async fn turn(
    job: &Job,
    client: &reqwest::Client,
    config: &AiConfig,
    messages: &[Value],
    tools: &Value,
) -> Result<Value> {
    if config.provider != AiProvider::Openai {
        return cli_turn(job, config, messages, tools).await;
    }
    let url = completions_url(&config.base_url)?;
    let mut body =
        json!({"model":config.model,"messages":messages,"stream":true,"max_tokens":4096});
    let any_tools = tools.as_array().is_some_and(|v| !v.is_empty());
    if any_tools {
        body["tools"] = tools.clone();
        body["tool_choice"] = json!("auto");
    }
    let post = |body: &Value| {
        let mut request = client.post(url.clone()).json(body);
        if !config.api_key.is_empty() {
            request = request.bearer_auth(&config.api_key);
        }
        request.send()
    };
    let mut response = post(&body).await.context("Connecting to AI provider")?;
    if any_tools && matches!(response.status().as_u16(), 400 | 422) {
        let status = response.status();
        let detail = error_message(response, &config.api_key).await;
        let lower = detail.to_ascii_lowercase();
        if lower.contains("tool")
            && ["support", "allow", "enable", "template", "unknown"]
                .iter()
                .any(|word| lower.contains(word))
        {
            // The selected snapshot, peer data and recorded purchases are already
            // in the prompt, so a local model without tool calling can still answer.
            body.as_object_mut().unwrap().remove("tools");
            body.as_object_mut().unwrap().remove("tool_choice");
            response = post(&body)
                .await
                .context("Connecting to AI provider without tools")?;
        } else {
            anyhow::bail!("AI provider returned HTTP {status}: {detail}");
        }
    }
    if !response.status().is_success() {
        let status = response.status();
        anyhow::bail!(
            "AI provider returned HTTP {status}: {}",
            error_message(response, &config.api_key).await
        );
    }
    let sse = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));
    let mut result = Turn::default();
    if sse {
        let mut pending = Vec::new();
        let mut last_write = Instant::now();
        let mut persisted = 0;
        let mut done = false;
        while !done {
            let Some(chunk) = response
                .chunk()
                .await
                .context("AI response stream disconnected")?
            else {
                break;
            };
            pending.extend_from_slice(&chunk);
            let mut start = 0;
            while let Some(end) = pending[start..].iter().position(|b| *b == b'\n') {
                let line = &pending[start..start + end];
                start += end + 1;
                ensure!(line.len() <= MAX_FRAGMENT, "AI stream event too large");
                if result.line(line)? {
                    done = true;
                    break;
                }
            }
            pending.drain(..start);
            ensure!(pending.len() <= MAX_FRAGMENT, "AI stream event too large");
            if result.text.len() != persisted
                && (persisted == 0 || last_write.elapsed() >= Duration::from_millis(250))
            {
                job.partial(&result.text).await?;
                persisted = result.text.len();
                last_write = Instant::now();
            }
        }
        if !done && !pending.is_empty() {
            done = result.line(&pending)?;
        }
        ensure!(
            done || result.finished,
            "AI response stream ended before completion"
        );
    } else {
        let mut raw = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                raw.len() + chunk.len() <= MAX_FRAGMENT,
                "AI response too large"
            );
            raw.extend_from_slice(&chunk);
        }
        result.accept(&serde_json::from_slice(&raw).context("Invalid JSON from AI provider")?)?;
    }
    result.message()
}

async fn error_message(mut response: reqwest::Response, key: &str) -> String {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let keep = (4096 - bytes.len()).min(chunk.len());
        bytes.extend_from_slice(&chunk[..keep]);
        if bytes.len() >= 4096 {
            break;
        }
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if !key.is_empty() {
        text = text.replace(key, "[redacted]");
    }
    super::facts::short(&text, 1200)
}

async fn cli_turn(
    job: &Job,
    config: &AiConfig,
    messages: &[Value],
    tools: &Value,
) -> Result<Value> {
    tokio::fs::create_dir_all(&job.workdir).await?;
    let temp = tempfile::Builder::new()
        .prefix("analyst-")
        .tempdir_in(&job.workdir)?;
    let mut session = cli::start(config, temp.path(), messages, tools).await?;
    let mut last_write = None;
    let mut result = Turn::default();
    while let Some(event) = session.events.recv().await {
        match event? {
            cli::Event::Partial(text) => {
                ensure!(text.len() <= MAX_REPLY, "AI answer exceeds 256 KB");
                if last_write
                    .is_none_or(|last: Instant| last.elapsed() >= Duration::from_millis(250))
                {
                    job.partial(&text).await?;
                    last_write = Some(Instant::now());
                }
            }
            cli::Event::Finished(response) => {
                result.accept(&response)?;
                break;
            }
        }
    }
    session.finish().await?;
    result.message()
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}
#[derive(Default)]
struct Turn {
    text: String,
    calls: BTreeMap<usize, Call>,
    finished: bool,
}
impl Turn {
    fn line(&mut self, bytes: &[u8]) -> Result<bool> {
        let line = std::str::from_utf8(bytes)?.trim();
        if let Some(data) = line.strip_prefix("data:") {
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(true);
            }
            if !data.is_empty() {
                self.accept(&serde_json::from_str(data).context("Invalid AI stream event")?)?;
            }
        }
        Ok(false)
    }
    fn accept(&mut self, packet: &Value) -> Result<()> {
        if let Some(err) = packet.get("error").filter(|e| !e.is_null()) {
            anyhow::bail!(
                "AI provider error: {}",
                super::facts::short(&err.to_string(), 1024)
            );
        }
        let Some(choice) = packet["choices"].get(0) else {
            return Ok(());
        };
        if let Some(reason) = choice["finish_reason"].as_str() {
            ensure!(
                !matches!(reason, "length" | "content_filter"),
                "AI provider could not finish the answer ({reason})"
            );
            self.finished = true;
        }
        let message = choice
            .get("delta")
            .or_else(|| choice.get("message"))
            .context("Missing AI message")?;
        if let Some(content) = message["content"].as_str() {
            ensure!(
                self.text.len() + content.len() <= MAX_REPLY,
                "AI answer exceeds 256 KB"
            );
            self.text.push_str(content);
        }
        for (n, call) in message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let index = call["index"].as_u64().map_or(n, |i| i as usize);
            ensure!(index < 4, "Too many AI tool calls");
            let c = self.calls.entry(index).or_default();
            c.id.push_str(call["id"].as_str().unwrap_or(""));
            c.name
                .push_str(call["function"]["name"].as_str().unwrap_or(""));
            c.args
                .push_str(call["function"]["arguments"].as_str().unwrap_or(""));
            ensure!(
                c.args.len() <= 16_000 && c.id.len() <= 160 && c.name.len() <= 120,
                "AI tool arguments too large"
            );
        }
        Ok(())
    }
    fn message(self) -> Result<Value> {
        ensure!(
            !self.text.trim().is_empty() || !self.calls.is_empty(),
            "AI provider finished without an answer"
        );
        let mut msg = json!({"role":"assistant","content":self.text});
        if !self.calls.is_empty() {
            msg["tool_calls"]=Value::Array(self.calls.into_values().map(|c|json!({"type":"function",
                "id":if c.id.is_empty(){uuid::Uuid::new_v4().to_string()}else{c.id},"function":{"name":c.name,"arguments":c.args}})).collect());
        }
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_base_or_complete_chat_url() -> Result<()> {
        for base in [
            "http://127.0.0.1/v1",
            "http://127.0.0.1/v1/",
            "http://127.0.0.1/v1/chat/completions",
            "http://127.0.0.1/v1/chat/completions/",
        ] {
            assert_eq!(completions_url(base)?.path(), "/v1/chat/completions");
        }
        Ok(())
    }
    #[test]
    fn stream_keeps_tool_fragments_and_hides_reasoning() -> Result<()> {
        let mut turn = Turn::default();
        turn.accept(
            &json!({"choices":[{"delta":{"reasoning_content":"secret thoughts","tool_calls":[
            {"index":0,"id":"call1","function":{"name":"state_at","arguments":"{\"clock_"}}]}}]}),
        )?;
        turn.accept(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"seconds\":90}"}}]},
            "finish_reason":"tool_calls"}]}))?;
        let msg = turn.message()?;
        assert_eq!(msg["content"], "");
        assert_eq!(
            msg["tool_calls"][0]["function"]["arguments"],
            "{\"clock_seconds\":90}"
        );
        let mut turn = Turn::default();
        assert!(!turn.line(br#"data: {"choices":[{"delta":{"content":"Blink"}}]}"#)?);
        assert!(turn.line(b"data: [DONE]")?);
        assert_eq!(turn.message()?["content"], "Blink");
        assert!(Turn::default().message().is_err());
        Ok(())
    }
}
