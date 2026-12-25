use anyhow::Result;
pub use dota_review::activity::*;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::VecDeque;
#[derive(Default)]
pub(crate) struct ActivityCache(VecDeque<(i64, ActivityState)>);

impl ActivityCache {
    pub(crate) fn get(&mut self, db: &Connection, id: i64) -> Result<ActivityAnalytics> {
        super::blocks::install_reader(db)?;
        let mut state = self
            .0
            .iter()
            .position(|(key, _)| *key == id)
            .and_then(|index| self.0.remove(index))
            .map(|(_, state)| state)
            .unwrap_or_default();
        let result = get(&mut state, db, id);
        self.0.push_front((id, state));
        self.0.truncate(4);
        result
    }
}

fn get(state: &mut ActivityState, db: &Connection, id: i64) -> Result<ActivityAnalytics> {
    // Indexed head probe: subsequent refreshes read only new packet IDs.
    let head: i64 = db.query_row(
        "SELECT COALESCE(MAX(id),0) FROM gsi_packets WHERE match_id=?1",
        [id],
        |row| row.get(0),
    )?;
    if head < state.last_id {
        *state = ActivityState::default();
    }
    let mut stmt = db.prepare_cached(
        "SELECT id,session_id,game_clock,raw_json FROM gsi_packets_read
             WHERE match_id=?1 AND id>?2 AND id<=?3 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![id, state.last_id, head])?;
    while let Some(row) = rows.next()? {
        let packet_id = row.get(0)?;
        let session = row.get(1)?;
        let clock: Option<f64> = row.get(2)?;
        let raw: String = row.get(3)?;
        if let (Some(clock), Ok(raw)) = (
            clock.filter(|v| v.is_finite()),
            serde_json::from_str::<Value>(&raw),
        ) {
            state.observe(session, clock, &raw);
        } else {
            state.break_continuity();
        }
        state.last_id = packet_id;
    }
    Ok(state.data.clone())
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
