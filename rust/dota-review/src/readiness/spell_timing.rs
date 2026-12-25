use serde_json::Value;
pub fn visible_ability(ability: &Value) -> bool {
    if [
        "hidden",
        "is_hidden",
        "ability_hidden",
        "talent",
        "is_talent",
    ]
    .iter()
    .any(|flag| ability[*flag] == true)
    {
        return false;
    }
    ability["name"].as_str().is_some_and(|name| {
        let last = name
            .rsplit('_')
            .next()
            .unwrap_or(name)
            .trim_end_matches(|c: char| c.is_ascii_digit());
        crate::valid_id(name)
            && !name.starts_with("special_bonus")
            && !name.starts_with("generic_hidden")
            // Cosmetic/event actions occupy GSI ability slots but are not hero spells.
            && !name.starts_with("seasonal_")
            && !matches!(name, "high_five" | "guild_banner" | "plus_high_five" | "plus_guild_banner")
            && !(super::reference::innate_ui(name) && ability["passive"] != false)
            && !matches!(name, "attribute_bonus" | "generic_attributes")
            && !matches!(last, "empty" | "hidden")
    })
}

pub fn visible_slots(abilities: &Value) -> Vec<(u32, &Value)> {
    let mut slots: Vec<_> = abilities
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, ability)| {
            let suffix = key.strip_prefix("ability")?;
            if !suffix.bytes().all(|c| c.is_ascii_digit()) || !visible_ability(ability) {
                return None;
            }
            Some((suffix.parse::<u32>().ok()?, ability))
        })
        .collect();
    slots.sort_unstable_by_key(|(index, _)| *index);
    slots.truncate(6);
    slots
}
