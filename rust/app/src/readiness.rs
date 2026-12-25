pub use dota_review::readiness::*;
use serde_json::Value;
pub(crate) mod death;
pub(crate) mod spell_timing;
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
