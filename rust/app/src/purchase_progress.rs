//! Shop progress uses the current packet's physical slots and the same local
//! price/recipe catalog as the recommendations. Queued items have no gold value.
use crate::entities::Catalog;
use serde_json::Value;

fn indexed(key: &str, prefix: &str, count: u8) -> bool {
    key.strip_prefix(prefix)
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| n < count)
}

fn inventory_slot(key: &str) -> bool {
    indexed(key, "slot", 9) || indexed(key, "stash", 6)
}

fn item_name(value: &Value) -> Option<&str> {
    let name = value.as_str().or_else(|| value["name"].as_str())?;
    let id = name.strip_prefix("item_").unwrap_or(name);
    (id != "empty" && crate::assets::valid("items", id)).then_some(id)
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

/// Engine variants and completed boot upgrades satisfy the original pick.
pub fn owns_recommendation(raw: &Value, target: &str) -> bool {
    let target = target.trim_start_matches("item_");
    owned_items(raw).any(|id| {
        id == target
            || matches!(
                (target, id),
                (
                    "tranquil_boots",
                    "tranquil_boots2" | "tranquil_boots_2" | "bearing"
                ) | ("arcane_boots", "guardian_greaves")
                    | ("travel_boots", "travel_boots_2")
                    | (
                        "boots",
                        "power_treads"
                            | "phase_boots"
                            | "arcane_boots"
                            | "tranquil_boots"
                            | "tranquil_boots2"
                            | "travel_boots"
                            | "travel_boots_2"
                            | "guardian_greaves"
                            | "bearing"
                    )
            )
    })
}

#[cfg(test)]
mod recommendation_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn completed_and_broken_boots_remove_only_satisfied_picks() {
        for (owned, target) in [
            ("tranquil_boots", "tranquil_boots"),
            ("tranquil_boots2", "tranquil_boots"),
            ("bearing", "tranquil_boots"),
            ("guardian_greaves", "arcane_boots"),
            ("travel_boots_2", "travel_boots"),
        ] {
            let raw = json!({"items":{"slot0":{"name":format!("item_{owned}")}}});
            assert!(
                owns_recommendation(&raw, target),
                "{owned} satisfies {target}"
            );
            assert!(!owns_recommendation(&raw, "blink"));
        }
        let raw = json!({"player":{"player_slot":1},
            "items":{"slot0":{"name":"item_tranquil_boots","purchaser":2}}});
        assert!(owns_recommendation(&raw, "tranquil_boots"));
    }
}

/// Native GSI currently omits quickbuy. Only consume explicit item names from
/// a packet that does provide a queue; a loose component cannot identify a plan.
pub fn quickbuy_items(raw: &Value) -> impl Iterator<Item = &str> {
    let mut entries = Vec::new();
    for path in ["/quickbuy", "/player/quickbuy", "/items/quickbuy"] {
        if let Some(queue) = raw.pointer(path) {
            if let Some(name) = item_name(queue) {
                entries.push(name);
            } else if let Some(list) = queue.as_array() {
                entries.extend(list.iter().filter_map(item_name));
            } else if let Some(slots) = queue.as_object() {
                entries.extend(slots.values().filter_map(item_name));
            }
        }
    }
    entries.into_iter()
}

#[derive(Default)]
pub struct Progress {
    pub queued: bool,
    pub assembly: Option<Assembly>,
}

pub struct Assembly {
    pub owned: u64,
    pub total: u64,
    pub parts: Vec<(String, u64)>,
}

impl Assembly {
    #[cfg(test)]
    pub fn percent(&self) -> u64 {
        ((u128::from(self.owned) * 100 + u128::from(self.total) / 2) / u128::from(self.total))
            as u64
    }
}

pub fn calculate(raw: &Value, target: &str, catalog: &Catalog) -> Progress {
    let queued = quickbuy_items(raw).any(|name| name == target);
    let assembly = assembled(raw, target, queued, |key| catalog.item(key));
    Progress { queued, assembly }
}

