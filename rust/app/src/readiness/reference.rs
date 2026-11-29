use super::AbilityKind;
use std::{collections::HashMap, sync::LazyLock};

struct Entry {
    kind: AbilityKind,
    mana: Option<Vec<f64>>,
}

static ABILITIES: LazyLock<HashMap<&'static str, Entry>> = LazyLock::new(|| {
    include_str!("../../assets/ability_readiness.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut tokens = line.split_ascii_whitespace();
            let name = tokens.next().expect("ability ID in bundled Valve data");
            let kind = match tokens.next() {
                Some("attack") => AbilityKind::AttackModifier,
                Some("passive") => AbilityKind::Passive,
                Some("cast") => AbilityKind::Cast,
                _ => unreachable!("invalid bundled ability type"),
            };
            let cost = tokens.next().expect("mana field in bundled Valve data");
            let mana = (cost != "?").then(|| {
                cost.split(',')
                    .map(|v| v.parse().expect("numeric mana cost"))
                    .collect()
            });
            (name, Entry { kind, mana })
        })
        .collect()
});

pub fn reference_kind(name: &str) -> Option<AbilityKind> {
    ABILITIES.get(name).map(|v| v.kind)
}

pub fn reference_cost(name: &str, level: u64) -> Option<f64> {
    let index = usize::try_from(level.checked_sub(1)?).ok()?;
    match ABILITIES.get(name)?.mana.as_deref()? {
        [cost] => Some(*cost),
        levels => levels.get(index).copied(),
    }
}

pub(super) fn variable_or_unspecified(name: &str) -> bool {
    ABILITIES
        .get(name)
        .is_some_and(|entry| entry.mana.is_none())
}
