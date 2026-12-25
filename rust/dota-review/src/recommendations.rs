use serde::{Deserialize, Serialize};
pub mod purpose;
pub use purpose::BuildPurpose;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseOption {
    pub item: String,
    pub reason: String,
    #[serde(default)]
    pub reason_ru: String,
    #[serde(default)]
    pub reasons: std::collections::BTreeMap<String, String>,
    pub cost: u64,
}

impl PurchaseOption {
    pub fn reason_for(&self, language: crate::i18n::Language) -> &str {
        if let Some(text) = self
            .reasons
            .get(language.code())
            .filter(|s| !s.trim().is_empty())
        {
            return text;
        }
        if language == crate::i18n::Language::Russian && !self.reason_ru.trim().is_empty() {
            return &self.reason_ru;
        }
        language.text(&self.reason)
    }
}

/// Actual recorded recommendation revisions, not replay simulations or regenerated advice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecommendationHistory {
    pub entries: Vec<RecommendationRevision>,
    pub omitted: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecommendationRevision {
    pub id: i64,
    pub packet_id: i64,
    pub clock: Option<f64>,
    pub intent: String,
    pub purchases: Vec<PurchaseOption>,
}

/// Same revision semantics as the recorder, for old and new report archives.
pub fn history(plans: &[dk2b_report_types::Plan]) -> RecommendationHistory {
    let mut result = RecommendationHistory::default();
    let mut previous = (String::new(), Vec::<PurchaseOption>::new());
    for (index, p) in plans.iter().enumerate() {
        let next = p
            .plan
            .as_ref()
            .map(|plan| {
                let intent = plan["selected_intent"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let purchases =
                    serde_json::from_value(plan["purchases"].clone()).unwrap_or_default();
                (intent, purchases)
            })
            .unwrap_or_default();
        if next != previous && !(next.1.is_empty() && previous.1.is_empty()) {
            result.entries.push(RecommendationRevision {
                id: index as i64,
                packet_id: p.packet_id,
                clock: p.clock.filter(|t| t.is_finite()),
                intent: next.0.clone(),
                purchases: next.1.clone(),
            });
        }
        previous = next;
    }
    result.omitted = result.entries.len().saturating_sub(512);
    if result.omitted > 0 {
        result.entries.drain(..result.omitted);
    }
    result
}
