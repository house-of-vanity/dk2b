//! A fighting sequence contains deliberate casts. A save or attack proc can be
//! useful during a fight without being a prerequisite for starting one.
use crate::readiness::{self, AbilityKind};
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};

static CONDITIONAL: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    include_str!("../../assets/combat_prerequisites.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
        .collect()
});

fn spell_id(name: &str) -> bool {
    crate::assets::valid("abilities", name)
        && !name.starts_with("special_bonus")
        && !name.starts_with("generic_hidden")
        && !matches!(name, "attribute_bonus" | "empty")
}

pub(super) fn named_slot(a: &Value) -> Option<&str> {
    a["name"].as_str().filter(|s| spell_id(s))
}

fn eligible(name: &str, slot: Option<&Value>) -> bool {
    !CONDITIONAL.contains(name)
        && match slot {
            Some(slot) => readiness::ability_kind(slot) != AbilityKind::Passive,
            None => readiness::reference_kind(name) != Some(AbilityKind::Passive),
        }
}

pub(super) fn eligible_slot(slot: &Value) -> bool {
    named_slot(slot).is_some_and(|name| eligible(name, Some(slot)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Selected,
    ObservedUltimate,
    NoPlan,
    NoCombatCasts,
}

pub(crate) struct Sequence {
    pub spells: Vec<String>,
    pub source: Source,
}

pub(crate) fn sequence(raw: &Value, proposed: &[String]) -> Sequence {
    let slots = raw["abilities"].as_object();
    if proposed.is_empty() {
        let ultimate = slots
            .into_iter()
            .flatten()
            .filter_map(|(key, a)| {
                let id = named_slot(a)?;
                let slot = key.strip_prefix("ability")?.parse::<u16>().ok()?;
                let active_known = a["passive"] == false || readiness::reference_kind(id).is_some();
                (a["ultimate"] == true
                    && a["ability_active"] != false
                    && active_known
                    && eligible(id, Some(a)))
                .then_some((slot, id))
            })
            .min_by_key(|(slot, _)| *slot);
        return match ultimate {
            Some((_, id)) => Sequence {
                spells: vec![id.to_owned()],
                source: Source::ObservedUltimate,
            },
            None => Sequence {
                spells: vec![],
                source: Source::NoPlan,
            },
        };
    }
    let mut spells = Vec::with_capacity(proposed.len().min(4));
    for id in proposed {
        if !spell_id(id) || spells.contains(id) {
            continue;
        }
        let slot = slots
            .into_iter()
            .flat_map(|s| s.values())
            .find(|a| a["name"].as_str() == Some(id));
        // A missed or swapped slot leaves the cast in the sequence. Its current
        // readiness will be unknown, rather than making the hero appear ready.
        if eligible(id, slot) {
            spells.push(id.clone());
            if spells.len() == 4 {
                break;
            }
        }
    }
    let source = if spells.is_empty() {
        Source::NoCombatCasts
    } else {
        Source::Selected
    };
    Sequence { spells, source }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn proactive_sequence_preserves_order_and_dual_purpose_casts() {
        let raw = json!({"abilities":{"ability0":{"name":"weaver_geminate_attack","passive":false,"can_cast":true},
            "ability1":{"name":"weaver_time_lapse","ultimate":true,"can_cast":true},
            "ability2":{"name":"weaver_shukuchi","can_cast":false},"ability3":{"name":"weaver_the_swarm"}}});
        let chosen = [
            "weaver_shukuchi",
            "weaver_geminate_attack",
            "weaver_the_swarm",
            "weaver_time_lapse",
        ]
        .map(String::from);
        let result = sequence(&raw, &chosen);
        assert_eq!(result.source, Source::Selected);
        assert_eq!(result.spells, ["weaver_shukuchi", "weaver_the_swarm"]);
        assert_eq!(sequence(&raw, &[]).source, Source::NoPlan);
        assert_eq!(sequence(&raw, &chosen[3..]).source, Source::NoCombatCasts);
        for id in [
            "faceless_void_time_walk",
            "drow_ranger_frost_arrows",
            "omniknight_purification",
            "doom_bringer_devour",
        ] {
            assert!(eligible(id, None), "{id}");
        }
        assert!(!eligible("sniper_headshot", None));
    }

    #[test]
    fn missing_spell_remains_unknown_and_observed_ultimate_is_explicit() {
        let raw = json!({"abilities":{"ability5":{"name":"enigma_black_hole","ultimate":true,"cooldown":22}}});
        let chosen = ["enigma_midnight_pulse", "enigma_black_hole"].map(String::from);
        assert_eq!(sequence(&raw, &chosen).spells, chosen);
        let fallback = sequence(&raw, &[]);
        assert_eq!(fallback.source, Source::ObservedUltimate);
        assert_eq!(fallback.spells, ["enigma_black_hole"]);
        assert_eq!(
            sequence(&raw, &["oracle_false_promise".into()]).source,
            Source::NoCombatCasts
        );
    }
}
