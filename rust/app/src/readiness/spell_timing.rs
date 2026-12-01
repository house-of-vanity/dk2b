//! Time until each visible, learned spell could be cast individually.
use super::{State, mana_cost, state};
use crate::{chat_text::ChatText, i18n::Language};
use serde_json::Value;

pub(crate) fn visible_ability(ability: &Value) -> bool {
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
        crate::assets::valid("abilities", name)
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

pub(crate) fn visible_slots(abilities: &Value) -> Vec<(u32, &Value)> {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    MissingAbilities,
    MissingLevel,
    CooldownUnknown,
    AvailabilityUnknown,
    NoCharges,
    Disabled,
    Stunned,
    Silenced,
    Disarmed,
    ManaCost,
    ManaUnknown,
    InsufficientMana,
    RegenUnknown,
    NoRegen,
    ConflictingMana,
    ManaCapacity,
    Expired,
}

impl Reason {
    pub(crate) fn mana_shortage(self) -> bool {
        matches!(
            self,
            Self::InsufficientMana
                | Self::RegenUnknown
                | Self::NoRegen
                | Self::ConflictingMana
                | Self::ManaCapacity
        )
    }

    pub(crate) fn text(self, language: Language) -> &'static str {
        use Reason::*;
        let en = match self {
            MissingAbilities => "No spells observed",
            MissingLevel => "Spell level unknown",
            CooldownUnknown => "Cooldown unknown",
            AvailabilityUnknown => "Cast availability unknown",
            NoCharges => "Charge restore time unknown",
            Disabled => "Cast unavailable",
            Stunned => "Stunned or hexed",
            Silenced => "Silenced",
            Disarmed => "Disarmed",
            ManaCost => "Mana cost unknown",
            ManaUnknown => "Current mana unknown",
            InsufficientMana => "Not enough mana",
            RegenUnknown => "Mana recovery unknown",
            NoRegen => "Mana is not regenerating",
            ConflictingMana => "Game reports insufficient mana",
            ManaCapacity => "Cost exceeds maximum mana",
            Expired => "Awaiting a fresh observation",
        };
        language.text(en)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timer {
    Ready,
    Wait { seconds: u32, mana_limited: bool },
    AtLeast { seconds: u32, reason: Reason },
    Unknown(Reason),
    Dead,
    NoActiveSpells,
}

pub(crate) struct SpellSlot<'a> {
    pub name: &'a str,
    pub ability: &'a Value,
    pub state: State,
    pub combo_cast: bool,
    pub mana_cost: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ComboMana {
    pub ultimate: Option<usize>,
    pub remaining: f64,
    pub missing: f64,
}

pub(crate) struct Timing<'a> {
    pub slots: Vec<SpellSlot<'a>>,
    pub timer: Timer,
    pub combo: Option<ComboMana>,
}

fn combo_mana(slots: &[SpellSlot<'_>], mana: Option<f64>) -> Option<ComboMana> {
    let mana = mana.filter(|m| m.is_finite() && *m >= 0.)?;
    let mut total = 0.;
    let mut ultimate = None;
    let mut ult_cost = 0.;
    for (index, slot) in slots.iter().enumerate().filter(|(_, s)| s.combo_cast) {
        let cost = slot.mana_cost?;
        // A ready cast with an unaffordable reference cost implies an unobserved discount.
        if cost > mana { return None; }
        total += cost;
        if slot.ability["ultimate"] == true && ultimate.is_none() {
            ultimate = Some(index);
            ult_cost = cost;
        }
    }
    Some(ComboMana { ultimate, remaining: mana - ult_cost, missing: (total - mana).max(0.) })
}

pub(crate) fn project<'a>(
    raw: &'a Value,
    knowledge: &ChatText,
    mana_regen: Option<f64>,
    age: f64,
) -> Timing<'a> {
    let mana_regen = mana_regen.or_else(|| raw["hero"]["mana_regen"].as_f64());
    project_with(raw, mana_regen, age, |name, ability| {
        knowledge.with_definition("abilities", name, |definition| {
            evidence(ability, &raw["hero"], definition)
        })
    })
}

fn evidence(ability: &Value, hero: &Value, definition: Option<&Value>) -> (State, Option<f64>, bool) {
    let observed = state("abilities", ability, hero, definition);
    let cost = mana_cost(ability, definition).map(|cost| cost.value);
    let combo_cast = observed == State::Ready && ability["level"].as_u64().is_some_and(|n| n > 0)
        && super::ability_kind(ability) != super::AbilityKind::AttackModifier
        && !super::has_behavior(ability, "Toggle")
        && !definition.is_some_and(|d| super::has_behavior(d, "Toggle"));
    (observed, cost, combo_cast)
}

