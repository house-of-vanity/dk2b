use crate::model::TavernInterval;
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;

// The installed GSI configuration sends a heartbeat every 10 seconds. Allow
// normal jitter, but don't join observations on either side of a capture gap.
const GAP_SECONDS: i64 = 15;

pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS tavern_intervals (
            first_packet INTEGER PRIMARY KEY REFERENCES gsi_packets(id),
            last_packet INTEGER NOT NULL,
            match_id INTEGER NOT NULL REFERENCES matches(id),
            session_id INTEGER NOT NULL REFERENCES capture_sessions(id),
            start_clock REAL NOT NULL, end_clock REAL NOT NULL,
            last_received_ms INTEGER NOT NULL, deaths INTEGER, respawn_seconds REAL,
            UNIQUE(session_id,last_packet)
        );
        CREATE INDEX IF NOT EXISTS tavern_by_match ON tavern_intervals(match_id,start_clock);",
    )?;
    Ok(())
}

pub fn record(
    db: &Connection,
    match_id: i64,
    packet_id: i64,
    session_id: i64,
    received_ms: i64,
    raw: &Value,
) -> Result<()> {
    let hero = &raw["hero"];
    let respawn = hero["respawn_seconds"]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.);
    let dead = match hero["alive"].as_bool() {
        Some(alive) => !alive,
        None => respawn.is_some_and(|v| v > 0.),
    };
    if !dead || hero["name"].as_str() == Some("") || hero["level"].as_i64() == Some(0) {
        return Ok(());
    }
    let map = &raw["map"];
    if map["game_state"].as_str().is_some_and(|state| {
        !matches!(
            state,
            "DOTA_GAMERULES_STATE_PRE_GAME" | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"
        )
    }) {
        return Ok(());
    }
    let Some(clock) = map["clock_time"].as_f64().filter(|c| c.is_finite()) else {
        return Ok(());
    };
    let deaths = raw["player"]["deaths"].as_i64().filter(|n| *n >= 0);
    // Only the immediately preceding packet can extend a span. Thus alive,
    // unknown and missing-clock observations break it without any writes.
    let extended = db
        .prepare_cached(
            "UPDATE tavern_intervals
            SET end_clock=?1, last_packet=?2, last_received_ms=?3,
                deaths=COALESCE(?6,deaths), respawn_seconds=?7
          WHERE match_id=?4 AND session_id=?5
            AND last_packet=(SELECT MAX(id) FROM gsi_packets WHERE match_id=?4 AND id<?2)
            AND (?1-end_clock) BETWEEN 0 AND ?8
            AND (?3-last_received_ms) BETWEEN 0 AND (?8*1000)
            AND (?6 IS NULL OR deaths IS NULL OR ?6=deaths)
            AND (?7 IS NULL OR respawn_seconds IS NULL OR ?7<=respawn_seconds+1)",
        )?
        .execute(params![
            clock,
            packet_id,
            received_ms,
            match_id,
            session_id,
            deaths,
            respawn,
            GAP_SECONDS
        ])?;
    if extended == 0 {
        db.prepare_cached(
            "INSERT INTO tavern_intervals
                (match_id,session_id,first_packet,last_packet,start_clock,end_clock,last_received_ms,deaths,respawn_seconds)
             SELECT ?1,?2,?3,?3,?4,?4,?5,?6,?7
             WHERE NOT EXISTS (SELECT 1 FROM tavern_intervals WHERE match_id=?1 AND session_id=?2
                                  AND first_packet<=?3 AND last_packet>=?3)",
        )?.execute(params![match_id, session_id, packet_id, clock, received_ms, deaths, respawn])?;
    }
    Ok(())
}

pub fn intervals(db: &Connection, match_id: i64) -> Result<Vec<TavernInterval>> {
    let mut query = db.prepare_cached(
        "SELECT start_clock,end_clock FROM tavern_intervals WHERE match_id=? ORDER BY start_clock,first_packet",
    )?;
    Ok(query
        .query_map([match_id], |r| {
            Ok(TavernInterval {
                start: r.get(0)?,
                end: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn archive() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE matches(id INTEGER PRIMARY KEY);
             CREATE TABLE capture_sessions(id INTEGER PRIMARY KEY);
             CREATE TABLE gsi_packets(match_id INTEGER, id INTEGER PRIMARY KEY);
             INSERT INTO matches VALUES(1);
             INSERT INTO capture_sessions VALUES(1),(2);",
        )
        .unwrap();
        initialize(&db).unwrap();
        db
    }

    fn observe(db: &Connection, session: i64, ms: i64, clock: f64, hero: Value) -> i64 {
        db.execute("INSERT INTO gsi_packets(match_id) VALUES(1)", [])
            .unwrap();
        let id = db.last_insert_rowid();
        record(
            db,
            1,
            id,
            session,
            ms,
            &json!({"map":{"clock_time":clock},"hero":hero}),
        )
        .unwrap();
        id
    }

    fn spans(db: &Connection) -> Vec<(f64, f64)> {
        intervals(db, 1)
            .unwrap()
            .into_iter()
            .map(|i| (i.start, i.end))
            .collect()
    }

    #[test]
    fn follows_observed_clock_through_pause_buyback_and_zero_respawn_timer() {
        let db = archive();
        observe(
            &db,
            1,
            1000,
            40.,
            json!({"alive":false,"respawn_seconds":25}),
        );
        observe(&db, 1, 2000, 41., json!({"respawn_seconds":24}));
        observe(
            &db,
            1,
            12000,
            41.,
            json!({"alive":false,"respawn_seconds":24}),
        );
        let last = observe(
            &db,
            1,
            13000,
            42.,
            json!({"alive":false,"respawn_seconds":0}),
        );
        observe(
            &db,
            1,
            13200,
            42.,
            json!({"alive":true,"respawn_seconds":20}),
        );
        observe(
            &db,
            1,
            15500,
            44.,
            json!({"alive":false,"respawn_seconds":20}),
        );
        // A repeated materialization never duplicates an older span.
        record(
            &db,
            1,
            last,
            1,
            13000,
            &json!({"map":{"clock_time":42},"hero":{"alive":false}}),
        )
        .unwrap();
        assert_eq!(spans(&db), vec![(40., 42.), (44., 44.)]);
    }

    #[test]
    fn does_not_color_capture_gaps_unknown_state_or_new_sessions() {
        let db = archive();
        let dead = json!({"alive":false});
        observe(&db, 1, 1000, 100., dead.clone());
        observe(&db, 1, 2000, 101., json!({"respawn_seconds":0}));
        observe(&db, 1, 3000, 102., dead.clone());
        observe(&db, 1, 33000, 104., dead.clone());
        observe(&db, 1, 34000, 180., dead.clone());
        observe(&db, 2, 35000, 181., dead.clone());
        observe(&db, 2, 36000, 182., dead);
        assert_eq!(
            spans(&db),
            vec![
                (100., 100.),
                (102., 102.),
                (104., 104.),
                (180., 180.),
                (181., 182.)
            ]
        );
    }
}
