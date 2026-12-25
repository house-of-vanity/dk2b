//! Readiness is observed game state, never inferred from cooldown alone.
use crate::i18n::Language;
use serde_json::Value;
pub mod reference;
pub use reference::{reference_cost, reference_kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbilityKind {
    Cast,
    AttackModifier,
    Passive,
}

pub fn ability_kind(ability: &Value) -> AbilityKind {
    let reference = ability["name"].as_str().and_then(reference_kind);
    if reference == Some(AbilityKind::AttackModifier) {
        return AbilityKind::AttackModifier;
    }
    match ability["passive"].as_bool() {
        Some(true) => AbilityKind::Passive,
        Some(false) => AbilityKind::Cast,
        None => reference.unwrap_or(AbilityKind::Cast),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManaSource {
    Game,
    LocalCatalog,
    Valve,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ManaCost {
    pub value: f64,
    pub source: ManaSource,
}

fn mana_value(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse::<f64>().ok())
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
}

/// Prefer the effective game value. OpenDota's mc is a scalar or an array of
/// base costs by level, commonly encoded as numeric strings.
pub fn mana_cost(ability: &Value, definition: Option<&Value>) -> Option<ManaCost> {
    if let Some(value) = mana_value(&ability["mana_cost"]) {
        return Some(ManaCost {
            value,
            source: ManaSource::Game,
        });
    }
    let name = ability["name"].as_str().unwrap_or("");
    if reference::variable_or_unspecified(name) {
        return None;
    }
    let level = ability["level"].as_u64().unwrap_or(1);
    let by_level = |reference: &Value| match reference.as_array().map(Vec::as_slice) {
        Some([value]) => mana_value(value),
        Some(levels) => {
            let index = usize::try_from(level.checked_sub(1)?).ok()?;
            levels.get(index).and_then(mana_value)
        }
        None => mana_value(reference),
    };
    if let Some(value) = definition.and_then(|d| by_level(&d["mc"])) {
        return Some(ManaCost {
            value,
            source: ManaSource::LocalCatalog,
        });
    }
    reference_cost(name, level).map(|value| ManaCost {
        value,
        source: ManaSource::Valve,
    })
}
#[derive(Debug, PartialEq)]
pub enum State {
    Unlearned,
    Passive,
    Ready,
    Cooldown(f64),
    NoMana(Option<f64>),
    NoCharges,
    Disabled,
    Dead,
    Silenced,
    Stunned,
    Disarmed,
    Unknown,
}
impl State {
    pub fn text(&self, language: Language) -> String {
        match self {
            Self::Unlearned => language.text("Not learned"),
            Self::Passive => language.text("Passive"),
            Self::Ready => language.text("Ready"),
            Self::Cooldown(s) => {
                return format!(
                    "{}: {} {}",
                    language.text("Cooldown"),
                    s.ceil(),
                    language.text("s")
                );
            }
            Self::NoMana(Some(cost)) => {
                return format!("{} ({cost})", language.text("Not enough mana"));
            }
            Self::NoMana(None) => language.text("Not enough mana"),
            Self::NoCharges => language.text("No charges"),
            Self::Disabled => language.text("Unavailable"),
            Self::Dead => language.text("Hero is dead"),
            Self::Silenced => language.text("Silenced"),
            Self::Stunned => language.text("Stunned / disabled"),
            Self::Disarmed => language.text("Disarmed"),
            Self::Unknown => language.text("Availability unknown"),
        }
        .into()
    }
}
pub fn has_behavior(ability: &Value, tag: &str) -> bool {
    let matches = |v: &Value| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(tag));
    let flags = &ability["behavior"];
    matches(flags) || flags.as_array().is_some_and(|a| a.iter().any(matches))
}

pub fn state(kind: &str, a: &Value, hero: &Value, definition: Option<&Value>) -> State {
    if kind == "abilities" && a["level"].as_u64() == Some(0) {
        return State::Unlearned;
    }
    let ability_class = ability_kind(a);
    let has_behavior = |tag: &str| definition.is_some_and(|d| has_behavior(d, tag));
    let hybrid = kind == "abilities"
        && (ability_class == AbilityKind::AttackModifier
            || has_behavior("Passive")
                && [
                    "Autocast",
                    "Unit Target",
                    "Point Target",
                    "No Target",
                    "Toggle",
                ]
                .iter()
                .any(|tag| has_behavior(tag)));
    let passive = !hybrid
        && (kind == "abilities" && ability_class == AbilityKind::Passive
            || a["passive"] == true
            || (a["passive"].as_bool().is_none() && has_behavior("Passive"))
            || definition.is_some_and(|d| {
                kind == "items"
                    && d["abilities"].as_array().is_some_and(Vec::is_empty)
                    && d["mc"] == false
                    && d["cd"] == false
            }));
    if passive {
        return State::Passive;
    }
    if hero["alive"].as_bool() == Some(false) {
        return State::Dead;
    }
    if a["ability_active"].as_bool() == Some(false) {
        return State::Disabled;
    }
    if hero["stunned"].as_bool() == Some(true) || hero["hexed"].as_bool() == Some(true) {
        return State::Stunned;
    }
    if kind == "abilities" && hero["silenced"].as_bool() == Some(true) {
        return State::Silenced;
    }
    if kind == "items" && hero["muted"].as_bool() == Some(true) {
        return State::Disabled;
    }
    if kind == "abilities"
        && ability_class == AbilityKind::AttackModifier
        && hero["disarmed"] == true
    {
        return State::Disarmed;
    }
    let recharge = a["charge_cooldown"].as_f64().filter(|n| *n > 0.0);
    if a["charges"].as_u64() == Some(0)
        && (recharge.is_some() || a["max_charges"].as_u64().is_some_and(|n| n > 0))
    {
        return recharge.map_or(State::NoCharges, |time| {
            State::Cooldown(time.max(a["cooldown"].as_f64().unwrap_or(0.0)))
        });
    }
    // can_cast is authoritative, including effective mana reductions and special conditions.
    if a["can_cast"].as_bool() == Some(true) {
        return State::Ready;
    }
    if let Some(cd) = a["cooldown"].as_f64().filter(|s| *s > 0.0) {
        return State::Cooldown(cd);
    }
    let cost = mana_cost(a, definition).map(|cost| cost.value);
    if a["mana_can_cast"].as_bool() == Some(false)
        || (a["can_cast"].as_bool() == Some(false)
            && cost
                .zip(hero["mana"].as_f64())
                .is_some_and(|(cost, mana)| cost > mana))
    {
        return State::NoMana(cost);
    }
    if a["can_cast"].as_bool() == Some(false) {
        State::Disabled
    } else {
        State::Unknown
    }
}

/// A desktop overview shows cooldown evidence even while the player is dead.
/// Never use this for cast recommendations: zero cooldown is not castability.
pub fn overview_state(kind: &str, a: &Value, hero: &Value, definition: Option<&Value>) -> State {
    let observed = state(kind, a, hero, definition);
    if observed != State::Dead {
        return observed;
    }
    let cooldown = a["cooldown"].as_f64().filter(|n| n.is_finite() && *n >= 0.);
    let recharge = a["charge_cooldown"]
        .as_f64()
        .filter(|n| n.is_finite() && *n > 0.);
    if a["charges"].as_u64() == Some(0)
        && (recharge.is_some() || a["max_charges"].as_u64().is_some_and(|n| n > 0))
    {
        return recharge.map_or(State::NoCharges, |r| {
            State::Cooldown(r.max(cooldown.unwrap_or(0.)))
        });
    }
    match cooldown {
        Some(n) if n > 0. => State::Cooldown(n),
        Some(_) => State::Ready,
        None => State::Unknown,
    }
}

pub mod spell_timing;
