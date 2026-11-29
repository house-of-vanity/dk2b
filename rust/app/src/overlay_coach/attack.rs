use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, sync::LazyLock};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attack {
    Melee,
    Ranged,
}

impl Attack {
    fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "melee" | "dota_unit_cap_melee_attack" => Some(Self::Melee),
            "ranged" | "dota_unit_cap_ranged_attack" => Some(Self::Ranged),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Melee => "melee",
            Self::Ranged => "ranged",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Profile {
    base: Option<Attack>,
    observed: Option<Attack>,
    has_melee_form: bool,
}

impl Profile {
    pub fn eligible(self, item: &str) -> bool {
        // Battle Fury's farm effect, Cleave, requires melee attacks. The item
        // is purchasable by a ranged hero; this rule governs suggested builds.
        item != "bfury" || self.has_melee_form || self.observed.or(self.base) == Some(Attack::Melee)
    }
    pub fn facts(self) -> Value {
        json!({"base_attack":self.base.map(Attack::label), "observed_attack":self.observed.map(Attack::label),
            "has_melee_form":self.has_melee_form, "battle_fury_cleave_suitable":self.eligible("bfury")})
    }
}

#[derive(Default)]
pub(super) struct HeroAttacks(HashMap<String, Attack>);

impl HeroAttacks {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("heroes.json");
        let mut result = Self::default();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() <= 16 * 1024 * 1024)
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(Value::Object(data)) = serde_json::from_slice(&bytes)
        {
            for row in data.values() {
                if let Some(name) = row["name"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("npc_dota_hero_"))
                    && let Some(attack) = row["attack_type"].as_str().and_then(Attack::parse)
                {
                    result.0.insert(name.to_owned(), attack);
                }
            }
        }
        result
    }
    pub fn profile(&self, hero: &str, packet: &Value) -> Profile {
        static BUILTIN: LazyLock<HashMap<&str, Attack>> = LazyLock::new(|| {
            include_str!("../../assets/hero_attack_types.txt")
                .lines()
                .filter_map(|row| {
                    let mut fields = row.split_whitespace();
                    Some((fields.next()?, Attack::parse(fields.next()?)?))
                })
                .collect()
        });
        let observed = packet
            .pointer("/hero/attack_type")
            .and_then(Value::as_str)
            .and_then(Attack::parse)
            .or_else(|| {
                packet
                    .pointer("/hero/is_ranged")
                    .and_then(Value::as_bool)
                    .map(|ranged| {
                        if ranged {
                            Attack::Ranged
                        } else {
                            Attack::Melee
                        }
                    })
            });
        Profile {
            base: self.0.get(hero).or_else(|| BUILTIN.get(hero)).copied(),
            observed,
            // Either can deliberately use its melee form in a sustained build.
            has_melee_form: matches!(
                hero,
                "troll_warlord" | "lone_druid" | "dragon_knight" | "terrorblade"
            ),
        }
    }
}
