//! Bounded recommendation dialogue. The latest authoritative snapshot is always
//! sent; history contains decisions and compact task summaries, not old catalogs.
use crate::model::AiConfig;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Dialogue {
    identity: Option<(String, AiConfig)>,
    turns: Vec<Value>,
}
impl Dialogue {
    pub(crate) fn compose(
        &mut self,
        key: &str,
        config: &AiConfig,
        current: &[Value],
    ) -> Vec<Value> {
        if self
            .identity
            .as_ref()
            .is_none_or(|(id, previous)| id != key || previous != config)
        {
            self.turns.clear();
            self.identity = Some((key.into(), config.clone()));
        }
        if self.turns.len() >= 8
            || self
                .turns
                .iter()
                .map(|m| m.to_string().len())
                .sum::<usize>()
                > 24_000
        {
            self.turns.clear();
        }
        // Dropping a block also drops its old answer branches from the prompt.
        // Durable per-purpose decisions remain in the coach's current snapshot.
        if let Some(context) = current
            .last()
            .and_then(|m| m["content"].as_str())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
        {
            if let Some(goals) = context["allowed_purposes"].as_array() {
                for message in &mut self.turns {
                    if message["role"] != "assistant" {
                        continue;
                    }
                    if let Some(mut answer) = message["content"]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    {
                        if let Some(intents) = answer["intents"].as_array_mut() {
                            intents.retain(|branch| goals.contains(&branch["purpose"]));
                        }
                        if context["choose_combo"] != true {
                            if let Some(object) = answer.as_object_mut() {
                                object.remove("combo");
                            }
                        }
                        message["content"] = answer.to_string().into();
                    }
                }
            }
        }
        let mut messages = vec![];
        if let Some(system) = current.first() {
            messages.push(system.clone());
        }
        messages.extend(self.turns.iter().cloned());
        messages.extend(current.iter().skip(1).cloned());
        messages
    }
    pub(crate) fn reset(&mut self) {
        self.turns.clear();
    }
    pub(crate) fn commit(&mut self, current: &[Value], answer: &Value) {
        let context = current
            .last()
            .and_then(|m| m["content"].as_str())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_default();
        let summary = json!({"hero":context["hero"],"clock_seconds":context["observed"]["clock_seconds"],"allowed_purposes":context["allowed_purposes"],"choose_combo":context["choose_combo"]});
        self.turns
            .push(json!({"role":"user","content":summary.to_string()}));
        self.turns
            .push(json!({"role":"assistant","content":answer.to_string()}));
    }
}
pub(crate) fn recoverable(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}").to_lowercase();
    [
        "context",
        "token limit",
        "maximum",
        "session",
        "conversation",
        "invalid plan",
        "without a plan",
        "cannot reach",
        "http 5",
        "http 429",
        "timed out",
        "connection",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_is_bounded_shared_and_reset_when_match_or_provider_changes() {
        let mut dialogue = Dialogue::default();
        let config = AiConfig::default();
        let current = vec![
            json!({"role":"system","content":"rules"}),
            json!({"role":"user","content":json!({"hero":"axe","item_reference":"x".repeat(50000),"allowed_purposes":["survive"]}).to_string()}),
        ];
        assert_eq!(dialogue.compose("1:axe", &config, &current).len(), 2);
        dialogue.commit(&current, &json!({"intents":[]}));
        let next = dialogue.compose("1:axe", &config, &current);
        assert_eq!(next.len(), 4);
        assert!(!next[1].to_string().contains("item_reference"));
        assert_eq!(dialogue.compose("2:axe", &config, &current).len(), 2);
        for _ in 0..5 {
            dialogue.commit(&current, &json!({"intents":[]}));
        }
        assert_eq!(dialogue.compose("2:axe", &config, &current).len(), 2);
    }
}
