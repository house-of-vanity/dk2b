//! Small lookup for the planner. Only a confirmed enemy's assigned abilities
//! are considered. These describe potential mechanics, never a live cast or
//! a purchased upgrade. Scores below order excerpts, not enemy threat levels.
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const ROSTER: &str = include_str!("../assets/hero_abilities.txt");

fn relevance(sentence: &str) -> u8 {
    let text = sentence.to_ascii_lowercase();
    for (score, phrases) in [
        (
            4,
            &[
                "cannot be detect",
                "true sight",
                "cannot be revealed",
                "can't be revealed",
            ][..],
        ),
        (
            3,
            &[
                "evasion",
                "evade",
                "miss attacks",
                "invisib",
                "visibility",
                "ethereal",
                "be attacked",
                "invulnerab",
                "untargetable",
                "spell immunity",
                "debuff immunity",
            ],
        ),
        (
            2,
            &[
                "teleport",
                "blink",
                "leap",
                "dash",
                "out of the world",
                "dispel",
                "silenc",
                "rooted",
                "spells back",
                "reflects",
                "leash",
                "disarm",
                "spell block",
                "shield",
            ],
        ),
        (
            1,
            &[
                "stun",
                "heal",
                "lifesteal",
                "magic resistance",
                "armor reduction",
                "breaks passive",
            ],
        ),
    ] {
        if phrases.iter().any(|word| text.contains(word)) {
            return score;
        }
    }
    0
}

fn mechanic_excerpt(description: &str) -> Option<(u8, String)> {
    let flat = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut relevant: Vec<_> = flat
        .split_inclusive(['.', '!', '?'])
        .enumerate()
        .filter_map(|(position, sentence)| {
            let sentence = sentence.trim();
            let rating = relevance(sentence);
            (rating > 0 && sentence.chars().count() <= 330).then_some((rating, position, sentence))
        })
        .collect();
    relevant.sort_by_key(|&(score, position, _)| (std::cmp::Reverse(score), position));
    let score = relevant.first()?.0;
    relevant.truncate(2);
    relevant.sort_by_key(|&(_, position, _)| position);
    let mut excerpt = relevant[0].2.to_owned();
    if let Some((_, _, next)) = relevant.get(1)
        && excerpt.chars().count() + next.chars().count() < 331
    {
        excerpt.push(' ');
        excerpt.push_str(next);
    } else if relevant.len() == 2 && relevance(&excerpt) < score {
        excerpt = relevant[1].2.to_owned();
    }
    Some((score, excerpt))
}

pub fn for_observed(opponents: &BTreeSet<String>, abilities: Option<&Value>) -> Value {
    let mut heroes = Map::new();
    if let Some(catalog) = abilities.filter(|_| !opponents.is_empty()) {
        for row in ROSTER.lines().filter(|l| !l.starts_with('#')) {
            let mut slots = row.split_ascii_whitespace();
            let Some(hero) = slots.next().filter(|name| opponents.contains(*name)) else {
                continue;
            };
            let mut spells: Vec<_> = slots.filter_map(|id| {
                let ability = catalog.get(id)?;
                let (priority, mechanic) = mechanic_excerpt(ability["desc"].as_str()?)?;
                let mut fact = json!({"spell":ability["dname"].as_str().unwrap_or(id), "mechanic":mechanic});
                if let Some(dispel) = ability["dispellable"].as_str() {
                    fact["dispellable"] = json!(dispel);
                }
                Some((priority,fact))
            }).collect();
            spells.sort_by_key(|(priority, _)| std::cmp::Reverse(*priority));
            if !spells.is_empty() {
                heroes.insert(
                    hero.into(),
                    Value::Array(spells.into_iter().take(2).map(|(_, fact)| fact).collect()),
                );
            }
        }
    }
    Value::Object(heroes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_follows_assigned_abilities_and_observed_enemies_including_limits_on_detection() {
        let defs = json!({
            "antimage_blink": {"dname":"Blink","desc":"A short distance teleportation."},
            "antimage_removed_spell":{"desc":"Becomes invisible."},
            "slark_shadow_dance":{"dname":"Shadow Dance","desc":"Slark hides in a cloud. Cannot be revealed by True Sight."},
            "riki_backstab":{"dname":"Cloak and Dagger","desc":"Becomes invisible."},
        });
        let opponents = BTreeSet::from(["antimage".into(), "slark".into()]);
        let facts = for_observed(&opponents, Some(&defs));
        assert!(
            facts["antimage"][0]["mechanic"]
                .as_str()
                .unwrap()
                .contains("teleportation")
        );
        assert!(
            facts["slark"][0]["mechanic"]
                .as_str()
                .unwrap()
                .contains("Cannot be revealed")
        );
        assert_eq!(facts["antimage"].as_array().unwrap().len(), 1);
        assert!(facts.get("riki").is_none());
        assert_eq!(for_observed(&opponents, None), json!({}));
    }
}