#[derive(Default)]
struct Wait {
    cooldown: f64,
    mana: f64,
}

fn mana_wait(
    ability: &Value,
    hero: &Value,
    cost: Option<f64>,
    regen: Option<f64>,
) -> Result<f64, Reason> {
    let affordable = ability["mana_can_cast"].as_bool();
    if affordable == Some(true) {
        return Ok(0.0);
    }
    let missing = |reason| {
        if affordable == Some(false) {
            Reason::InsufficientMana
        } else {
            reason
        }
    };
    let cost = cost.ok_or_else(|| missing(Reason::ManaCost))?;
    if cost == 0.0 && affordable != Some(false) {
        return Ok(0.0);
    }
    let mana = hero["mana"]
        .as_f64()
        .filter(|v| *v >= 0.0)
        .ok_or_else(|| missing(Reason::ManaUnknown))?;
    if cost <= mana {
        return if affordable == Some(false) {
            Err(Reason::ConflictingMana)
        } else {
            Ok(0.0)
        };
    }
    if hero["max_mana"]
        .as_f64()
        .is_some_and(|cap| cap >= 0.0 && cost > cap)
    {
        return Err(Reason::ManaCapacity);
    }
    match regen.filter(|r| r.is_finite()) {
        Some(r) if r > 0.0 => Ok((cost - mana) / r),
        Some(_) => Err(Reason::NoRegen),
        None => Err(Reason::RegenUnknown),
    }
}

/// Waits are measured from the source snapshot in game time. The caller
/// accounts for elapsed game seconds once for both kinds of wait.
fn observed_wait(
    ability: &Value,
    hero: &Value,
    observed: &State,
    cost: Option<f64>,
    regen: Option<f64>,
) -> Result<Wait, Reason> {
    if ability["level"].as_u64().is_none() {
        return Err(Reason::MissingLevel);
    }
    match observed {
        State::Ready => return Ok(Wait::default()),
        State::Stunned => return Err(Reason::Stunned),
        State::Silenced => return Err(Reason::Silenced),
        State::Disarmed => return Err(Reason::Disarmed),
        State::NoCharges => return Err(Reason::NoCharges),
        State::Disabled => return Err(Reason::Disabled),
        State::Cooldown(_) | State::NoMana(_) | State::Unknown => {}
        // These do not participate in the timer.
        State::Unlearned | State::Passive | State::Dead => unreachable!(),
    }
    let mana = mana_wait(ability, hero, cost, regen)?;
    let cd = ability["cooldown"]
        .as_f64()
        .filter(|v| *v >= 0.0)
        .ok_or(if mana > 0. {
            Reason::InsufficientMana
        } else {
            Reason::CooldownUnknown
        })?;
    let cooldown = match observed {
        State::Cooldown(charge_or_spell) => cd.max(*charge_or_spell),
        _ => cd,
    };
    if matches!(observed, State::Unknown) && cooldown == 0.0 && mana == 0.0 {
        // A zero cooldown does not confirm that the engine allows the cast.
        return Err(Reason::AvailabilityUnknown);
    }
    Ok(Wait { cooldown, mana })
}

