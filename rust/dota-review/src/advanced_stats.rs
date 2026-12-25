//! Additional replay analytics: exact event aggregation and bounded time series.
use crate::offline_stats::{CombatEvent, EventKind, PlayerStats};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedStats {
    pub progress: Vec<Progress>,
    pub lane_seconds: [[u32; 4]; 10],
    pub lane_known: bool,
    pub kills: [[u32; 10]; 10],
    pub damage: [[u64; 10]; 10],
    pub damage_sources: [BTreeMap<String, DamageSource>; 10],
    pub received_sources: [BTreeMap<String, u64>; 10],
    pub allied_healing: [u64; 10],
    pub self_healing: [u64; 10],
    pub deaths: Vec<Death>,
    pub dead_seconds: [u32; 10],
    pub streak: [u32; 10],
    pub multi: [u32; 10],
    pub biggest_hit: [Option<Hit>; 10],
    pub income: [BTreeMap<String, u64>; 10],
    pub experience: [BTreeMap<String, u64>; 10],
    pub unit_kills: [BTreeMap<String, u64>; 10],
    pub objective_damage: [BTreeMap<String, u64>; 10],
    pub purchases: [Vec<TimedIcon>; 10],
    pub upgrades: [Vec<TimedIcon>; 10],
    pub fights: Vec<Fight>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub clock: f64,
    pub players: [ProgressPlayer; 10],
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressPlayer {
    pub position: Option<[f64; 2]>,
    pub level: Option<u64>,
    pub net: Option<u64>,
    pub gold: Option<u64>,
    pub xp: Option<u64>,
    pub lh: Option<u64>,
    pub dn: Option<u64>,
    pub k: Option<u64>,
    pub d: Option<u64>,
    pub a: Option<u64>,
    pub damage: u64,
    pub healing: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DamageSource {
    pub total: u64,
    pub hits: u64,
    pub targets: [u64; 10],
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Death {
    pub clock: f64,
    pub victim: u8,
    pub killer: Option<u8>,
    pub x: Option<f64>,
    pub y: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub clock: f64,
    pub target: u8,
    pub value: u64,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedIcon {
    pub clock: f64,
    pub name: String,
    pub level: Option<u64>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fight {
    pub start: f64,
    pub end: f64,
    pub deaths: [u32; 10],
    pub damage: [u64; 10],
    pub healing: [u64; 10],
    pub casts: [BTreeMap<String, u64>; 10],
    pub items: [BTreeMap<String, u64>; 10],
    pub gold: [Option<i64>; 10],
    pub xp: [Option<i64>; 10],
    pub positions: [Option<[f64; 2]>; 10],
}
#[derive(Clone)]
struct FightEvent {
    clock: f64,
    kind: EventKind,
    source: Option<usize>,
    target: Option<usize>,
    amount: u64,
    name: Option<String>,
    position: Option<[f64; 2]>,
}
#[derive(Default)]
pub struct Collector {
    pub stats: AdvancedStats,
    map_version: Option<Value>,
    previous_clock: Option<f64>,
    pos: [Option<[f64; 2]>; 10],
    alive: [Option<bool>; 10],
    levels: [BTreeMap<String, u64>; 10],
    current_streak: [u32; 10],
    last_kill: [Option<f64>; 10],
    current_multi: [u32; 10],
    events: Vec<FightEvent>,
    bucket: Option<i64>,
    last_sample: Option<Progress>,
}
fn inc(m: &mut BTreeMap<String, u64>, key: &str, v: u64) {
    if key.len() <= 150 && (m.len() < 256 || m.contains_key(key)) {
        let n = m.entry(key.to_owned()).or_default();
        *n = n.saturating_add(v)
    }
}
fn unsigned(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
impl Collector {
    pub fn set_map_version(&mut self, version: Option<&Value>) {
        self.map_version = version.cloned();
    }
    pub fn frame(&mut self, clock: f64, raw: &Value, players: &[PlayerStats; 10]) {
        let dt = self
            .previous_clock
            .map(|v| clock - v)
            .filter(|v| *v > 0. && *v <= 3.)
            .unwrap_or(0.);
        let version = self
            .map_version
            .as_ref()
            .map(|v| json!({"dk2b_game_version":v}));
        let calibrated = version
            .as_ref()
            .and_then(crate::lanes::verified_742a_build)
            .is_some();
        self.stats.lane_known |= calibrated;
        let mut sample = Progress {
            clock,
            ..Default::default()
        };
        for i in 0..10 {
            let t = format!("team{}", i / 5 + 2);
            let p = format!("player{}", i % 5);
            let h = &raw["hero"][&t][&p];
            let player = &raw["player"][&t][&p];
            if players[i].hero.is_none() {
                continue;
            }
            let position = h["xpos"]
                .as_f64()
                .zip(h["ypos"].as_f64())
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .map(|(x, y)| [x, y]);
            let alive = h["alive"].as_bool();
            if clock >= 0. && self.alive[i] == Some(false) && alive == Some(false) {
                self.stats.dead_seconds[i] += dt.round() as u32;
            }
            if clock > 0.
                && clock <= 600.
                && calibrated
                && alive == Some(true)
                && self.alive[i] == Some(true)
            {
                if let Some([x, y]) = position {
                    let lane = match crate::lanes::calibrated_lane((x, y)) {
                        Some("top") => 0,
                        Some("mid") => 1,
                        Some("bot") => 2,
                        _ => 3,
                    };
                    self.stats.lane_seconds[i][lane] += dt.round() as u32;
                }
            }
            self.pos[i] = position;
            self.alive[i] = alive;
            let n = |k: &str| unsigned(&player[k]);
            sample.players[i] = ProgressPlayer {
                position,
                level: unsigned(&h["level"]),
                net: n("net_worth"),
                gold: n("total_gold"),
                xp: n("total_xp"),
                lh: n("last_hits"),
                dn: n("denies"),
                k: n("kills"),
                d: n("deaths"),
                a: n("assists"),
                damage: players[i].hero_damage,
                healing: self.stats.allied_healing[i],
            };
            for ab in h["dk2b_abilities"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
            {
                let Some(name) = ab["name"]
                    .as_str()
                    .filter(|n| !n.is_empty() && n.len() < 150)
                else {
                    continue;
                };
                let Some(level) = unsigned(&ab["level"]) else {
                    continue;
                };
                let prev = self.levels[i].entry(name.to_owned()).or_insert(0);
                if level > *prev && level <= 30 && self.stats.upgrades[i].len() < 128 {
                    self.stats.upgrades[i].push(TimedIcon {
                        clock,
                        name: name.to_owned(),
                        level: Some(level),
                    });
                }
                *prev = (*prev).max(level);
            }
        }
        self.previous_clock = Some(clock);
        // First complete snapshot at/after each 5-second boundary, retaining exact 10:00.
        let bucket = (clock / 5.).floor() as i64;
        if self.bucket != Some(bucket) {
            self.bucket = Some(bucket);
            self.stats.progress.push(sample.clone());
        }
        self.last_sample = Some(sample);
    }
    pub fn event(
        &mut self,
        clock: f64,
        e: &CombatEvent<'_>,
        source: Option<usize>,
        target: Option<usize>,
    ) {
        let n = e
            .amount
            .filter(|v| v.is_finite() && *v >= 0. && *v < 10_000_000.)
            .map(|v| v as u64)
            .unwrap_or(0);
        let name = e
            .name
            .filter(|n| !n.is_empty() && n.len() <= 150)
            .unwrap_or("attack");
        let enemy = source.zip(target).filter(|(s, t)| s / 5 != t / 5);
        match e.kind {
            EventKind::HeroDamage => {
                if let Some((s, t)) = enemy {
                    self.stats.damage[s][t] += n;
                    let m = &mut self.stats.damage_sources[s];
                    if m.len() < 256 || m.contains_key(name) {
                        let a = m.entry(name.to_owned()).or_default();
                        a.total += n;
                        a.hits += 1;
                        a.targets[t] += n;
                    }
                    inc(&mut self.stats.received_sources[t], name, n);
                    if self.stats.biggest_hit[s]
                        .as_ref()
                        .is_none_or(|h| h.value < n)
                    {
                        self.stats.biggest_hit[s] = Some(Hit {
                            clock,
                            target: t as u8,
                            value: n,
                            name: name.to_owned(),
                        });
                    }
                }
            }
            EventKind::HeroHealing => {
                if let Some((s, t)) = source.zip(target).filter(|(s, t)| s / 5 == t / 5) {
                    if s == t {
                        self.stats.self_healing[s] += n;
                    } else {
                        self.stats.allied_healing[s] += n;
                    }
                }
            }
            EventKind::HeroDeath => {
                if let Some(t) = target {
                    let killer = source.filter(|s| s / 5 != t / 5);
                    let [x, y] = self.pos[t]
                        .map(|[x, y]| [Some(x), Some(y)])
                        .unwrap_or([None, None]);
                    if self.stats.deaths.len() < 2048 {
                        self.stats.deaths.push(Death {
                            clock,
                            victim: t as u8,
                            killer: killer.map(|i| i as u8),
                            x,
                            y,
                        });
                    }
                    self.current_streak[t] = 0;
                    self.current_multi[t] = 0;
                    self.last_kill[t] = None;
                    if let Some(s) = killer {
                        self.stats.kills[s][t] += 1;
                        self.current_streak[s] += 1;
                        self.stats.streak[s] = self.stats.streak[s].max(self.current_streak[s]);
                        self.current_multi[s] =
                            if self.last_kill[s].is_some_and(|last| clock - last <= 18.) {
                                self.current_multi[s] + 1
                            } else {
                                1
                            };
                        self.stats.multi[s] = self.stats.multi[s].max(self.current_multi[s]);
                        self.last_kill[s] = Some(clock);
                    }
                }
            }
            EventKind::BuildingDamage => {
                if let Some(s) = source {
                    if let Some(t) = e.target {
                        inc(&mut self.stats.objective_damage[s], t, n);
                    }
                }
            }
            EventKind::UnitDeath => {
                if let Some(s) = source {
                    if let Some(t) = e.target {
                        let kind = if t.starts_with("npc_dota_creep_") {
                            "Lane creeps"
                        } else if t.starts_with("npc_dota_neutral_") {
                            "Neutral creeps"
                        } else if t.contains("courier") {
                            "Couriers"
                        } else if t.contains("ward") {
                            "Wards"
                        } else if t.contains("tower") {
                            "Towers"
                        } else if t.contains("roshan") {
                            "Roshan"
                        } else {
                            "Other units"
                        };
                        inc(&mut self.stats.unit_kills[s], kind, 1);
                    }
                }
            }
            EventKind::GoldGain => {
                if let Some(s) = target.or(source) {
                    if n > 0 {
                        let reason = match e.damage_type {
                            Some(10) => "Passive gold",
                            Some(11) => "Buildings",
                            Some(12) => "Hero kills",
                            Some(13) => "Lane creeps",
                            Some(14) => "Neutral creeps",
                            Some(15) => "Roshan",
                            Some(16 | 21) => "Couriers",
                            Some(17) => "Bounty runes",
                            Some(18) => "Shared gold",
                            Some(19) => "Abilities",
                            Some(20) => "Wards",
                            _ => "Other income",
                        };
                        inc(&mut self.stats.income[s], reason, n);
                    }
                }
            }
            EventKind::XpGain => {
                if let Some(s) = target.or(source) {
                    if n > 0 {
                        let reason = match e.damage_type {
                            Some(1) => "Hero kills",
                            Some(2) => "Creeps",
                            Some(3) => "Roshan",
                            Some(4 | 5) => "XP objectives",
                            _ => "Other XP",
                        };
                        inc(&mut self.stats.experience[s], reason, n);
                    }
                }
            }
            EventKind::Purchase => {
                if let Some(s) = target.or(source) {
                    if e.name.is_some() && self.stats.purchases[s].len() < 2048 {
                        self.stats.purchases[s].push(TimedIcon {
                            clock,
                            name: name.to_owned(),
                            level: None,
                        });
                    }
                }
            }
            _ => {}
        }
        if self.events.len() < 250_000
            && matches!(
                e.kind,
                EventKind::HeroDamage
                    | EventKind::HeroHealing
                    | EventKind::HeroDeath
                    | EventKind::AbilityCast
                    | EventKind::ItemUse
            )
        {
            if source.is_some() || target.is_some() {
                self.events.push(FightEvent {
                    clock,
                    kind: e.kind,
                    source,
                    target,
                    amount: n,
                    name: e.name.map(str::to_owned),
                    position: target
                        .and_then(|t| self.pos[t])
                        .or_else(|| source.and_then(|s| self.pos[s])),
                });
            }
        }
    }
    pub fn finish(mut self) -> AdvancedStats {
        if let Some(last) = self.last_sample.take().filter(|last| {
            self.stats
                .progress
                .last()
                .is_none_or(|old| last.clock > old.clock)
        }) {
            self.stats.progress.push(last);
        }
        // Death clusters: adjacent deaths within 16 seconds and 2400 map units. Exact metrics for each resulting interval; not a claim that every nearby action belonged to it.
        self.events.sort_by(|a, b| a.clock.total_cmp(&b.clock));
        self.stats
            .deaths
            .sort_by(|a, b| a.clock.total_cmp(&b.clock));
        let ds = &self.stats.deaths;
        let mut i = 0;
        while i < ds.len() {
            let mut j = i + 1;
            while j < ds.len()
                && ds[j].clock - ds[j - 1].clock <= 16.
                && ds[j].clock - ds[i].clock <= 75.
                && match (ds[j].x.zip(ds[j].y), ds[j - 1].x.zip(ds[j - 1].y)) {
                    (Some((x, y)), Some((a, b))) => (x - a).hypot(y - b) < 2400.,
                    _ => false,
                }
            {
                j += 1;
            }
            if j - i >= 2 {
                let start = (ds[i].clock - 8.).max(0.);
                let end = (ds[j - 1].clock + 5.).min(
                    self.stats
                        .progress
                        .last()
                        .map(|p| p.clock)
                        .unwrap_or(21600.),
                );
                let mut f = Fight {
                    start,
                    end,
                    ..Default::default()
                };
                let first = self.events.partition_point(|e| e.clock < start);
                let last = self.events.partition_point(|e| e.clock <= end);
                let center = ds[i].x.zip(ds[i].y);
                for e in &self.events[first..last] {
                    if let (Some((cx, cy)), Some([x, y])) = (center, e.position) {
                        if (cx - x).hypot(cy - y) > 3500. {
                            continue;
                        }
                    }
                    match e.kind {
                        EventKind::HeroDeath => {
                            if let Some(t) = e.target {
                                f.deaths[t] += 1;
                                f.positions[t] = e.position;
                            }
                        }
                        EventKind::HeroDamage => {
                            if let Some((s, _)) =
                                e.source.zip(e.target).filter(|(s, t)| s / 5 != t / 5)
                            {
                                f.damage[s] += e.amount;
                            }
                        }
                        EventKind::HeroHealing => {
                            if let Some((s, t)) = e
                                .source
                                .zip(e.target)
                                .filter(|(s, t)| s / 5 == t / 5 && s != t)
                            {
                                let _ = t;
                                f.healing[s] += e.amount;
                            }
                        }
                        EventKind::AbilityCast => {
                            if let Some(s) = e.source {
                                if let Some(n) = &e.name {
                                    inc(&mut f.casts[s], n, 1);
                                }
                            }
                        }
                        EventKind::ItemUse => {
                            if let Some(s) = e.source {
                                if let Some(n) = &e.name {
                                    inc(&mut f.items[s], n, 1);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let before = self.stats.progress.iter().rev().find(|p| p.clock <= start);
                let after = self.stats.progress.iter().find(|p| p.clock >= end);
                if let Some((a, b)) = before.zip(after) {
                    for s in 0..10 {
                        if f.positions[s].is_none() {
                            f.positions[s] = a.players[s].position;
                        }
                        f.gold[s] = a.players[s]
                            .net
                            .zip(b.players[s].net)
                            .map(|(x, y)| y as i64 - x as i64);
                        f.xp[s] = a.players[s]
                            .xp
                            .zip(b.players[s].xp)
                            .map(|(x, y)| y as i64 - x as i64);
                    }
                }
                self.stats.fights.push(f);
            }
            i = j;
        }
        self.stats
    }
}
impl AdvancedStats {
    pub fn at(&self, clock: f64) -> Option<&Progress> {
        let i = self.progress.partition_point(|p| p.clock <= clock);
        i.checked_sub(1).and_then(|i| self.progress.get(i))
    }
}
