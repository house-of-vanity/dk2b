use crate::entities::{Catalog, Entity};
use serde_json::Value;

/// Recorded values take precedence. Ranges express an unresolved selectable
/// attribute or item tier, not a made-up exact number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Span {
    lo: f64,
    hi: f64,
    observed: bool,
}
impl Span {
    fn estimated(v: f64) -> Self {
        Self {
            lo: v,
            hi: v,
            observed: false,
        }
    }
    fn observed(v: f64) -> Self {
        Self {
            lo: v,
            hi: v,
            observed: true,
        }
    }
    fn add(&mut self, other: Self) {
        self.lo += other.lo;
        self.hi += other.hi;
    }
    fn map(self, f: impl Fn(f64) -> f64) -> Self {
        let a = f(self.lo);
        let b = f(self.hi);
        Self {
            lo: a.min(b),
            hi: a.max(b),
            observed: false,
        }
    }
    fn max(self, other: Self) -> Self {
        Self {
            lo: self.lo.max(other.lo),
            hi: self.hi.max(other.hi),
            observed: false,
        }
    }
    pub(super) fn label(self, precision: usize) -> String {
        let fmt = |v| format!("{v:.precision$}");
        let a = fmt(self.lo);
        let b = fmt(self.hi);
        let text = if a == b { a } else { format!("{a}–{b}") };
        if self.observed {
            text
        } else {
            format!("≈{text}")
        }
    }
}
#[derive(Clone, Debug, Default)]
pub(crate) struct HeroStats {
    pub(super) clock: Option<f64>,
    pub(super) level: Option<u64>,
    pub(super) attrs: [Option<Span>; 3],
    pub(super) health: String,
    pub(super) mana: String,
    pub(super) armor: Option<Span>,
    pub(super) range: Option<Span>,
    pub(super) bat: Option<Span>,
    pub(super) interval: Option<Span>,
    pub(super) move_speed: Option<Span>,
}

fn finite(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}
fn read(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| finite(&v[*k]))
}
fn observed(v: &Value, keys: &[&str]) -> Option<Span> {
    read(v, keys).map(Span::observed)
}
fn definition<'a>(catalog: &'a Catalog, kind: &str, name: &str) -> Option<&'a Value> {
    catalog.definition(&Entity {
        kind: kind.into(),
        name: name.into(),
    })
}
/// Accept Valve's space-separated values and the UI catalog's slash-separated
/// or array values. If a level is not known, retain the possible interval.
fn stat_value(v: &Value, level: Option<u64>) -> Option<Span> {
    if let Some(n) = finite(v) {
        return Some(Span::estimated(n));
    }
    let numbers: Vec<f64> = if let Some(a) = v.as_array() {
        a.iter().map(finite).collect::<Option<_>>()?
    } else {
        v.as_str()?
            .split(|c: char| c == '/' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().ok())
            .collect::<Option<_>>()?
    };
    if numbers.is_empty() || numbers.iter().any(|n| !n.is_finite()) {
        return None;
    }
    if let Some(level) = level.filter(|l| *l > 0) {
        return numbers
            .get(level as usize - 1)
            .copied()
            .map(Span::estimated);
    }
    Some(Span {
        lo: numbers.iter().copied().fold(f64::INFINITY, f64::min),
        hi: numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        observed: false,
    })
}
fn bonus(
    current: Option<&Value>,
    pinned: Option<&Value>,
    key: &str,
    level: Option<u64>,
) -> Option<Span> {
    // When the recorded build has this value, use it ahead of the latest catalog.
    if let Some(v) = pinned.and_then(|d| d["values"].get(key))
        && let Some(n) = stat_value(v, level)
    {
        return Some(n);
    }
    current?
        .get("attrib")?
        .as_array()?
        .iter()
        .find(|a| a["key"].as_str() == Some(key))
        .and_then(|a| stat_value(&a["value"], level))
}
fn vital(hero: &Value, current: &str, maximum: &str) -> String {
    let v = |key| {
        finite(&hero[key])
            .map(|n| format!("{n:.0}"))
            .unwrap_or_else(|| "—".into())
    };
    format!("{} / {}", v(current), v(maximum))
}
fn add_optional(total: &mut Option<Span>, addition: Span) {
    if let Some(v) = total {
        v.add(addition);
    }
}
// Only additive, permanent item attributes. Avoid ability castrange, active
// attack-speed effects, backpack/stash items, unknown buffs and item charges.
const ATTR_KEYS: [&[&str]; 3] = [
    &["bonus_strength"],
    &["bonus_agility"],
    &["bonus_intellect", "bonus_intelligence"],
];