fn project_with<'a>(
    raw: &'a Value,
    regen: Option<f64>,
    age: f64,
    mut read: impl FnMut(&str, &Value) -> (State, Option<f64>, bool),
) -> Timing<'a> {
    let age = if age.is_finite() { age.max(0.0) } else { 0.0 };
    let hero = &raw["hero"];
    let dead = hero["alive"] == false;
    let mut longest = Wait::default();
    let mut unconfirmed = None;
    let mut active = false;
    let mut expired = false;
    let mut slots = Vec::new();
    for (_, ability) in visible_slots(&raw["abilities"]) {
        let name = ability["name"].as_str().expect("visible slots have a name");
        let (mut state, cost, combo_cast) = read(name, ability);
        if !dead && !matches!(state, State::Passive | State::Unlearned | State::Dead) {
            active = true;
            let wait = observed_wait(ability, hero, &state, cost, regen);
            if let State::Cooldown(cd) = state {
                state = if cd > age {
                    State::Cooldown(cd - age)
                } else {
                    State::Unknown
                };
            }
            match wait {
                Err(reason) => {
                    // Even when one deadline is unknown, the observed cooldown
                    // and a known mana recovery time still bound the wait.
                    if ability["level"].as_u64().is_some_and(|level| level > 0) {
                        let cd = ability["cooldown"].as_f64().unwrap_or_default()
                            .max(ability["charge_cooldown"].as_f64()
                                .filter(|_| ability["charges"].as_u64() == Some(0))
                                .unwrap_or_default());
                        longest.cooldown = longest.cooldown.max(cd - age);
                        if let Ok(mana) = mana_wait(ability, hero, cost, regen) {
                            longest.mana = longest.mana.max(mana - age);
                        }
                    }
                    if unconfirmed.is_none() || reason.mana_shortage() {
                        unconfirmed = Some(reason);
                    }
                }
                Ok(wait) => {
                    let cooldown = (wait.cooldown - age).max(0.0);
                    let mana = (wait.mana - age).max(0.0);
                    longest.cooldown = longest.cooldown.max(cooldown);
                    longest.mana = longest.mana.max(mana);
                    if cooldown == 0.0 && mana > 0.0 {
                        state = State::NoMana(cost);
                    } else if cooldown == 0.0 && mana == 0.0 && state != State::Ready {
                        state = State::Unknown;
                        expired = true;
                    }
                }
            }
        }
        slots.push(SpellSlot {
            name,
            ability,
            state,
            combo_cast,
            mana_cost: cost,
        });
    }
    let seconds = longest.mana.max(longest.cooldown).ceil();
    let timer = if dead {
        Timer::Dead
    } else if slots.is_empty() {
        Timer::Unknown(Reason::MissingAbilities)
    } else if !active {
        Timer::NoActiveSpells
    } else if seconds > f64::from(u32::MAX) {
        Timer::Unknown(Reason::AvailabilityUnknown)
    } else if let Some(reason) = unconfirmed {
        if seconds > 0. {
            Timer::AtLeast { seconds: seconds as u32, reason }
        } else {
            Timer::Unknown(reason)
        }
    } else if seconds > 0.0 {
        Timer::Wait {
            seconds: seconds as u32,
            // Choose the color at the instant cooldowns finish. Rounding two
            // different deadlines to the same display second hides a shortage.
            mana_limited: longest.mana > longest.cooldown,
        }
    } else if expired {
        Timer::Unknown(Reason::Expired)
    } else {
        Timer::Ready
    };
    let combo = if timer == Timer::Ready {
        combo_mana(&slots, hero["mana"].as_f64())
    } else { None };
    Timing { slots, timer, combo }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn live_regen_is_used_when_snapshot_metrics_are_not_yet_available() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let raw = json!({"hero":{"alive":true,"mana":40,"max_mana":200,"mana_regen":2},
            "abilities":{"ability0":{"name":"test_spell","level":1,"mana_cost":100,
                "cooldown":5,"can_cast":false}}});
        assert_eq!(
            project(&raw, &knowledge, None, 0.).timer,
            expected(30, true)
        );
        assert_eq!(
            project(&raw, &knowledge, None, 5.).timer,
            expected(25, true)
        );
        assert_eq!(
            project(&raw, &knowledge, Some(4.), 0.).timer,
            expected(15, true)
        );
    }

    fn projection(raw: &Value, regen: Option<f64>, age: f64) -> Timing<'_> {
        project_with(raw, regen, age, |_, ability| {
            evidence(ability, &raw["hero"], None)
        })
    }

    fn spell(name: &str, level: u32, cooldown: u32, mana_cost: u32, can_cast: bool) -> Value {
        json!({ "name": name, "level": level, "cooldown": cooldown, "mana_cost": mana_cost, "can_cast": can_cast })
    }

    fn expected(seconds: u32, mana_limited: bool) -> Timer {
        Timer::Wait {
            seconds,
            mana_limited,
        }
    }

    #[test]
    fn first_six_real_slots_follow_numeric_gsi_order_after_filtering() {
        let mut spells = json!({
            "ability0":{"name":"generic_hidden"},
            "ability1":{"name":"secret","is_hidden":true},
            "ability3":{"name":"special_bonus_attack_speed_10"},
            "ability4":{"name":"attribute_bonus"},
            "ability5":{"name":"invoker_empty1"},
            "ability6":{"name":"hidden_spell","hidden":true},
            "ability_7":{"name":"bad_slot_key"},
            "ability9":{"name":""},
            "hero":{"name":"not_a_slot"}
        });
        for n in [15, 2, 13, 10, 14, 8, 12, 11] {
            spells[format!("ability{n}")] = spell(&format!("test_{n}"), 1, n, 0, false);
        }
        let raw = json!({"hero":{"alive":true},"abilities":spells});
        let view = projection(&raw, None, 0.);
        assert_eq!(
            view.slots.iter().map(|s| s.name).collect::<Vec<_>>(),
            [
                "test_2", "test_8", "test_10", "test_11", "test_12", "test_13"
            ]
        );
        assert_eq!(view.timer, expected(13, false));
    }

    #[test]
    fn keepers_recorded_five_buttons_match_local_peer_and_history_in_both_q_states() {
        use crate::team_state::TeamFrame;
        let mut raw = json!({"map":{"matchid":"123","clock_time":547},
            "player":{"steamid":"10","team_name":"radiant"},
            "hero":{"name":"npc_dota_hero_keeper_of_the_light","aghanims_scepter":true}});
        let mut names = ["keeper_of_the_light_illuminate", "keeper_of_the_light_blinding_light",
            "keeper_of_the_light_chakra_magic", "keeper_of_the_light_will_o_wisp",
            "keeper_of_the_light_spirit_form"];
        for (index, name) in names.iter().copied().chain(["keeper_of_the_light_bright_speed",
            "plus_high_five", "plus_guild_banner"]).enumerate() {
            raw["abilities"][format!("ability{index}")] = json!({"name":name,"level":1,
                "passive":index == 5,"ability_active":true,"can_cast":index != 5});
        }
        for q in ["keeper_of_the_light_illuminate","keeper_of_the_light_illuminate_end"] {
            raw["abilities"]["ability0"]["name"] = json!(q);
            names[0] = q;
            let peer = TeamFrame::from_gsi(&raw).unwrap();
            for packet in [&raw, &peer.state] {
                let bar = visible_slots(&packet["abilities"]);
                assert_eq!(bar.iter().map(|(_,v)| v["name"].as_str().unwrap()).collect::<Vec<_>>(), names);
            }
            assert_eq!(crate::hud::ability_slots(&raw).len(), 5);
        }
        assert!(visible_ability(&json!({"name":"phantom_assassin_coup_de_grace","passive":true})));
    }

    #[test]
    fn cosmetic_actions_do_not_occupy_slots_or_delay_spell_readiness() {
        let mut abilities = json!({});
        for (index, name) in [
            "seasonal_ti9_banner",
            "seasonal_ti9_high_five",
            "high_five",
            "guild_banner",
        ]
        .into_iter()
        .enumerate()
        {
            abilities[format!("ability{index}")] = spell(name, 1, 60, 0, false);
        }
        abilities["ability4"] = spell("weaver_shukuchi", 1, 0, 0, true);
        let raw = json!({"hero":{"alive":true,"mana":100},"abilities":abilities});
        let view = projection(&raw, None, 0.);
        assert_eq!(
            view.slots.iter().map(|s| s.name).collect::<Vec<_>>(),
            ["weaver_shukuchi"]
        );
        assert_eq!(view.timer, Timer::Ready);
    }

    #[test]
    fn weaver_four_spells_at_11_12_are_limited_by_nine_seconds_of_shukuchi() {
        let raw = json!({"map":{"clock_time":672},"hero":{"name":"npc_dota_hero_weaver","mana":349,"health":675,"alive":true},
        "abilities":{
            "ability0":{"name":"weaver_the_swarm","level":1,"passive":false,"can_cast":true,"cooldown":0},
            "ability1":{"name":"weaver_shukuchi","level":1,"passive":false,"can_cast":false,"cooldown":9},
            "ability2":{"name":"weaver_geminate_attack","level":3,"passive":false,"can_cast":false,"cooldown":2},
            "ability3":{"name":"weaver_time_lapse","level":1,"passive":false,"can_cast":true,"cooldown":0}
        }});
        let view = projection(&raw, None, 0.);
        assert_eq!(
            view.slots.iter().map(|s| s.name).collect::<Vec<_>>(),
            [
                "weaver_the_swarm",
                "weaver_shukuchi",
                "weaver_geminate_attack",
                "weaver_time_lapse"
            ]
        );
        assert_eq!(view.timer, expected(9, false));
        assert_eq!(projection(&raw, None, 1.).timer, expected(8, false));
        assert_eq!(
            projection(&raw, None, 9.).timer,
            Timer::Unknown(Reason::Expired)
        );
    }

    #[test]
    fn takes_the_longest_individual_wait_including_long_cooldowns_and_rounding_ties() {
        let mut raw = json!({"hero":{"mana":100, "max_mana":600},"abilities":{
            "ability0":spell("test_cd",1,130,80,false),
            "ability1":spell("test_mana",1,3,360,false),
            "ability2":spell("test_second_cost",1,3,330,false)
        }});
        // 260 mana / 2 per second = 130s, the same as the other spell's CD.
        assert_eq!(projection(&raw, Some(2.), 0.).timer, expected(130, false));
        let later = projection(&raw, Some(2.), 3.5);
        assert_eq!(later.timer, expected(127, false));
        assert_eq!(later.slots[0].state, State::Cooldown(126.5));
        assert_eq!(later.slots[1].state, State::NoMana(Some(360.0)));
        raw["abilities"]["ability0"]["cooldown"] = json!(128);
        assert_eq!(projection(&raw, Some(2.), 0.).timer, expected(130, true));
        raw["abilities"]["ability1"]["mana_cost"] = json!(355.5);
        assert_eq!(projection(&raw, Some(2.), 0.).timer, expected(128, false));
        raw["abilities"]["ability0"]["cooldown"] = json!(127.5);
        assert_eq!(projection(&raw, Some(2.), 0.).timer, expected(128, true));
        assert_eq!(projection(&raw, Some(2.), 126.).timer, expected(2, true));
    }

    #[test]
    fn mana_is_never_summed_and_observed_castability_wins_over_base_cost_and_cooldown() {
        let raw = json!({"hero":{"mana":100},"abilities":{
            "ability0":spell("test_first",1,0,80,true),
            "ability1":spell("test_second",1,0,90,true),
            "ability2":spell("test_discount",1,13,1000,true)
        }});
        assert_eq!(projection(&raw, None, 0.).timer, Timer::Ready);
        let mut on_cd = raw.clone();
        on_cd["abilities"]["ability1"] = spell("test_second", 1, 91, 90, false);
        assert_eq!(projection(&on_cd, None, 0.).timer, expected(91, false));
    }

    #[test]
    fn passive_and_unlearned_icons_remain_visible_without_delaying_active_spells() {
        let mut raw = json!({"hero":{"mana":0},"abilities":{
            "ability0":{"name":"test_passive","level":3,"passive":true,"can_cast":false, "cooldown":190},
            "ability1":spell("test_unlearned",0,355,999,false),
            "ability2":spell("test_free",1,9,0,false)
        }});
        let view = projection(&raw, None, 0.);
        assert_eq!(view.slots.len(), 3);
        assert_eq!(view.slots[0].state, State::Passive);
        assert_eq!(view.slots[1].state, State::Unlearned);
        assert_eq!(view.timer, expected(9, false));
        raw["abilities"].as_object_mut().unwrap().remove("ability2");
        assert_eq!(projection(&raw, None, 0.).timer, Timer::NoActiveSpells);
        raw["hero"]["alive"] = json!(false);
        assert_eq!(projection(&raw, None, 0.).timer, Timer::Dead);
        assert_eq!(
            projection(&Value::Null, None, 0.).timer,
            Timer::Unknown(Reason::MissingAbilities)
        );
    }

    #[test]
    fn silencer_combo_reserves_the_ultimate_and_excludes_per_attack_mana() {
        let mut raw = json!({"map":{"matchid":"123","clock_time":981},
            "player":{"steamid":"10","team_name":"radiant"},
            "hero":{"name":"npc_dota_hero_silencer","alive":true,"mana":502},
            "abilities":{
                "ability0":spell("silencer_curse_of_the_silent",1,0,120,true),
                "ability1":spell("silencer_glaives_of_wisdom",4,0,18,true),
                "ability2":spell("silencer_last_word",3,0,110,true),
                "ability3":{"name":"silencer_brain_drain","level":1,"passive":true},
                "ability4":{"name":"silencer_global_silence","level":1,"can_cast":true,"ultimate":true}
            }});
        let timing = projection(&raw, None, 0.);
        assert_eq!(
            timing.slots.iter().map(|s| s.name).collect::<Vec<_>>(),
            ["silencer_curse_of_the_silent", "silencer_glaives_of_wisdom",
             "silencer_last_word", "silencer_global_silence"]
        );
        let peer = crate::team_state::TeamFrame::from_gsi(&raw).unwrap();
        assert_eq!(crate::hud::ability_slots(&peer.state).len(), 4);
        assert!(peer.state["abilities"]["ability3"].is_null());
        assert_eq!(peer.state["abilities"]["ability4"]["name"], "silencer_global_silence");
        let budget = timing.combo.unwrap();
        assert_eq!((budget.remaining, budget.missing), (202., 28.));
        assert_eq!(timing.slots[budget.ultimate.unwrap()].name, "silencer_global_silence");
        assert_eq!(timing.slots.iter().filter(|s| s.combo_cast).count(), 3);
        raw["hero"]["mana"] = json!(530);
        assert_eq!(projection(&raw, None, 0.).combo.unwrap().missing, 0.);
        raw["abilities"]["ability5"] = json!({"name":"variable_test_spell","level":1,"can_cast":true});
        assert_eq!(projection(&raw, None, 0.).combo, None);
        let timing = project_with(&raw, None, 0., |name, ability| {
            let toggle = json!({"behavior":["No Target","Toggle"]});
            evidence(ability, &raw["hero"], (name == "variable_test_spell").then_some(&toggle))
        });
        assert_eq!(timing.combo.unwrap().missing, 0.);
        raw["abilities"]["ability0"]["can_cast"] = json!(false);
        raw["abilities"]["ability0"]["cooldown"] = json!(9);
        assert!(projection(&raw, None, 0.).combo.is_none());
    }

    #[test]
    fn silencer_at_103_mana_shows_a_shortage_until_the_first_spell_is_affordable() {
        let mut raw = json!({"hero":{"name":"npc_dota_hero_silencer","alive":true,"mana":103},
            "abilities":{
            "ability0":{"name":"silencer_curse_of_the_silent","level":1,"cooldown":0,"can_cast":false},
            "ability1":{"name":"silencer_glaives_of_wisdom","level":3,"cooldown":0,"can_cast":true},
            "ability2":{"name":"silencer_last_word","level":1,"cooldown":0,"can_cast":true},
            "ability3":{"name":"silencer_brain_drain","level":1,"passive":true},
            "ability4":{"name":"silencer_global_silence","level":0,"can_cast":false}
        }});
        let view = projection(&raw, None, 0.);
        assert_eq!(view.slots[0].state, State::NoMana(Some(120.)));
        assert_eq!(view.timer, Timer::Unknown(Reason::RegenUnknown));
        assert_eq!(projection(&raw, Some(2.), 0.).timer, expected(9, true));
        raw["abilities"]["ability2"]["can_cast"] = json!(false);
        raw["abilities"]["ability2"]["cooldown"] = json!(8);
        assert_eq!(projection(&raw, None, 0.).timer, Timer::AtLeast { seconds: 8, reason: Reason::RegenUnknown });
    }

    #[test]
    fn shortage_unknown_cooldowns_disabled_casts_and_charges_keep_honest_estimates() {
        let mut raw = json!({"hero":{"mana":40,"max_mana":110},"abilities":{
            "ability0":spell("test_charge",1,2,100,false)
        }});
        assert_eq!(
            projection(&raw, None, 0.).timer,
            Timer::AtLeast { seconds: 2, reason: Reason::RegenUnknown }
        );
        assert_eq!(
            projection(&raw, Some(0.), 0.).timer,
            Timer::AtLeast { seconds: 2, reason: Reason::NoRegen }
        );
        raw["hero"]["max_mana"] = json!(90);
        assert_eq!(
            projection(&raw, Some(2.), 0.).timer,
            Timer::AtLeast { seconds: 2, reason: Reason::ManaCapacity }
        );
        raw["abilities"]["ability0"]["mana_can_cast"] = json!(true);
        assert_eq!(projection(&raw, None, 0.).timer, expected(2, false));
        raw["abilities"]["ability0"]["charges"] = json!(0);
        raw["abilities"]["ability0"]["max_charges"] = json!(2);
        assert_eq!(
            projection(&raw, None, 0.).timer,
            Timer::AtLeast { seconds: 2, reason: Reason::NoCharges }
        );
        raw["abilities"]["ability0"]["charge_cooldown"] = json!(10);
        assert_eq!(projection(&raw, None, 0.).timer, expected(10, false));
        raw["abilities"]["ability0"]
            .as_object_mut()
            .unwrap()
            .remove("cooldown");
        assert_eq!(
            projection(&raw, None, 0.).timer,
            Timer::AtLeast { seconds: 10, reason: Reason::CooldownUnknown }
        );
        raw["hero"]["silenced"] = json!(true);
        assert_eq!(
            projection(&raw, None, 0.).timer,
            Timer::AtLeast { seconds: 10, reason: Reason::Silenced }
        );
    }
}
