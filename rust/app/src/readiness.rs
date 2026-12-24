//! Readiness is observed game state, never inferred from cooldown alone.
use crate::i18n::Language;
use serde_json::Value;
pub(crate) mod death;
mod reference;
pub(crate) mod spell_timing;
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
fn has_behavior(ability: &Value, tag: &str) -> bool {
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
pub(crate) fn overview_state(
    kind: &str,
    a: &Value,
    hero: &Value,
    definition: Option<&Value>,
) -> State {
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

/// A running cooldown can be projected in game time, even while reviewing a pause.
/// After it elapses we still need another observation to confirm castability.
pub fn teammate_spell(
    member: &crate::team_state::TeamMember,
    ability: &Value,
    clock: Option<f64>,
) -> State {
    if member.stale {
        return State::Unknown;
    }
    match state("abilities", ability, &member.frame.state["hero"], None) {
        State::Cooldown(seconds) => {
            let elapsed = (clock.unwrap_or(member.frame.clock) - member.frame.clock).max(0.0);
            if seconds > elapsed {
                State::Cooldown(seconds - elapsed)
            } else {
                State::Unknown
            }
        }
        result => result,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn cooldown_zero_does_not_mean_ready() {
        let hero = json!({"alive":true,"mana":55});
        assert_eq!(
            state(
                "abilities",
                &json!({"level":0,"cooldown":0,"can_cast":false}),
                &hero,
                None
            ),
            State::Unlearned
        );
        assert_eq!(
            state(
                "abilities",
                &json!({"level":3,"cooldown":0,"can_cast":false}),
                &hero,
                Some(&json!({"mc":[75,75,75,75]}))
            ),
            State::NoMana(Some(75.0))
        );
        assert_eq!(
            state("abilities", &json!({"level":1,"cooldown":0}), &hero, None),
            State::Unknown
        );
    }
    #[test]
    fn gsi_passive_and_can_cast_take_precedence() {
        let hero = json!({"alive":true,"mana":10});
        assert_eq!(
            state(
                "abilities",
                &json!({"level":1,"passive":true,"can_cast":false}),
                &hero,
                None
            ),
            State::Passive
        );
        assert_eq!(
            state(
                "abilities",
                &json!({"level":1,"can_cast":true}),
                &hero,
                Some(&json!({"mc":100}))
            ),
            State::Ready
        );
    }

    #[test]
    fn zero_conditional_and_percentage_mana_costs_are_distinguished() {
        let a = |name: &str| serde_json::json!({"name":name,"level":3});
        let gem = a("weaver_geminate_attack");
        assert_eq!(
            reference_kind("weaver_geminate_attack"),
            Some(AbilityKind::AttackModifier)
        );
        assert_eq!(
            mana_cost(&gem, None),
            Some(ManaCost {
                value: 0.,
                source: ManaSource::Valve
            })
        );
        assert_eq!(mana_cost(&a("weaver_time_lapse"), None).unwrap().value, 0.);
        assert!(
            mana_cost(
                &a("obsidian_destroyer_arcane_orb"),
                Some(&json!({"mc":"0"}))
            )
            .is_none()
        );
        assert!(mana_cost(&a("storm_spirit_ball_lightning"), Some(&json!({"mc":"30"}))).is_none());
        assert!(mana_cost(&a("absent_from_both_catalogs"), None).is_none());
        let mut observed = a("obsidian_destroyer_arcane_orb");
        observed["mana_cost"] = json!(80);
        assert_eq!(
            mana_cost(&observed, None),
            Some(ManaCost {
                value: 80.,
                source: ManaSource::Game
            })
        );
    }
    #[test]
    fn charge_and_disarm_blockers_and_hybrid_passive_readiness_follow_available_evidence() {
        let mut a = json!({"name":"weaver_geminate_attack","level":3,"passive":true,"can_cast":true,"cooldown":0});
        assert_eq!(
            state("abilities", &a, &json!({"alive":true}), None),
            State::Ready
        );
        assert_eq!(
            state(
                "abilities",
                &a,
                &json!({"alive":true,"disarmed":true}),
                None
            ),
            State::Disarmed
        );
        a = json!({"name":"other","level":2,"can_cast":true,"charges":0,"max_charges":2});
        assert_eq!(state("abilities", &a, &json!({}), None), State::NoCharges);
        a["charge_cooldown"] = json!(12);
        assert_eq!(
            state("abilities", &a, &json!({}), None),
            State::Cooldown(12.)
        );
        a["charges"] = json!(1);
        assert_eq!(state("abilities", &a, &json!({}), None), State::Ready);
        let passive = json!({"name":"unseen_passive","level":1});
        assert_eq!(
            state(
                "abilities",
                &passive,
                &json!({}),
                Some(&json!({"behavior":["Passive","Hidden"]}))
            ),
            State::Passive
        );
    }
}

#[test]
fn desktop_cooldown_during_death_does_not_change_live_castability() {
    use serde_json::json;
    let hero = json!({"alive":false,"mana":0});
    let ability = json!({"name":"lion_impale","level":2,"cooldown":7,"can_cast":false});
    assert_eq!(state("abilities", &ability, &hero, None), State::Dead);
    assert_eq!(
        overview_state("abilities", &ability, &hero, None),
        State::Cooldown(7.)
    );
    let mut ready = ability.clone();
    ready["cooldown"] = json!(0);
    assert_eq!(
        overview_state("abilities", &ready, &hero, None),
        State::Ready
    );
    ready.as_object_mut().unwrap().remove("cooldown");
    assert_eq!(
        overview_state("abilities", &ready, &hero, None),
        State::Unknown
    );
}
