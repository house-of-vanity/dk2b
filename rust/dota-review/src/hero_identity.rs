use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};
static HEROES: LazyLock<HashMap<&'static str, u16>> = LazyLock::new(|| {
    include_str!("../../app/assets/hero_attack_types.txt")
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((parts.next()?, parts.nth(1)?.parse().ok()?))
        })
        .collect()
});

pub fn hero(name: &str) -> Option<&'static str> {
    HEROES
        .get_key_value(name.strip_prefix("npc_dota_hero_").unwrap_or(name))
        .map(|(key, _)| *key)
}

pub fn hero_by_id(value: &Value) -> Option<&'static str> {
    let id = u16::try_from(value.as_u64()?).ok()?;
    HEROES
        .iter()
        .find_map(|(&name, &number)| (id == number).then_some(name))
}

pub fn player_hero(unit: &Value) -> Option<&'static str> {
    unit["name"]
        .as_str()
        .and_then(hero)
        .or_else(|| hero_by_id(&unit["id"]))
}
