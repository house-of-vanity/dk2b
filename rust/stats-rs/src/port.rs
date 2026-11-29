//! Isolated port of the existing dashboard's net-worth calculation.
#![forbid(unsafe_code)]
use serde_json::Value;
fn undefined(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|o| o.len() == 1 && o.get("$undefined") == Some(&Value::Bool(true)))
}
fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| match value.get("$num").and_then(Value::as_str) {
            Some("NaN") => Some(f64::NAN),
            Some("Infinity") => Some(f64::INFINITY),
            Some("-Infinity") => Some(f64::NEG_INFINITY),
            Some("-0") => Some(-0.0),
            _ => None,
        })
}
fn truthy(value: &Value) -> bool {
    !undefined(value)
        && match value {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::String(s) => !s.is_empty(),
            Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
            _ => true,
        }
}
pub fn compute_net_worth(raw: Value, item_cost_cache: Value) -> Result<f64, String> {
    if raw.is_null() || undefined(&raw) {
        return Err(
            "TypeError: Cannot read properties of null or undefined (reading 'player')".into(),
        );
    }
    let gold = raw
        .get("player")
        .and_then(|p| p.get("gold"))
        .and_then(number)
        .unwrap_or(0.0);
    let mut total = 0.0;
    let items = raw.get("items").unwrap_or(&Value::Null);
    let mut values: Vec<(&str, &Value)> = match items {
        Value::Object(o) => o.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        Value::Array(a) => a.iter().map(|v| ("", v)).collect(),
        _ => Vec::new(),
    };
    values.sort_by_key(|(k, _)| {
        k.parse::<u32>()
            .ok()
            .filter(|n| *n != u32::MAX && n.to_string() == *k)
            .map_or((1, 0), |n| (0, n))
    });
    for (_, item) in values {
        let Some(name) = item.get("name") else {
            continue;
        };
        if !truthy(name) || name.as_str() == Some("empty") {
            continue;
        }
        let name = name
            .as_str()
            .ok_or_else(|| "TypeError: name.replace is not a function".to_string())?;
        if item_cost_cache.is_null() || undefined(&item_cost_cache) {
            return Err("TypeError: Cannot read properties of null or undefined".into());
        }
        let key = name.strip_prefix("item_").unwrap_or(name);
        if let Some(cost) = item_cost_cache.get(key).and_then(number) {
            total += cost;
        }
    }
    Ok(gold + total)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn counts_every_slot_once_ignores_charges_and_unknown_costs() {
        let raw = json!({"player":{"gold":250},"items":{"slot0":{"name":"item_blink","charges":5},"stash0":{"name":"item_blink"},"neutral0":{"name":"empty"},"slot1":{"name":"unknown"}}});
        assert_eq!(compute_net_worth(raw, json!({"blink":2250})), Ok(4750.0));
    }
    #[test]
    fn empty_inventory_and_malformed_names() {
        assert_eq!(compute_net_worth(json!({}), json!({})), Ok(0.0));
        assert!(compute_net_worth(Value::Null, json!({})).is_err());
        assert!(compute_net_worth(json!({"items":{"slot0":{"name":42}}}), json!({})).is_err());
    }
}
