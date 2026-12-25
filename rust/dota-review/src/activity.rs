use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const ROUTE_LIMIT: usize = 2048;
const ITEMS_LIMIT: usize = 512;
const PRESENCE_LIMIT: usize = 8192;
pub const CELL_SIZE: f64 = 500.;
// A gap larger than this cannot establish continuous presence.
const MAX_GAP: f64 = 10.0;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ActivityAnalytics {
    pub route: Vec<RoutePoint>,
    pub mobility: Vec<MobilityEvent>,
    pub zones: Vec<ZoneTime>,
    pub zone_history: Vec<ZoneSlice>,
    pub items: Vec<ItemMoment>,
    pub presence: Vec<PresenceCell>,
    pub presence_truncated: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoutePoint {
    pub clock: f64,
    pub x: f64,
    pub y: f64,
    pub alive: bool,
    pub death: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MobilityEvent {
    pub clock: f64,
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub item: String,
    pub ability: bool,
    /// A cooldown increase or charge consumption supports the inference.
    pub evidence: bool,
}
impl MobilityEvent {
    pub fn distance(&self) -> f64 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }
}
#[derive(Clone, Debug)]
struct MobilityItem {
    id: String,
    teleport: bool,
    ability: bool,
    cooldown: Option<f64>,
    charges: Option<f64>,
}
fn mobility_items(raw: &Value) -> Vec<MobilityItem> {
    let mut result = Vec::new();
    let number = |v: &Value| {
        v.as_f64()
            .or_else(|| v.as_str()?.parse().ok())
            .filter(|n: &f64| n.is_finite() && *n >= 0.)
    };
    for (key, value) in raw["items"].as_object().into_iter().flatten() {
        let active = key
            .strip_prefix("slot")
            .and_then(|s| s.parse::<u8>().ok())
            .is_some_and(|n| n < 6)
            || key.starts_with("teleport");
        if !active {
            continue;
        }
        let Some(id) = crate::inventory::item_name(value) else {
            continue;
        };
        let teleport = matches!(id, "tpscroll" | "travel_boots" | "travel_boots_2");
        if teleport
            || matches!(
                id,
                "blink" | "overwhelming_blink" | "swift_blink" | "arcane_blink"
            )
        {
            result.push(MobilityItem {
                id: id.into(),
                teleport,
                ability: false,
                cooldown: number(&value["cooldown"]),
                charges: number(&value["charges"]).or_else(|| number(&value["num_charges"])),
            });
        }
    }
    for value in raw["abilities"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
    {
        let Some(id) = value["name"].as_str() else {
            continue;
        };
        let teleport = id == "furion_teleportation";
        if (teleport || matches!(id, "antimage_blink" | "queenofpain_blink"))
            && value["level"].as_u64().unwrap_or(0) > 0
        {
            result.push(MobilityItem {
                id: id.into(),
                teleport,
                ability: true,
                cooldown: number(&value["cooldown"]),
                charges: number(&value["charges"]),
            });
        }
    }
    result
}
fn infer_mobility(
    p: &Observation,
    now: &Observation,
    before: &[MobilityItem],
    after: &[MobilityItem],
) -> Option<MobilityEvent> {
    if p.alive != Some(true) || now.alive != Some(true) || !continuous(p, now) {
        return None;
    }
    let (a, b) = (p.position?, now.position?);
    let dt = now.clock - p.clock;
    let distance = (b.0 - a.0).hypot(b.1 - a.1);
    // High-speed running, sparse observations, respawn and unknown positions are not teleports.
    if distance < 350. || distance <= 700. * dt.max(0.25) + 180. {
        return None;
    }
    let mut candidates = Vec::new();
    for item in before {
        if !item.teleport && distance > 1600. {
            continue;
        }
        if item.teleport && distance < 1400. {
            continue;
        }
        let updated = after.iter().find(|v| v.id == item.id);
        let cooldown = updated
            .and_then(|v| v.cooldown)
            .zip(item.cooldown)
            .is_some_and(|(a, b)| a > b + 2. && a > if item.teleport { 5. } else { 3.5 });
        let charge = updated
            .and_then(|v| v.charges)
            .zip(item.charges)
            .is_some_and(|(a, b)| a < b)
            || (item.id == "tpscroll" && item.charges == Some(1.) && updated.is_none());
        let evidence = cooldown || charge;
        let available = item.cooldown.is_none_or(|c| c <= 1.);
        // Ownership alone is a weak clue; use only for very tight observation intervals.
        if evidence
            || (available && dt <= 2.0 && distance >= if item.teleport { 2200. } else { 600. })
        {
            candidates.push((item, evidence));
        }
    }
    // Prefer cooldown/charge evidence, then the travel boots for a long jump.
    candidates.sort_by_key(|(item, evidence)| (!*evidence, !item.id.starts_with("travel_boots")));
    let (item, evidence) = candidates.first()?;
    if !*evidence && candidates.len() > 1 && candidates[1].0.teleport != item.teleport {
        return None;
    }
    Some(MobilityEvent {
        clock: now.clock,
        from: [a.0, a.1],
        to: [b.0, b.1],
        item: item.id.clone(),
        ability: item.ability,
        evidence: *evidence,
    })
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ZoneTime {
    pub zone: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ZoneSlice {
    pub zone: String,
    pub until: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ItemMoment {
    pub clock: f64,
    pub item: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PresenceCell {
    pub x: i32,
    pub y: i32,
    pub until: f64,
    pub seconds: f64,
}

#[derive(Clone, Copy)]
struct Observation {
    clock: f64,
    session: i64,
    alive: Option<bool>,
    position: Option<(f64, f64)>,
    zone: &'static str,
}

#[derive(Default)]
pub struct ActivityState {
    pub last_id: i64,
    previous: Option<Observation>,
    previous_mobility: Vec<MobilityItem>,
    items_seen: HashSet<String>,
    inventory_started: bool,
    presence_index: HashMap<(i64, i32, i32), usize>,
    zone_index: HashMap<(i64, &'static str), usize>,
    geometry: crate::lanes::LaneGeometry,
    pub data: ActivityAnalytics,
}

fn durable(id: &str) -> bool {
    !id.starts_with("recipe_")
        && !matches!(
            id,
            "tpscroll"
                | "clarity"
                | "flask"
                | "enchanted_mango"
                | "tango"
                | "tango_single"
                | "faerie_fire"
                | "smoke_of_deceit"
                | "dust"
                | "ward_observer"
                | "ward_sentry"
                | "ward_dispenser"
                | "blood_grenade"
                | "tome_of_knowledge"
                | "aghanims_shard"
        )
}

fn continuous(previous: &Observation, current: &Observation) -> bool {
    previous.session == current.session
        && (0.0..=MAX_GAP).contains(&(current.clock - previous.clock))
}

impl ActivityState {
    pub fn break_continuity(&mut self) {
        self.previous = None;
        self.previous_mobility.clear();
    }
    pub fn observe(&mut self, session: i64, clock: f64, raw: &Value) {
        let position =
            crate::lanes::world_position(raw).filter(|(x, y)| x.is_finite() && y.is_finite());
        let alive = raw["hero"]["alive"].as_bool();
        let now = Observation {
            clock,
            session,
            alive,
            position,
            zone: self
                .geometry
                .activity_lane(raw, position)
                .unwrap_or(if position.is_some() {
                    "unclassified"
                } else {
                    "unknown"
                }),
        };
        let previous = self.previous;
        let prev = previous.as_ref().filter(|p| continuous(p, &now));
        let mobility = mobility_items(raw);
        let jump = prev.and_then(|p| infer_mobility(p, &now, &self.previous_mobility, &mobility));
        let jumped = jump.is_some();
        if let Some(event) = jump {
            self.data.mobility.push(event);
            if self.data.mobility.len() > 1024 {
                self.data.mobility.drain(..256);
            }
        }
        self.previous_mobility = mobility;
        // Attribute intervals bracketed by positive alive observations to
        // sampled endpoints, just like heat density. Unknown positions remain
        // unknown rather than being credited to a lane.
        if let Some(p) = prev
            && p.alive == Some(true)
            && alive == Some(true)
            && clock > p.clock
        {
            let seconds = clock - p.clock;
            self.zone_time(p.zone, clock, seconds / 2.);
            self.zone_time(now.zone, clock, seconds / 2.);
        }
        if let (Some((x, y)), Some(alive)) = (position, alive) {
            let death = !alive && prev.is_some_and(|p| p.alive == Some(true));
            let connected = alive
                && !jumped
                && prev.is_some_and(|p| p.alive == Some(true) && p.position.is_some());
            // Dead packets may report a respawn/base location; show only a
            // location explicitly present on the observed transition to dead.
            if alive || death {
                let point = RoutePoint {
                    clock,
                    x,
                    y,
                    alive,
                    death,
                    connected,
                };
                if self.data.route.last().is_none_or(|p| {
                    p.clock != point.clock || p.x != x || p.y != y || p.alive != alive
                }) {
                    self.data.route.push(point);
                    if self.data.route.len() > ROUTE_LIMIT {
                        self.compact_route();
                    }
                }
            }
        }
        if let Some(p) = prev
            && p.alive == Some(true)
            && alive == Some(true)
            && clock > p.clock
            && let (Some(a), Some(b)) = (p.position, position)
        {
            // Distribute the observed interval between its sampled endpoints,
            // not an invented interpolated route. A completed time bucket is
            // included only once its last observation precedes the cursor.
            let half = (clock - p.clock) / 2.;
            self.presence(a, clock, half);
            self.presence(b, clock, half);
        }
        self.previous = Some(now);
        // Never treat a queue as a purchase. The first inventory observed is
        // a baseline (it may be a resumed match), not an acquisition log.
        if raw["items"].is_object() {
            for item in crate::inventory::owned_items(raw) {
                if !durable(item) || self.items_seen.len() >= ITEMS_LIMIT {
                    continue;
                }
                if self.items_seen.insert(item.to_owned()) && self.inventory_started {
                    self.data.items.push(ItemMoment {
                        clock,
                        item: item.to_owned(),
                    });
                }
            }
            self.inventory_started = true;
        }
    }

    fn zone_time(&mut self, zone: &'static str, clock: f64, seconds: f64) {
        if let Some(entry) = self.data.zones.iter_mut().find(|z| z.zone == zone) {
            entry.seconds += seconds;
        } else {
            self.data.zones.push(ZoneTime {
                zone: zone.into(),
                seconds,
            });
        }
        let bucket = (clock / 15.).floor() as i64;
        if let Some(&i) = self.zone_index.get(&(bucket, zone)) {
            let entry = &mut self.data.zone_history[i];
            entry.seconds += seconds;
            entry.until = entry.until.max(clock);
        } else {
            // Same bounded scale as the heat samples; long recordings still
            // retain the full-match totals separately.
            if self.data.zone_history.len() >= PRESENCE_LIMIT {
                self.data.zone_history.drain(..PRESENCE_LIMIT / 4);
                self.zone_index.clear();
                for (i, slice) in self.data.zone_history.iter().enumerate() {
                    if let Some(key) = ["top", "mid", "bot", "unclassified", "unknown"]
                        .into_iter()
                        .find(|s| *s == slice.zone)
                    {
                        self.zone_index
                            .insert(((slice.until / 15.).floor() as i64, key), i);
                    }
                }
            }
            self.zone_index
                .insert((bucket, zone), self.data.zone_history.len());
            self.data.zone_history.push(ZoneSlice {
                zone: zone.into(),
                until: clock,
                seconds,
            });
        }
    }

    fn presence(&mut self, (x, y): (f64, f64), clock: f64, seconds: f64) {
        let x = (x / CELL_SIZE).floor() as i32;
        let y = (y / CELL_SIZE).floor() as i32;
        let bucket = (clock / 15.).floor() as i64;
        if let Some(index) = self.presence_index.get(&(bucket, x, y)) {
            let cell = &mut self.data.presence[*index];
            cell.seconds += seconds;
            cell.until = cell.until.max(clock);
        } else {
            if self.data.presence.len() >= PRESENCE_LIMIT {
                self.data.presence.drain(..PRESENCE_LIMIT / 4);
                self.data.presence_truncated = true;
                self.presence_index.clear();
                for (i, c) in self.data.presence.iter().enumerate() {
                    self.presence_index
                        .insert(((c.until / 15.).floor() as i64, c.x, c.y), i);
                }
            }
            self.presence_index
                .insert((bucket, x, y), self.data.presence.len());
            self.data.presence.push(PresenceCell {
                x,
                y,
                until: clock,
                seconds,
            });
        }
    }

    pub fn compact_route(&mut self) {
        // Drop every second ordinary sample; retain observed death markers
        // and segment starts where possible. Never bridge an omitted break.
        let old = std::mem::take(&mut self.data.route);
        let last = old.len() - 1;
        let mut connected = true;
        for (i, mut point) in old.into_iter().enumerate() {
            connected &= point.connected;
            let retain = i == 0 || i == last || point.death || i % 2 == 0;
            if retain {
                point.connected = connected;
                self.data.route.push(point);
                connected = true;
            }
        }
        // Bound pathological inputs too (e.g. alternating death samples).
        if self.data.route.len() > ROUTE_LIMIT * 3 / 4 {
            let excess = self.data.route.len() - ROUTE_LIMIT / 2;
            self.data.route.drain(..excess);
            if let Some(p) = self.data.route.first_mut() {
                p.connected = false;
            }
        }
    }
}
