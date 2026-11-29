//! Calculated display fields never replace the original packets stored in SQLite.
use serde_json::{Value, json};

pub fn enrich(mut state: Value, prices: &Value) -> Value {
    let estimate = crate::stats_port::compute_net_worth(state.clone(), prices.clone()).ok();
    let complete = state
        .get("items")
        .and_then(Value::as_object)
        .is_none_or(|items| {
            items.values().all(|item| {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                name.is_empty()
                    || name == "empty"
                    || prices
                        .get(name.strip_prefix("item_").unwrap_or(name))
                        .and_then(Value::as_f64)
                        .is_some()
            })
        });
    if let Some(obj) = state.as_object_mut() {
        obj.insert(
            "_doka".into(),
            json!({"inventory_estimate":estimate,"prices_complete":complete}),
        );
    }
    state
}