fn assembled<'a>(
    raw: &Value,
    target: &str,
    queued: bool,
    lookup: impl Fn(&str) -> Option<&'a Value>,
) -> Option<Assembly> {
    if !raw["items"]
        .as_object()?
        .keys()
        .any(|key| inventory_slot(key))
    {
        return None;
    }
    let def = lookup(target)?;
    let total = def["cost"].as_u64().filter(|c| *c > 0)?;
    let mut available: Vec<_> = owned_items(raw).collect();
    let composite = def["components"].as_array().is_some_and(|c| !c.is_empty());
    if !queued && !composite && !available.contains(&target) {
        return None;
    }
    let mut parts = Vec::new();
    // Prefer a complete subassembly over its ingredients. Each inventory slot
    // can cover exactly one recipe occurrence, even for repeated branches.
    let mut needed = vec![(target.to_owned(), 0_usize)];
    let mut visited = 0;
    while let Some((id, depth)) = needed.pop() {
        visited += 1;
        if depth > 10 || visited > 256 {
            return None;
        }
        let def = lookup(&id)?;
        if let Some(i) = available.iter().position(|name| *name == id) {
            available.swap_remove(i);
            let name = def["dname"].as_str().unwrap_or(&id).to_owned();
            parts.push((name, def["cost"].as_u64()?));
            continue;
        }
        let Some(children) = def["components"].as_array() else {
            // The catalog sometimes has a price for an upgrade without its recipe.
            if def["created"] == true {
                return None;
            }
            continue;
        };
        for child in children {
            let name = child.as_str()?;
            if name.is_empty() {
                continue;
            }
            // OpenDota lists only the Strength path for the stat component.
            let name = if id == "power_treads" && name == "belt_of_strength" {
                ["belt_of_strength", "boots_of_elves", "robe"]
                    .into_iter()
                    .find(|choice| available.contains(choice))
                    .unwrap_or(name)
            } else {
                name
            };
            needed.push((name.to_owned(), depth + 1));
        }
        // OpenDota keeps paid recipe scrolls as separate shop entries. Some
        // imported recipes already include one explicitly.
        let scroll = format!("recipe_{id}");
        if !children.iter().any(|c| c.as_str() == Some(&scroll))
            && lookup(&scroll)
                .and_then(|s| s["cost"].as_u64())
                .is_some_and(|c| c > 0)
        {
            needed.push((scroll, depth + 1));
        }
    }
    let owned = parts
        .iter()
        .try_fold(0_u64, |sum, (_, cost)| sum.checked_add(*cost))?;
    (owned <= total).then_some(Assembly {
        owned,
        total,
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn progress_matches_nested_parts_paid_scrolls_and_repeated_slots_exactly_once() {
        let catalog = json!({
            "pike":{"cost":1000,"components":["lance","staff"]},
            "recipe_pike":{"cost":100}, "lance":{"cost":480,"components":["blade","branch","branch"]},
            "staff":{"cost":420,"components":["stick","branch"]},
            "blade":{"cost":280},"branch":{"cost":100},"stick":{"cost":320}
        });
        let mut raw = json!({"player":{"player_slot":4},
            "items":{"slot6":{"name":"item_lance"},"slot7":{"name":"item_blade"},
                "stash5":{"name":"item_branch","charges":5},"slot8":{"name":"item_branch","purchaser":7},
                "quickbuy":[{"name":"item_stick"}],"neutral0":{"name":"item_pike"}},
            "couriers":{"courier4":{"items":{"item0":{"name":"item_recipe_pike","owner":4},
                "item1":{"name":"item_stick","owner":8},"item2":{"name":"item_stick"}}}}});
        let a = assembled(&raw, "pike", false, |k| catalog.get(k)).unwrap();
        assert_eq!(
            (a.owned, a.total, a.percent(), a.parts.len()),
            (680, 1000, 68, 3)
        );
        raw["items"]["slot6"] = json!({"name":"empty"});
        let a = assembled(&raw, "pike", false, |k| catalog.get(k)).unwrap();
        assert_eq!((a.owned, a.parts.len()), (580, 4));
        assert!(!quickbuy_items(&raw).any(|i| i == "pike"));
        assert!(quickbuy_items(&raw).any(|i| i == "stick"));
        assert!(!owned_items(&raw).any(|i| i == "stick"));
    }

    #[test]
    fn queue_does_not_count_gold_or_amount_saved_and_missing_data_stays_unknown() {
        let catalog = json!({"blink":{"cost":2250,"components":null,"created":false},
            "bad":{"cost":20,"components":["bad"]},"broken":{"cost":70,"components":["gone"]}});
        let raw = json!({"player":{"gold":9000,"quickbuy":["item_blink"]},"items":{"slot0":{"name":"empty"}}});
        assert!(quickbuy_items(&raw).any(|i| i == "blink"));
        assert_eq!(
            assembled(&raw, "blink", true, |k| catalog.get(k))
                .unwrap()
                .percent(),
            0
        );
        assert!(assembled(&raw, "blink", false, |k| catalog.get(k)).is_none());
        assert!(assembled(&raw, "bad", false, |k| catalog.get(k)).is_none());
        assert!(assembled(&raw, "broken", false, |k| catalog.get(k)).is_none());
        assert!(
            assembled(
                &json!({"items":{"quickbuy":["item_blink"]}}),
                "blink",
                true,
                |k| catalog.get(k)
            )
            .is_none()
        );
    }

    #[test]
    fn treads_credits_only_one_of_three_alternative_stat_items() {
        let d = json!({"power_treads":{"cost":1400,"components":["boots","gloves","belt_of_strength"]},
            "boots":{"cost":500},"gloves":{"cost":450},"belt_of_strength":{"cost":450},
            "boots_of_elves":{"cost":450},"robe":{"cost":450}});
        let raw = json!({"items":{"slot0":{"name":"item_boots"},"stash0":{"name":"item_boots_of_elves"},"slot6":{"name":"item_robe"}}});
        assert_eq!(
            assembled(&raw, "power_treads", false, |k| d.get(k))
                .unwrap()
                .percent(),
            68
        );
    }
}