impl HeroStats {
    pub(crate) fn from_snapshot(
        raw: &Value,
        catalog: &Catalog,
        pinned: Option<(&Value, &Value)>,
    ) -> Self {
        let hero = &raw["hero"];
        let name = hero["name"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("npc_dota_hero_");
        let base = definition(catalog, "heroes", name);
        let level = hero["level"].as_u64().filter(|l| *l > 0);
        let attribute_points = hero["attributes_level"].as_u64().unwrap_or(0) as f64 * 2.;
        let mut attrs = [
            ("base_str", "str_gain"),
            ("base_agi", "agi_gain"),
            ("base_int", "int_gain"),
        ]
        .map(|(start, gain)| {
            Some(Span::estimated(
                (finite(&base?[start])? + finite(&base?[gain])? * (level? - 1) as f64).floor()
                    + attribute_points,
            ))
        });
        let mut range = base
            .and_then(|b| finite(&b["attack_range"]))
            .map(Span::estimated);
        let ranged = base
            .and_then(|b| b["attack_type"].as_str())
            .map(|s| s.eq_ignore_ascii_case("ranged"));
        let mut armor_bonus = Span::default();
        let mut speed_bonus = Span::default();
        let mut range_family = Span::default();
        // Non-stacking range modifiers from the Dragon Lance / Pike family.
        for (slot, item) in raw["items"].as_object().into_iter().flatten() {
            if !matches!(
                slot.as_str(),
                "slot0" | "slot1" | "slot2" | "slot3" | "slot4" | "slot5" | "neutral0" | "neutral1"
            ) {
                continue;
            }
            let id = item["name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches("item_");
            if id.is_empty() || id == "empty" {
                continue;
            }
            let treads = id.starts_with("power_treads");
            let lookup = if treads { "power_treads" } else { id };
            let current = catalog.item(lookup);
            let pinned_item = pinned.and_then(|b| b.0.get(lookup));
            // Neutral enhancements have tier-specific values. GSI item_level
            // is not the neutral tier; take the range unless tier is explicit.
            let tier = if slot.starts_with("neutral") {
                item["tier"]
                    .as_u64()
                    .or_else(|| item["neutral_tier"].as_u64())
            } else {
                item["item_level"].as_u64().filter(|l| *l > 0)
            };
            let get = |key| bonus(current, pinned_item, key, tier);
            for (i, keys) in ATTR_KEYS.iter().enumerate() {
                if let Some(v) = keys.iter().find_map(|key| get(key)) {
                    add_optional(&mut attrs[i], v);
                }
            }
            if let Some(v) = get("bonus_all_stats").or_else(|| get("bonus_stats")) {
                for a in &mut attrs {
                    add_optional(a, v);
                }
            }
            if treads && let Some(v) = get("bonus_stat") {
                let selected = item["attribute"]
                    .as_str()
                    .or_else(|| item["selected_attribute"].as_str())
                    .or_else(|| id.strip_prefix("power_treads_"));
                let selected = match selected {
                    Some("strength" | "str") => Some(0),
                    Some("agility" | "agi") => Some(1),
                    Some("intelligence" | "int" | "intellect") => Some(2),
                    _ => None,
                };
                for (i, a) in attrs.iter_mut().enumerate() {
                    if selected == Some(i) {
                        add_optional(a, v);
                    } else if selected.is_none() {
                        add_optional(
                            a,
                            Span {
                                lo: 0.,
                                hi: v.hi,
                                observed: false,
                            },
                        );
                    }
                }
            }
            if let Some(v) = get("bonus_armor") {
                armor_bonus.add(v);
            }
            // Only use the catalog's explicit passive-stat row, or known
            // equipment like Power Treads. Pike's active effect is not passive.
            if current
                .and_then(|d| d["attrib"].as_array())
                .is_some_and(|a| {
                    a.iter().any(|v| {
                        v["key"] == "bonus_attack_speed" && v["display"].as_str().is_some()
                    })
                })
                && let Some(v) = get("bonus_attack_speed")
            {
                speed_bonus.add(v);
            }
            if let Some(ranged) = ranged {
                let key = if ranged {
                    "base_attack_range"
                } else {
                    "base_attack_range_melee"
                };
                if let Some(v) = get(key) {
                    if matches!(id, "dragon_lance" | "hurricane_pike") {
                        range_family = range_family.max(v);
                    } else {
                        add_optional(&mut range, v);
                    }
                }
                let key = if !ranged && get("bonus_attack_range_melee").is_some() {
                    "bonus_attack_range_melee"
                } else {
                    "bonus_attack_range"
                };
                let ranged_only = current
                    .and_then(|d| d["attrib"].as_array())
                    .is_some_and(|a| {
                        a.iter().any(|v| {
                            v["key"] == key
                                && v["display"]
                                    .as_str()
                                    .is_some_and(|s| s.contains("Ranged Only"))
                        })
                    });
                if (ranged || !ranged_only)
                    && let Some(v) = get(key)
                {
                    add_optional(&mut range, v);
                }
            }
        }
        add_optional(&mut range, range_family);

        // GSI records the level of learned abilities. Include a verified
        // explicitly passive attack-range bonus (not the temporary active).
        let mut talents = Vec::new();
        for ability in raw["abilities"]
            .as_object()
            .into_iter()
            .flat_map(|a| a.values())
        {
            let Some(id) = ability["name"].as_str() else {
                continue;
            };
            let Some(lvl) = ability["level"].as_u64().filter(|l| *l > 0) else {
                continue;
            };
            if id.starts_with("special_bonus_") {
                talents.push(id.to_owned());
            }
            if id == "sniper_take_aim" && name == "sniper" {
                let d = definition(catalog, "abilities", id);
                if let Some(v) = bonus(
                    d,
                    pinned.and_then(|b| b.1.get(id)),
                    "passive_attack_range_bonus",
                    Some(lvl),
                ) {
                    add_optional(&mut range, v);
                }
            }
        }
        if let Some(t) =
            definition(catalog, "hero_abilities", name).and_then(|d| d["talents"].as_array())
        {
            for (i, talent) in t.iter().take(8).enumerate() {
                if hero[format!("talent_{}", i + 1)].as_bool() == Some(true)
                    && let Some(id) = talent["name"].as_str()
                    && !talents.iter().any(|t| t == id)
                {
                    talents.push(id.into());
                }
            }
        }
        for id in talents {
            let Some(label) =
                definition(catalog, "abilities", &id).and_then(|d| d["dname"].as_str())
            else {
                continue;
            };
            let Some((number, stat)) = label
                .trim()
                .strip_prefix('+')
                .and_then(|s| s.split_once(' '))
            else {
                continue;
            };
            let Ok(n) = number.parse::<f64>() else {
                continue;
            };
            if !n.is_finite() {
                continue;
            }
            let v = Span::estimated(n);
            match stat {
                "Strength" => add_optional(&mut attrs[0], v),
                "Agility" => add_optional(&mut attrs[1], v),
                "Intelligence" => add_optional(&mut attrs[2], v),
                "All Attributes" => {
                    for a in &mut attrs {
                        add_optional(a, v);
                    }
                }
                "Attack Range" | "Take Aim Passive Attack Range" => add_optional(&mut range, v),
                "Attack Speed" => speed_bonus.add(v),
                "Armor" => armor_bonus.add(v),
                _ => {}
            }
        }

        // If a future GSI feed exposes direct totals, those always win.
        for (i, keys) in [
            &["strength", "str"][..],
            &["agility", "agi"][..],
            &["intelligence", "intellect", "int"][..],
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(v) = observed(hero, keys) {
                attrs[i] = Some(v);
            }
        }
        let armor = observed(hero, &["armor"]).or_else(|| {
            let mut s = Span::estimated(finite(&base?["base_armor"])?);
            s.add(attrs[1]?.map(|a| a / 6.));
            s.add(armor_bonus);
            Some(s)
        });
        let bat = observed(hero, &["base_attack_time"])
            .filter(|s| s.lo > 0. && s.lo < 10.)
            .or_else(|| {
                base.and_then(|b| finite(&b["attack_rate"]))
                    .filter(|n| *n > 0. && *n < 10.)
                    .map(Span::estimated)
            });
        let interval = observed(hero, &["attack_interval", "seconds_per_attack"]).or_else(|| {
            let bat = bat?;
            let mut speed = Span::estimated(
                base.and_then(|b| finite(&b["base_attack_time"]))
                    .filter(|v| *v >= 20.)
                    .unwrap_or(100.),
            );
            speed.add(attrs[1]?);
            speed.add(speed_bonus);
            if let Some(s) = observed(hero, &["attack_speed"]) {
                speed = s;
            }
            Some(Span {
                lo: bat.lo * 100. / speed.hi.clamp(20., 700.),
                hi: bat.hi * 100. / speed.lo.clamp(20., 700.),
                observed: false,
            })
        });
        Self {
            clock: finite(&raw["map"]["clock_time"]),
            level,
            attrs,
            health: vital(hero, "health", "max_health"),
            mana: vital(hero, "mana", "max_mana"),
            armor,
            range: observed(hero, &["attack_range"]).or(range),
            bat,
            interval,
            move_speed: observed(hero, &["move_speed", "movement_speed"]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    fn catalog() -> Catalog {
        Catalog::from_datasets(HashMap::from([
            (
                "heroes".into(),
                json!({"35":{"name":"npc_dota_hero_sniper","base_str":19,"base_agi":27,"base_int":15,"str_gain":2,"agi_gain":3.2,"int_gain":2.6,"attack_type":"Ranged","attack_range":550,"attack_rate":1.7,"base_attack_time":100,"base_armor":0}}),
            ),
            (
                "items".into(),
                json!({
                    "wraith_band":{"attrib":[{"key":"bonus_strength","value":"2"},{"key":"bonus_agility","value":"5"},{"key":"bonus_intellect","value":"2"},{"key":"bonus_attack_speed","value":"10","display":"+ {value} Attack Speed"},{"key":"bonus_armor","value":"1.75"}]},
                    "dragon_lance":{"attrib":[{"key":"base_attack_range","value":"130"},{"key":"bonus_strength","value":"10"},{"key":"bonus_agility","value":"15"}]},
                    "hurricane_pike":{"attrib":[{"key":"base_attack_range","value":"130"},{"key":"bonus_attack_speed","value":"100"}]},
                    "power_treads":{"attrib":[{"key":"bonus_stat","value":"10"},{"key":"bonus_attack_speed","value":"25","display":"+ {value} Attack Speed"}]},
                    "enhancement_alert":{"attrib":[{"key":"bonus_attack_range","value":"0 / 0 / 80","display":"+ {value} Attack Range (Ranged Only)"}]}
                }),
            ),
            (
                "abilities".into(),
                json!({
                    "sniper_take_aim":{"attrib":[{"key":"passive_attack_range_bonus","value":["160","240","320","400"]},{"key":"active_attack_range_bonus","value":["75","150","225","300"]}]},
                    "special_bonus_unique_sniper_5":{"dname":"+50 Take Aim Passive Attack Range"},
                    "special_bonus_unique_sniper_headshot_damage":{"dname":"+30 Headshot Damage"}
                }),
            ),
            (
                "hero_abilities".into(),
                json!({"npc_dota_hero_sniper":{"talents":[{"name":"special_bonus_unique_sniper_5"},{"name":"special_bonus_unique_sniper_headshot_damage"}]}}),
            ),
        ]))
    }
    fn snapshot() -> Value {
        json!({"map":{"clock_time":1345},"hero":{"name":"npc_dota_hero_sniper","level":13,
               "attributes_level":0,"talent_2":true,"health":1100,"max_health":1100,"mana":170,"max_mana":651},
               "items":{"slot1":{"name":"item_wraith_band","item_level":1},"slot6":{"name":"item_dragon_lance"},"stash0":{"name":"item_dragon_lance"},"neutral1":{"name":"item_enhancement_alert","item_level":1}},
               "abilities":{"ability2":{"name":"sniper_take_aim","level":4,"ability_active":true}}})
    }

    #[test]
    fn current_snapshot_calculates_only_equipped_and_passive_modifiers() {
        let c = catalog();
        let mut raw = snapshot();
        let original = HeroStats::from_snapshot(&raw, &c, None);
        assert_eq!(original.clock, Some(1345.));
        assert_eq!(
            original.attrs,
            [45., 70., 48.].map(|n| Some(Span::estimated(n)))
        );
        assert_eq!(
            original.range.unwrap(),
            Span {
                lo: 950.,
                hi: 1030.,
                observed: false
            }
        );
        assert_eq!(original.health, "1100 / 1100");
        assert_eq!(original.mana, "170 / 651");
        assert_eq!(original.bat, Some(Span::estimated(1.7)));
        // A later equipment move changes only the currently selected packet.
        raw["map"]["clock_time"] = json!(1400);
        raw["items"]["slot2"] = json!({"name":"item_dragon_lance"});
        raw["items"]["slot3"] = json!({"name":"item_hurricane_pike"});
        let later = HeroStats::from_snapshot(&raw, &c, None);
        assert_eq!(later.attrs[0], Some(Span::estimated(55.)));
        assert_eq!(later.range.unwrap().lo, 1080.); // Lance/Pike do not double-stack
        assert!(later.interval.unwrap().lo > 0.8); // active Pike AS not added
        // Scrub backwards or remove item: never reuse the later stats.
        assert_eq!(
            HeroStats::from_snapshot(&snapshot(), &c, None).range,
            original.range
        );
    }

    #[test]
    fn direct_fields_override_estimates_and_uncertain_item_state_is_a_range() {
        let c = catalog();
        let mut raw = snapshot();
        raw["hero"]["attributes_level"] = json!(2);
        raw["items"]["slot0"] = json!({"name":"item_power_treads"});
        let stats = HeroStats::from_snapshot(&raw, &c, None);
        assert_eq!(
            stats.attrs[0].unwrap(),
            Span {
                lo: 49.,
                hi: 59.,
                observed: false
            }
        );
        raw["hero"]["strength"] = json!(56);
        raw["hero"]["attack_range"] = json!(1150);
        raw["hero"]["base_attack_time"] = json!(1.5);
        let stats = HeroStats::from_snapshot(&raw, &c, None);
        assert_eq!(stats.attrs[0], Some(Span::observed(56.)));
        assert_eq!(stats.range, Some(Span::observed(1150.)));
        assert_eq!(stats.bat, Some(Span::observed(1.5)));
        let missing = HeroStats::from_snapshot(
            &json!({"hero":{"name":"unknown","health":5}}),
            &Catalog::default(),
            None,
        );
        assert!(missing.attrs.iter().all(Option::is_none));
        assert!(missing.range.is_none());
        assert_eq!(missing.health, "5 / —");
    }

    #[test]
    fn exact_build_item_values_precede_current_catalog() {
        let c = catalog();
        let pinned = dk2b_dota_assets::reference::Bundle {
            items: json!({"wraith_band":{"values":{"bonus_strength":"4"}}}),
            ..Default::default()
        };
        let stats =
            HeroStats::from_snapshot(&snapshot(), &c, Some((&pinned.items, &pinned.abilities)));
        assert_eq!(stats.attrs[0], Some(Span::estimated(47.)));
    }
}
