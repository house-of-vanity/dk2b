use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

const ROUTE_LIMIT: usize = 2048;
const ITEMS_LIMIT: usize = 512;
const PRESENCE_LIMIT: usize = 8192;
pub const CELL_SIZE: f64 = 500.;
// A gap larger than this cannot establish continuous presence.
const MAX_GAP: f64 = 10.0;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ActivityAnalytics {
    pub route: Vec<RoutePoint>,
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
pub(crate) struct ActivityCache(VecDeque<(i64, ActivityState)>);

#[derive(Default)]
struct ActivityState {
    last_id: i64,
    previous: Option<Observation>,
    items_seen: HashSet<String>,
    inventory_started: bool,
    presence_index: HashMap<(i64, i32, i32), usize>,
    zone_index: HashMap<(i64, &'static str), usize>,
    geometry: crate::overlay_metrics::LaneGeometry,
    data: ActivityAnalytics,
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

impl ActivityCache {
    pub(crate) fn get(&mut self, db: &Connection, id: i64) -> Result<ActivityAnalytics> {
        let mut state = self
            .0
            .iter()
            .position(|(key, _)| *key == id)
            .and_then(|index| self.0.remove(index))
            .map(|(_, state)| state)
            .unwrap_or_default();
        let result = state.get(db, id);
        self.0.push_front((id, state));
        self.0.truncate(4);
        result
    }
}

impl ActivityState {
    fn get(&mut self, db: &Connection, id: i64) -> Result<ActivityAnalytics> {
        // Indexed head probe: subsequent refreshes read only new packet IDs.
        let head: i64 = db.query_row(
            "SELECT COALESCE(MAX(id),0) FROM gsi_packets WHERE match_id=?1",
            [id],
            |row| row.get(0),
        )?;
        if head < self.last_id {
            *self = Self::default();
        }
        let mut stmt = db.prepare_cached(
            "SELECT id,session_id,game_clock,raw_json FROM gsi_packets
             WHERE match_id=?1 AND id>?2 AND id<=?3 ORDER BY id",
        )?;
        let mut rows = stmt.query(params![id, self.last_id, head])?;
        while let Some(row) = rows.next()? {
            let packet_id = row.get(0)?;
            let session = row.get(1)?;
            let clock: Option<f64> = row.get(2)?;
            let raw: String = row.get(3)?;
            if let (Some(clock), Ok(raw)) = (
                clock.filter(|v| v.is_finite()),
                serde_json::from_str::<Value>(&raw),
            ) {
                self.observe(session, clock, &raw);
            } else {
                self.previous = None;
            }
            self.last_id = packet_id;
        }
        Ok(self.data.clone())
    }

    fn observe(&mut self, session: i64, clock: f64, raw: &Value) {
        let position = crate::overlay_metrics::world_position(raw)
            .filter(|(x, y)| x.is_finite() && y.is_finite());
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
            let connected =
                alive && prev.is_some_and(|p| p.alive == Some(true) && p.position.is_some());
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
            for item in crate::purchase_progress::owned_items(raw) {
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

    fn compact_route(&mut self) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn live_refresh_is_incremental_and_gap_and_initial_inventory_are_not_invented() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE gsi_packets(id INTEGER PRIMARY KEY,match_id INTEGER,session_id INTEGER,game_clock REAL,raw_json TEXT)")?;
        let push = |clock, session, raw: Value| {
            db.execute(
            "INSERT INTO gsi_packets(match_id,session_id,game_clock,raw_json) VALUES(1,?1,?2,?3)",
            params![session,clock,raw.to_string()],
        )
        };
        let mut raw = json!({"hero":{"alive":true,"xpos":0,"ypos":0},"lane":"mid",
           "items":{"slot0":{"name":"item_boots"}}});
        push(0., 1, raw.clone())?;
        push(2., 1, raw.clone())?;
        let mut cache = ActivityCache::default();
        let a = cache.get(&db, 1)?;
        assert_eq!(a.zones[0].seconds, 2.);
        assert!(a.items.is_empty());
        raw["items"]["slot1"] = json!({"name":"item_blink"});
        push(4., 1, raw.clone())?;
        push(100., 1, raw.clone())?;
        let a = cache.get(&db, 1)?;
        assert_eq!(a.zones[0].seconds, 4.);
        assert_eq!(a.items.len(), 1);
        assert_eq!(a.presence.iter().map(|p| p.seconds).sum::<f64>(), 4.);
        assert_eq!(a.items[0].clock, 4.);
        assert!(!a.route.last().unwrap().connected);
        raw["hero"]["alive"] = json!(false);
        push(102., 1, raw.clone())?;
        let a = cache.get(&db, 1)?;
        assert!(a.route.last().unwrap().death);
        assert_eq!(a.zones[0].seconds, 4.);
        assert_eq!(cache.get(&db, 1)?.items.len(), 1);
        assert!(cache.get(&db, 2)?.route.is_empty());
        Ok(())
    }

    #[test]
    fn lane_transitions_credit_the_observed_endpoints_and_keep_cursor_buckets() {
        let mut state = ActivityState::default();
        state.observe(
            1,
            10.,
            &json!({"hero":{"alive":true,"xpos":0,"ypos":0},"lane":"mid"}),
        );
        state.observe(
            1,
            12.,
            &json!({"hero":{"alive":true,"xpos":20,"ypos":20},"lane":"bot"}),
        );
        state.observe(
            1,
            16.,
            &json!({"hero":{"alive":true,"xpos":30,"ypos":30},"lane":"bot"}),
        );
        assert_eq!(
            state
                .data
                .zones
                .iter()
                .find(|z| z.zone == "mid")
                .unwrap()
                .seconds,
            1.
        );
        assert_eq!(
            state
                .data
                .zones
                .iter()
                .find(|z| z.zone == "bot")
                .unwrap()
                .seconds,
            5.
        );
        assert_eq!(
            state
                .data
                .zone_history
                .iter()
                .filter(|z| z.until <= 12.)
                .map(|z| z.seconds)
                .sum::<f64>(),
            2.
        );
    }

    #[test]
    fn compaction_preserves_gap_without_exceeding_bound() {
        let mut cache = ActivityState::default();
        for i in 0..5000 {
            let raw = json!({"hero":{"alive":true,"xpos":i,"ypos":0}});
            cache.observe(if i < 1999 { 1 } else { 2 }, i as f64, &raw);
        }
        assert!(cache.data.route.len() <= ROUTE_LIMIT);
        assert!(
            cache
                .data
                .route
                .iter()
                .any(|p| p.clock >= 1999. && !p.connected)
        );
        assert_eq!(cache.data.route.last().unwrap().clock, 4999.);
    }
}
