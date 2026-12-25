//! Read-only, incremental death evidence from the retained local GSI packets.
//! Packet IDs, not clock buckets, preserve ordering when multiple packets have
//! the same reported game second. Values come from the last confirmed alive
//! observation, never the dead packet (gold, position and castability can change).
use crate::readiness::{self, State, spell_timing};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

// Same continuity budget as the tavern interval index: heartbeat is 10 s.
const GAP_SECONDS: f64 = 15.0;
const MAX_DEATHS: usize = 2048;
const MAX_MATCHES: usize = 4;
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
struct Scan {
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
    fn break_continuity(&mut self) {
        self.history.clear();
        self.previous = None;
    }

    fn observe(&mut self, session: i64, received: i64, clock: Option<f64>, raw: &Value) {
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

    fn result(&self, times: Vec<f64>) -> DeathAnalytics {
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

struct CachedMatch {
    match_id: i64,
    first: i64,
    last: Option<i64>,
    scan: Scan,
}

/// Recently viewed matches retain only their latest alive state and bounded
/// transition evidence. Appended packets are scanned once, including
/// same-game-second packets. Retention invalidates deleted packet prefixes.
#[derive(Default)]
pub(crate) struct DeathCache {
    cached: VecDeque<CachedMatch>,
}

impl DeathCache {
    pub(crate) fn get(&mut self, db: &Connection, id: i64) -> Result<DeathAnalytics> {
        // Retention may have removed other recently viewed matches while the
        // current game continued. Four indexed probes bound eviction cost.
        let mut exists = db.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM gsi_packets WHERE match_id=?1 AND id=?2)",
        )?;
        let mut index = 0;
        while index < self.cached.len() {
            let cached = &self.cached[index];
            if cached.match_id != id
                && !exists.query_row(params![cached.match_id, cached.first], |r| {
                    r.get::<_, bool>(0)
                })?
            {
                self.cached.remove(index);
            } else {
                index += 1;
            }
        }
        let bounds: (Option<i64>, Option<i64>) = db.query_row(
            "SELECT (SELECT id FROM gsi_packets WHERE match_id=?1 ORDER BY id LIMIT 1),
                    (SELECT id FROM gsi_packets WHERE match_id=?1 ORDER BY id DESC LIMIT 1)",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let existing = self
            .cached
            .iter()
            .position(|cache| cache.match_id == id)
            .and_then(|i| self.cached.remove(i));
        let Some((first, last)) = bounds.0.zip(bounds.1) else {
            return Ok(DeathAnalytics::default());
        };
        let cache = existing
            .filter(|cache| cache.first == first && cache.last.is_none_or(|p| p <= last))
            .unwrap_or_else(|| CachedMatch {
                match_id: id,
                first,
                last: None,
                scan: Scan::default(),
            });
        self.cached.push_front(cache);
        self.cached.truncate(MAX_MATCHES);
        let cache = self.cached.front_mut().unwrap();
        if cache.last != Some(last) {
            // Only relevant local GSI fields are deserialized in Rust. SQLite
            // performs the projection without retaining entire raw packets.
            let mut query = db.prepare_cached(
                "SELECT id,session_id,received_at,game_clock,
                        CASE WHEN json_valid(raw_json) THEN json_object(
                            'map',json_extract(raw_json,'$.map'),
                            'hero',json_extract(raw_json,'$.hero'),
                            'player',json_extract(raw_json,'$.player'),
                            'abilities',json_extract(raw_json,'$.abilities')) END
                 FROM gsi_packets WHERE match_id=?1 AND id>=?2 AND id<=?3 ORDER BY id",
            )?;
            let from = cache.last.map_or(cache.first, |p| p.saturating_add(1));
            let mut rows = query.query(params![id, from, last])?;
            while let Some(row) = rows.next()? {
                let packet_id = row.get(0)?;
                let session = row.get(1)?;
                let received = row.get(2)?;
                let clock = row.get(3)?;
                let raw: Option<String> = row.get(4)?;
                match raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
                    Some(raw) => cache.scan.observe(session, received, clock, &raw),
                    None => cache.scan.break_continuity(),
                }
                cache.last = Some(packet_id);
            }
        }
        // Native kill events may be indexed after the snapshots they describe.
        // Re-read the cheap, bounded local-event index so late timestamps
        // replace provisional markers without rescanning raw packets.
        let mut query = db.prepare_cached(
            "SELECT DISTINCT game_clock FROM match_kill_events WHERE match_id=?1 AND game_clock IS NOT NULL
             AND victim_slot=(SELECT CASE WHEN count(*)=1 THEN min(slot) END FROM match_scoreboard_slots WHERE match_id=?1)
             ORDER BY game_clock DESC LIMIT ?2",
        )?;
        let mut times = query
            .query_map(params![id, MAX_DEATHS as i64], |r| r.get::<_, f64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        times.retain(|clock| clock.is_finite());
        times.reverse();
        Ok(cache.scan.result(times))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn archive() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE gsi_packets(id INTEGER PRIMARY KEY,match_id INTEGER,session_id INTEGER,received_at INTEGER,game_clock REAL,raw_json TEXT);
             CREATE INDEX packets_by_match ON gsi_packets(match_id,id);
             CREATE TABLE match_kill_events(match_id INTEGER,game_clock REAL,victim_slot INTEGER);
             CREATE TABLE match_scoreboard_slots(match_id INTEGER,slot INTEGER);
             INSERT INTO match_scoreboard_slots VALUES(1,0),(2,0);"
        ).unwrap();
        db
    }

    fn packet(alive: bool, cd: f64, gold: u64) -> Value {
        json!({
            "hero":{"name":"npc_dota_hero_axe","level":10,"alive":alive,"mana":80,"xpos":-123,"ypos":456},
            "player":{"gold":gold},
            "abilities":{
                "ability0":{"name":"axe_berserkers_call","level":4,"cooldown":cd,"can_cast":cd==0.},
                "ability1":{"name":"axe_battle_hunger","level":3,"cooldown":0,"can_cast":false,"mana_can_cast":false},
                "ability2":{"name":"axe_counter_helix","level":2,"cooldown":0,"passive":true,"can_cast":false},
                "ability3":{"name":"axe_culling_blade","level":1,"cooldown":12,"can_cast":false}
            }
        })
    }

    fn add(db: &Connection, match_id: i64, session: i64, ms: i64, time: f64, raw: Value) {
        db.execute(
            "INSERT INTO gsi_packets(match_id,session_id,received_at,game_clock,raw_json) VALUES(?1,?2,?3,?4,?5)",
            params![match_id, session, ms, time, serde_json::to_string(&raw).unwrap()],
        ).unwrap();
    }

    #[test]
    fn stunned_packet_keeps_recorded_cooldowns_and_zero_timers() {
        let db = archive();
        let mut alive = packet(true, 2., 2228);
        alive["hero"]["stunned"] = json!(true);
        alive["abilities"]["ability1"] =
            json!({"name":"axe_battle_hunger","level":4,"cooldown":0,"can_cast":true});
        alive["abilities"]["ability3"]["cooldown"] = json!(71);
        alive["abilities"]["ability3"]["max_cooldown"] = json!(81);
        add(&db, 1, 1, 1000, 1140., alive);
        add(&db, 1, 1, 1500, 1140., packet(false, 0., 2000));
        let result = DeathCache::default().get(&db, 1).unwrap();
        let d = &result.deaths[0];
        assert!(d.stunned);
        assert_eq!(d.spells[0].status, DeathSpellStatus::Cooldown);
        assert_eq!(d.spells[0].cooldown_remaining, Some(2.));
        assert_eq!(d.spells[1].status, DeathSpellStatus::Ready);
        assert_eq!(d.spells[3].cooldown_remaining, Some(71.));
        assert_eq!(d.spells[3].cooldown_total, Some(81.));
        assert!(!d.spells[3].cooldown_estimated);
    }

    #[test]
    fn missing_cooldown_projects_from_earlier_same_life_sample() {
        let db = archive();
        let mut first = packet(true, 10., 100);
        first["abilities"]["ability0"]["max_cooldown"] = json!(16);
        add(&db, 1, 1, 1000, 20., first);
        let mut sparse = packet(true, 0., 100);
        sparse["hero"]["stunned"] = json!(true);
        sparse["abilities"]["ability0"]
            .as_object_mut()
            .unwrap()
            .remove("cooldown");
        sparse["abilities"]["ability0"]["can_cast"] = json!(false);
        add(&db, 1, 1, 3000, 22., sparse);
        let mut heartbeat = packet(true, 0., 100);
        heartbeat.as_object_mut().unwrap().remove("abilities");
        add(&db, 1, 1, 4000, 23., heartbeat);
        add(&db, 1, 1, 5000, 24., packet(false, 0., 80));
        let result = DeathCache::default().get(&db, 1).unwrap();
        let d = &result.deaths[0];
        assert_eq!(d.spells[0].status, DeathSpellStatus::Cooldown);
        assert_eq!(d.spells[0].cooldown_remaining, Some(6.));
        assert_eq!(d.spells[0].cooldown_total, Some(16.));
        assert!(d.spells[0].cooldown_estimated);
    }

    #[test]
    fn native_time_uses_pre_death_values_and_bounded_ready_age() {
        let db = archive();
        add(&db, 1, 1, 1000, 100., packet(true, 6., 1400));
        add(&db, 1, 1, 2000, 101., packet(true, 0., 1500));
        add(&db, 1, 1, 5000, 104., packet(true, 0., 1600));
        let mut last_alive = packet(true, 0., 1700);
        last_alive["abilities"]["ability3"]["cooldown"] = json!(8);
        add(&db, 1, 1, 5500, 104., last_alive);
        add(&db, 1, 1, 5900, 104., packet(false, 0., 1300));
        db.execute("INSERT INTO match_kill_events VALUES(1,104.5,0)", [])
            .unwrap();
        let data = DeathCache::default().get(&db, 1).unwrap();
        assert_eq!(data.deaths.len(), 1);
        let d = &data.deaths[0];
        assert_eq!(d.clock, 104.5);
        assert_eq!(d.observed_clock, Some(104.));
        assert!(!d.estimated);
        assert_eq!((d.gold, d.x, d.y), (Some(1700), Some(-123.), Some(456.)));
        assert_eq!(d.spells[0].status, DeathSpellStatus::Ready);
        assert_eq!(
            (d.spells[0].ready_elapsed_min, d.spells[0].ready_elapsed_max),
            (Some(2.), Some(5.))
        );
        assert_eq!(d.spells[1].status, DeathSpellStatus::NoMana);
        assert_eq!(d.spells[2].status, DeathSpellStatus::Passive);
        assert_eq!(d.spells[3].status, DeathSpellStatus::Cooldown);
        assert_eq!(d.spells[3].cooldown_remaining, Some(8.));
    }

    #[test]
    fn cache_accepts_same_clock_appends_and_remaps_late_native_event() {
        let db = archive();
        let mut cache = DeathCache::default();
        add(&db, 1, 1, 1000, 30., packet(true, 0., 900));
        assert!(cache.get(&db, 1).unwrap().deaths.is_empty());
        add(&db, 1, 1, 1500, 30., packet(false, 0., 700));
        let first = cache.get(&db, 1).unwrap();
        assert_eq!(first.deaths.len(), 1);
        assert!(first.deaths[0].estimated);
        assert_eq!(first.deaths[0].spells[0].ready_elapsed_min, None);
        assert_eq!(first.deaths[0].spells[0].ready_elapsed_max, None);
        add(&db, 1, 1, 1800, 30., packet(false, 0., 700));
        assert_eq!(cache.get(&db, 1).unwrap(), first);
        db.execute("INSERT INTO match_kill_events VALUES(1,30.8,0)", [])
            .unwrap();
        let exact = cache.get(&db, 1).unwrap();
        assert_eq!(exact.deaths.len(), 1);
        assert_eq!(exact.deaths[0].clock, 30.8);
        assert!(!exact.deaths[0].estimated);
        assert_eq!(exact.deaths[0].gold, Some(900));
        assert!(cache.get(&db, 2).unwrap().deaths.is_empty());
        assert_eq!(cache.get(&db, 1).unwrap(), exact);
    }

    #[test]
    fn recent_matches_keep_independent_incremental_scans_and_evict_removed_entries() {
        let db = archive();
        let mut cache = DeathCache::default();
        add(&db, 1, 1, 1000, 10., packet(true, 0., 111));
        add(&db, 1, 1, 2000, 11., packet(false, 0., 11));
        add(&db, 2, 2, 1000, 20., packet(true, 0., 222));
        add(&db, 2, 2, 2000, 21., packet(false, 0., 22));
        let first = cache.get(&db, 1).unwrap();
        let second = cache.get(&db, 2).unwrap();
        assert_eq!(first.deaths[0].gold, Some(111));
        assert_eq!(second.deaths[0].gold, Some(222));
        assert_eq!(cache.cached.len(), 2);
        assert_eq!(cache.cached[0].match_id, 2);
        assert_eq!(cache.cached[1].match_id, 1);
        assert_eq!(cache.get(&db, 1).unwrap(), first);
        assert_eq!(cache.cached[0].match_id, 1);
        assert_eq!(cache.cached[1].last, Some(4));

        // Append to the less recently viewed match, preserving old evidence.
        add(&db, 2, 2, 3000, 22., packet(true, 0., 333));
        add(&db, 2, 2, 4000, 23., packet(false, 0., 33));
        let refreshed = cache.get(&db, 2).unwrap();
        assert_eq!(refreshed.deaths.len(), 2);
        assert_eq!(refreshed.deaths[0], second.deaths[0]);
        assert_eq!(refreshed.deaths[1].gold, Some(333));
        assert_eq!(cache.get(&db, 1).unwrap(), first);
        // Three new matches displace the least recent old match, not the
        // match just touched. No cross-match contamination.
        for id in 3..=5 {
            add(&db, id, id, 5000, 1., packet(true, 0., id as u64));
            assert!(cache.get(&db, id).unwrap().deaths.is_empty());
        }
        assert_eq!(cache.cached.len(), MAX_MATCHES);
        assert!(cache.cached.iter().any(|c| c.match_id == 1));
        assert!(!cache.cached.iter().any(|c| c.match_id == 2));

        db.execute("DELETE FROM gsi_packets WHERE match_id=1", [])
            .unwrap();
        cache.get(&db, 5).unwrap();
        assert!(!cache.cached.iter().any(|c| c.match_id == 1));
        assert!(cache.get(&db, 1).unwrap().deaths.is_empty());
        assert_eq!(cache.cached.len(), 3);
    }

    #[test]
    fn gaps_and_session_changes_never_fabricate_pre_death_states() {
        let db = archive();
        add(&db, 1, 1, 1000, 1., packet(true, 2., 100));
        add(&db, 1, 1, 30000, 30., packet(false, 0., 50));
        db.execute("INSERT INTO match_kill_events VALUES(1,15,0)", [])
            .unwrap();
        add(&db, 1, 1, 31000, 31., packet(true, 0., 100));
        add(&db, 1, 2, 32000, 32., packet(false, 0., 50));
        db.execute("INSERT INTO match_kill_events VALUES(1,32,0)", [])
            .unwrap();
        let data = DeathCache::default().get(&db, 1).unwrap();
        assert_eq!(data.deaths.len(), 2);
        for d in data.deaths {
            assert!(d.observed_clock.is_none() && d.gold.is_none() && d.spells.is_empty());
        }
    }

    #[test]
    fn discontinuous_cooldown_evidence_does_not_produce_ready_age() {
        let db = archive();
        add(&db, 1, 1, 1000, 1., packet(true, 3., 100));
        add(&db, 1, 1, 30000, 2., packet(true, 0., 200)); // long pause / capture gap
        add(&db, 1, 1, 31000, 3., packet(false, 0., 150));
        let data = DeathCache::default().get(&db, 1).unwrap();
        let spell = &data.deaths[0].spells[0];
        assert_eq!(spell.status, DeathSpellStatus::Ready);
        assert_eq!(
            (spell.ready_elapsed_min, spell.ready_elapsed_max),
            (None, None)
        );
    }
}
