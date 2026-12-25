//! Read-only, incremental death evidence from the retained local GSI packets.
//! Packet IDs, not clock buckets, preserve ordering when multiple packets have
//! the same reported game second. Values come from the last confirmed alive
//! observation, never the dead packet (gold, position and castability can change).
use crate::readiness::{self, State, spell_timing};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

// Same continuity budget as the tavern interval index: heartbeat is 10 s.
const GAP_SECONDS: f64 = 15.0;
pub const MAX_DEATHS: usize = 2048;
const MAX_SPELLS: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeathAnalytics {
    pub deaths: Vec<DeathMoment>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeathMoment {
    /// Native event clock when available; otherwise first observed dead clock.
    pub clock: f64,
    /// Last confirmed alive GSI clock, not an interpolated death-time sample.
    #[serde(default)]
    pub observed_clock: Option<f64>,
    /// True if the clock is an observed fallback and not a native kill event.
    #[serde(default)]
    pub estimated: bool,
    pub gold: Option<u64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub spells: Vec<DeathSpell>,
    #[serde(default)]
    pub stunned: bool,
    #[serde(default)]
    pub silenced: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeathSpell {
    pub name: String,
    pub level: Option<u64>,
    pub status: DeathSpellStatus,
    /// Positive cooldown observed or projected from the last continuous alive sample.
    pub cooldown_remaining: Option<f64>,
    /// Effective duration observed in the same alive sample, when supplied.
    #[serde(default)]
    pub cooldown_total: Option<f64>,
    #[serde(default)]
    pub cooldown_estimated: bool,
    /// Conservative seconds since the last *observed* positive -> zero cooldown
    /// transition. A spell already ready at the first observation has no age.
    /// Values cover game-clock quantization and the observation interval.
    pub ready_elapsed_min: Option<f64>,
    pub ready_elapsed_max: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeathSpellStatus {
    Ready,
    Cooldown,
    OffCooldown,
    NoCharges,
    NoMana,
    Disabled,
    Passive,
    Unlearned,
    #[default]
    Unknown,
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}

fn unsigned(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

#[derive(Clone, Copy)]
enum Cooldown {
    Positive,
    Zero,
    Unknown,
}

#[derive(Clone, Copy)]
struct SpellHistory {
    level: Option<u64>,
    clock: f64,
    cooldown: Cooldown,
    ended: Option<(f64, f64)>,
    // Most recent real timer observation, never an estimate reused as evidence.
    timer: Option<(f64, f64, Option<f64>)>,
}

/// Cooldown and castability are separate facts: a stunned hero may have
/// three running timers and two fully recovered spells.
fn spell_state(ability: &Value, hero: &Value) -> (DeathSpellStatus, Option<f64>) {
    use DeathSpellStatus::*;
    let state = readiness::state("abilities", ability, hero, None);
    if state == State::Passive {
        return (Passive, None);
    }
    if state == State::Unlearned {
        return (Unlearned, None);
    }
    let charges = unsigned(&ability["charges"]);
    let max_charges = unsigned(&ability["max_charges"]);
    let spare = charges.is_some_and(|n| n > 0) && max_charges.is_some_and(|n| n > 1);
    let no_charges = charges == Some(0) && max_charges.is_some_and(|n| n > 0);
    let cooldown = number(&ability["cooldown"]).filter(|n| *n >= 0.);
    let recharge = number(&ability["charge_cooldown"]).filter(|n| *n > 0.);
    let remaining = if spare {
        None
    } else if no_charges {
        recharge.or(cooldown.filter(|n| *n > 0.))
    } else {
        cooldown.filter(|n| *n > 0.)
    };
    if let Some(n) = remaining {
        return (Cooldown, Some(n));
    }
    if no_charges {
        return (NoCharges, None);
    }
    let mana_missing = ability["mana_can_cast"] == false
        || (ability["can_cast"] == false
            && number(&ability["mana_cost"])
                .zip(number(&hero["mana"]))
                .is_some_and(|(cost, mana)| cost > mana));
    if mana_missing {
        return (NoMana, None);
    }
    if ability["can_cast"] == true {
        return (Ready, None);
    }
    if cooldown == Some(0.) || spare {
        return (OffCooldown, None);
    }
    match state {
        State::Ready => (Ready, None),
        State::Cooldown(n) if n.is_finite() && n > 0. => (Cooldown, Some(n)),
        State::NoCharges => (NoCharges, None),
        State::Unknown | State::Dead => (Unknown, None),
        _ => (Disabled, None),
    }
}

fn previous_timer(
    timer: Option<(f64, f64, Option<f64>)>,
    clock: f64,
) -> Option<(DeathSpellStatus, Option<f64>, Option<f64>)> {
    let (observed, remaining, total) = timer?;
    let elapsed = clock - observed;
    if !(0. ..=GAP_SECONDS).contains(&elapsed) || remaining <= 0. {
        return None;
    }
    let remaining = (remaining - elapsed).max(0.);
    Some(if remaining > 0. {
        (DeathSpellStatus::Cooldown, Some(remaining), total)
    } else {
        (DeathSpellStatus::OffCooldown, None, total)
    })
}
fn cooldown_observation(
    ability: &Value,
    status: DeathSpellStatus,
    remaining: Option<f64>,
) -> Cooldown {
    if matches!(
        status,
        DeathSpellStatus::Passive | DeathSpellStatus::Unlearned
    ) {
        return Cooldown::Unknown;
    }
    // An active spell with spare charges can be cast during recharge. The
    // charge timer is not an ordinary availability cooldown.
    if unsigned(&ability["charges"]).is_some_and(|n| n > 0)
        && unsigned(&ability["max_charges"]).is_some_and(|n| n > 1)
    {
        return Cooldown::Unknown;
    }
    if remaining.is_some() {
        return Cooldown::Positive;
    }
    if number(&ability["cooldown"]) == Some(0.)
        && !(unsigned(&ability["charges"]) == Some(0)
            && unsigned(&ability["max_charges"]).is_some_and(|n| n > 0))
    {
        return Cooldown::Zero;
    }
    Cooldown::Unknown
}

type SpellKey = (u32, String);

fn observe_spells(
    raw: &Value,
    clock: f64,
    history: &mut BTreeMap<SpellKey, SpellHistory>,
) -> Vec<DeathSpell> {
    // The full abilities section can be absent on a sparse heartbeat. Keep
    // same-life, same-session evidence only while its real observation is fresh.
    if raw["abilities"].as_object().is_none_or(|a| a.is_empty()) {
        history.retain(|_, old| (0. ..=GAP_SECONDS).contains(&(clock - old.clock)));
        return history
            .iter()
            .map(|((_, name), old)| {
                let projected = previous_timer(old.timer, clock);
                let (status, remaining, total) = projected.unwrap_or_else(|| {
                    if matches!(old.cooldown, Cooldown::Zero) {
                        (
                            DeathSpellStatus::OffCooldown,
                            None,
                            old.timer.and_then(|t| t.2),
                        )
                    } else {
                        (DeathSpellStatus::Unknown, None, None)
                    }
                });
                DeathSpell {
                    name: name.clone(),
                    level: old.level,
                    status,
                    cooldown_remaining: remaining,
                    cooldown_total: total,
                    cooldown_estimated: true,
                    ..Default::default()
                }
            })
            .take(MAX_SPELLS)
            .collect();
    }
    let mut next = BTreeMap::new();
    let mut slots: Vec<_> = raw["abilities"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, ability)| {
            let slot = key.strip_prefix("ability")?.parse::<u32>().ok()?;
            spell_timing::visible_ability(ability).then_some((slot, ability))
        })
        .collect();
    slots.sort_unstable_by_key(|(slot, _)| *slot);
    slots.truncate(MAX_SPELLS);
    let mut spells = Vec::with_capacity(slots.len());
    for (slot, ability) in slots {
        let Some(name) = ability["name"].as_str() else {
            continue;
        };
        let level = unsigned(&ability["level"]);
        let (mut status, mut remaining) = spell_state(ability, &raw["hero"]);
        let observed = cooldown_observation(ability, status, remaining);
        let key = (slot, name.to_owned());
        let old = history.get(&key).filter(|old| old.level == level);
        let mut total = number(&ability["max_cooldown"])
            .filter(|n| *n > 0. && remaining.is_none_or(|value| *n >= value));
        let timer = match observed {
            Cooldown::Positive => remaining.map(|n| (clock, n, total)),
            Cooldown::Zero => Some((clock, 0., total)),
            Cooldown::Unknown => old.and_then(|o| o.timer),
        };
        let mut estimated = false;
        if matches!(observed, Cooldown::Unknown)
            && matches!(
                status,
                DeathSpellStatus::Unknown | DeathSpellStatus::Disabled | DeathSpellStatus::NoMana
            )
            && let Some((projected, seconds, duration)) = previous_timer(timer, clock)
        {
            status = projected;
            remaining = seconds;
            total = total.or(duration);
            estimated = true;
        }
        let ended = old.and_then(|old| match (old.cooldown, observed) {
            (Cooldown::Positive, Cooldown::Zero) => Some((old.clock, clock)),
            (Cooldown::Zero, Cooldown::Zero) => old.ended,
            _ => None,
        });
        // GSI clocks can be quantized to seconds. Widen both sides by one
        // second and round outward; never report sub-second launch precision.
        let age = matches!(
            status,
            DeathSpellStatus::Ready | DeathSpellStatus::OffCooldown
        )
        .then_some(ended)
        .flatten()
        .map(|(positive, zero)| {
            (
                (clock - zero - 1.).floor().max(0.),
                (clock - positive + 1.).ceil().max(0.),
            )
        });
        spells.push(DeathSpell {
            name: name.to_owned(),
            level,
            status,
            cooldown_remaining: remaining,
            cooldown_total: total.filter(|n| *n > 0. && remaining.is_none_or(|value| *n >= value)),
            cooldown_estimated: estimated,
            ready_elapsed_min: age.map(|(min, _)| min),
            ready_elapsed_max: age.map(|(_, max)| max),
        });
        next.insert(
            key,
            SpellHistory {
                level,
                clock,
                cooldown: observed,
                ended,
                timer,
            },
        );
    }
    // An omitted/replaced ability loses its old cooldown-age evidence.
    *history = next;
    spells
}

struct Frame {
    session: i64,
    received: i64,
    clock: f64,
    hero: String,
    alive: bool,
    moment: Option<DeathMoment>,
}

struct Transition {
    first_alive_clock: f64,
    first_dead_clock: f64,
    moment: DeathMoment,
}

#[derive(Default)]
pub struct Scan {
    previous: Option<Frame>,
    history: BTreeMap<SpellKey, SpellHistory>,
    transitions: Vec<Transition>,
}

fn game_observation(raw: &Value) -> Option<(&str, bool)> {
    let hero = &raw["hero"];
    let name = hero["name"].as_str().filter(|s| !s.is_empty())?;
    if hero["level"].as_u64() == Some(0) {
        return None;
    }
    if raw["map"]["game_state"].as_str().is_some_and(|state| {
        !matches!(
            state,
            "DOTA_GAMERULES_STATE_PRE_GAME" | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"
        )
    }) {
        return None;
    }
    Some((name, hero["alive"].as_bool()?))
}

impl Scan {
    pub fn break_continuity(&mut self) {
        self.history.clear();
        self.previous = None;
    }

    pub fn observe(&mut self, session: i64, received: i64, clock: Option<f64>, raw: &Value) {
        let Some(clock) = clock.filter(|n| n.is_finite()) else {
            self.break_continuity();
            return;
        };
        let Some((name, alive)) = game_observation(raw) else {
            self.break_continuity();
            return;
        };
        let adjacent = self.previous.as_ref().is_some_and(|previous| {
            previous.session == session
                && previous.hero == name
                && (0. ..=GAP_SECONDS).contains(&(clock - previous.clock))
                && (0..=(GAP_SECONDS * 1000.) as i64)
                    .contains(&received.saturating_sub(previous.received))
        });
        if !adjacent {
            self.break_continuity();
        }
        let moment = if alive {
            Some(DeathMoment {
                clock,
                observed_clock: Some(clock),
                gold: unsigned(&raw["player"]["gold"]),
                x: number(&raw["hero"]["xpos"]),
                y: number(&raw["hero"]["ypos"]),
                spells: observe_spells(raw, clock, &mut self.history),
                stunned: raw["hero"]["stunned"] == true || raw["hero"]["hexed"] == true,
                silenced: raw["hero"]["silenced"] == true,
                ..Default::default()
            })
        } else {
            self.history.clear();
            if let Some(previous) = self.previous.as_mut().filter(|p| p.alive)
                && let Some(mut evidence) = previous.moment.take()
            {
                evidence.clock = clock;
                evidence.estimated = true;
                if self.transitions.len() == MAX_DEATHS {
                    self.transitions.remove(0);
                }
                self.transitions.push(Transition {
                    first_alive_clock: previous.clock,
                    first_dead_clock: clock,
                    moment: evidence,
                });
            }
            None
        };
        self.previous = Some(Frame {
            session,
            received,
            clock,
            hero: name.to_owned(),
            alive,
            moment,
        });
    }

    pub fn result(&self, times: Vec<f64>) -> DeathAnalytics {
        let mut used = vec![false; self.transitions.len()];
        let mut deaths = Vec::with_capacity(times.len() + self.transitions.len());
        for clock in times.iter().copied() {
            let mut eligible = self
                .transitions
                .iter()
                .enumerate()
                .filter(|(i, transition)| {
                    !used[*i] && clock >= transition.first_alive_clock
                    // Integer game_clock is reported at one-second resolution.
                    && clock <= transition.first_dead_clock + 1.
                });
            let first = eligible.next();
            let evidence =
                if let Some((i, transition)) = first.filter(|_| eligible.next().is_none()) {
                    used[i] = true;
                    Some(transition.moment.clone())
                } else {
                    None
                };
            let mut moment = evidence.unwrap_or_default();
            moment.clock = clock;
            moment.estimated = false;
            project_to_death(&mut moment);
            deaths.push(moment);
        }
        for (i, transition) in self.transitions.iter().enumerate() {
            // Avoid a second guessed marker when a native timestamp already
            // covers this transition but association was ambiguous.
            let nearby_native = times.iter().any(|clock| {
                *clock >= transition.first_alive_clock - 1.
                    && *clock <= transition.first_dead_clock + 1.
            });
            if !used[i] && !nearby_native {
                let mut moment = transition.moment.clone();
                project_to_death(&mut moment);
                deaths.push(moment);
            }
        }
        deaths.sort_by(|a, b| a.clock.total_cmp(&b.clock));
        if deaths.len() > MAX_DEATHS {
            deaths.drain(..deaths.len() - MAX_DEATHS);
        }
        DeathAnalytics { deaths }
    }
}

fn project_to_death(moment: &mut DeathMoment) {
    let Some(observed) = moment.observed_clock else {
        return;
    };
    let elapsed = moment.clock - observed;
    if !(1. ..=GAP_SECONDS).contains(&elapsed) {
        return;
    }
    for spell in &mut moment.spells {
        if spell.status != DeathSpellStatus::Cooldown {
            continue;
        }
        if let Some(remaining) = spell.cooldown_remaining {
            let remaining = (remaining - elapsed).max(0.);
            spell.cooldown_estimated = true;
            if remaining > 0. {
                spell.cooldown_remaining = Some(remaining);
            } else {
                spell.cooldown_remaining = None;
                spell.status = DeathSpellStatus::OffCooldown;
            }
        }
    }
}
