use serde_json::Value;
fn indexed(key: &str, prefix: &str, count: u8) -> bool {
    key.strip_prefix(prefix)
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| n < count)
}

pub fn inventory_slot(key: &str) -> bool {
    indexed(key, "slot", 9) || indexed(key, "stash", 6)
}

pub fn item_name(value: &Value) -> Option<&str> {
    let name = value.as_str().or_else(|| value["name"].as_str())?;
    let id = name.strip_prefix("item_").unwrap_or(name);
    (id != "empty" && crate::valid_id(id)).then_some(id)
}

pub fn owned_items(raw: &Value) -> impl Iterator<Item = &str> {
    let player = raw.pointer("/player/player_slot").and_then(Value::as_u64);
    let hero = raw["items"]
        .as_object()
        .into_iter()
        .flatten()
        // purchaser is provenance, not possession. A transferred item still
        // occupies the hero's slot (and GSI's index domains can differ).
        .filter(move |(key, _)| inventory_slot(key))
        .filter_map(|(_, item)| item_name(item));
    // Dota's courier item has its own owner field; a courier may carry items
    // purchased by a different player. Missing ownership is insufficient.
    let courier = raw["couriers"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, courier)| courier["items"].as_object().into_iter().flatten())
        .filter(move |(key, item)| {
            indexed(key, "item", 9) && player.is_some() && item["owner"].as_u64() == player
        })
        .filter_map(|(_, item)| item_name(item));
    hero.chain(courier)
}
