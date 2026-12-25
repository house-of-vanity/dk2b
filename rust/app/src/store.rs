use crate::model::{MatchDetail, MatchSummary, text_at};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::path::Path;

pub(crate) mod activity_analytics;
pub(crate) mod blocks;
pub(crate) mod death_analytics;
mod graphs;
pub(crate) mod offline_replay;
pub use activity_analytics::ActivityAnalytics;
pub use death_analytics::DeathAnalytics;
#[path = "local_resume.rs"]
mod local_resume;

pub struct Store {
    db: Connection,
    run_id: String,
    local_game: Option<local_resume::Capture>,
    history_tail_cache: std::cell::RefCell<std::collections::HashMap<i64, (i64, i64, bool)>>,
    review_cache: std::cell::RefCell<crate::replay::TimelineCache>,
    recommendation_cache: std::cell::RefCell<crate::replay::RecommendationCache>,
    activity_cache: std::cell::RefCell<activity_analytics::ActivityCache>,
    death_cache: std::cell::RefCell<death_analytics::DeathCache>,
    graph_cache: std::cell::RefCell<Option<(i64, i64, f64, Vec<crate::model::GraphSample>)>>,
}

fn positive_match_id(packet: &Value) -> Option<String> {
    text_at(packet, "/map/matchid")
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .map(|id| id.to_string())
}

pub fn is_local_test(v: &Value) -> bool {
    let id = text_at(v, "/map/matchid");
    id.is_empty()
        || id == "0"
        || v.pointer("/map/is_bot_game").and_then(Value::as_bool) == Some(true)
        || v.pointer("/map/lobby_type").and_then(Value::as_i64) == Some(4)
}

pub fn classify(v: &Value, own_account: Option<&str>) -> Result<(), String> {
    let app = v.pointer("/provider/appid").and_then(Value::as_u64);
    if app != Some(570) {
        return Err("Not a Dota 2 GSI packet".into());
    }
    let id = text_at(v, "/map/matchid");
    let local = is_local_test(v);
    if local {
        if !matches!(
            text_at(v, "/map/game_state").as_str(),
            "DOTA_GAMERULES_STATE_HERO_SELECTION"
                | "DOTA_GAMERULES_STATE_STRATEGY_TIME"
                | "DOTA_GAMERULES_STATE_TEAM_SHOWCASE"
                | "DOTA_GAMERULES_STATE_PRE_GAME"
                | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"
                | "DOTA_GAMERULES_STATE_POST_GAME"
        ) {
            return Err("Waiting for an active local bot/test match (menu excluded)".into());
        }
    } else if id.parse::<u64>().ok().filter(|id| *id > 0).is_none() {
        return Err("Invalid online match ID".into());
    }
    let map_name = text_at(v, "/map/name");
    if !matches!(map_name.as_str(), "start" | "dota" | "dota_8") {
        return Err(format!("Nonstandard map excluded: {map_name}"));
    }
    if !text_at(v, "/map/customgamename").is_empty() {
        return Err("Custom game excluded".into());
    }
    if text_at(v, "/player/activity") != "playing"
        || !matches!(text_at(v, "/player/team_name").as_str(), "radiant" | "dire")
    {
        return Err(
            "Only the local player's active match is recorded (spectators excluded)".into(),
        );
    }
    let player = text_at(v, "/player/steamid");
    if player.is_empty() {
        return Err("No local player Steam ID; spectator payload excluded".into());
    }
    let provider = text_at(v, "/provider/steamid");
    if !provider.is_empty() && player != provider {
        return Err("Player differs from GSI provider; spectating excluded".into());
    }
    if provider.is_empty()
        && let Some(own) = own_account
    {
        let account = player
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_sub(76561197960265728))
            .map(|n| n.to_string());
        if account.as_deref() != Some(own) {
            return Err("Player differs from local Steam login; spectating excluded".into());
        }
    }
    if ["/map/is_replay", "/map/is_demo"]
        .iter()
        .any(|p| v.pointer(p).and_then(Value::as_bool) == Some(true))
    {
        return Err("Replay/demo match excluded".into());
    }
    // Some integrations add these fields. Native GSI does not consistently expose them.
    if let Some(lobby) = v.pointer("/map/lobby_type").and_then(Value::as_i64)
        && !matches!(lobby, 0 | 5 | 6 | 7 | 9)
        && !(local && matches!(lobby, 1 | 4))
    {
        return Err("Private, practice or unsupported lobby excluded".into());
    }
    if let Some(mode) = v.pointer("/map/game_mode").and_then(Value::as_i64)
        && !matches!(mode, 1..=5 | 7..=9 | 12 | 13 | 16 | 17 | 18 | 20 | 21 | 22 | 23)
    {
        return Err("Custom, tutorial or unsupported game mode excluded".into());
    }
    Ok(())
}

pub fn sanitize(mut v: Value) -> Value {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("auth");
        for key in ["previously", "added"] {
            if let Some(child) = obj.get_mut(key).and_then(Value::as_object_mut) {
                child.remove("auth");
            }
        }
    }
    v
}

pub fn mode_name(v: &Value) -> String {
    if is_local_test(v) {
        return "Local bots / test".into();
    }
    let mode = v.pointer("/map/game_mode").and_then(Value::as_i64);
    match mode {
        Some(1) => "All Pick".into(),
        Some(2) => "Captains Mode".into(),
        Some(3) => "Random Draft".into(),
        Some(4) => "Single Draft".into(),
        Some(5) => "All Random".into(),
        Some(22) => "Ranked All Pick".into(),
        Some(23) => "Turbo".into(),
        Some(n) => format!("Mode {n}"),
        None => "Mode unavailable (lobby unverified)".into(),
    }
}

fn result_name(v: &Value) -> &'static str {
    let winner = text_at(v, "/map/win_team");
    if !matches!(winner.as_str(), "radiant" | "dire") {
        return "Unknown";
    }
    if winner == text_at(v, "/player/team_name") {
        "Win"
    } else {
        "Loss"
    }
}

fn summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<MatchSummary> {
    Ok(MatchSummary {
        id: row.get(0)?,
        dota_match_id: row.get(1)?,
        hero: row.get(2)?,
        mode: row.get(3)?,
        result: row.get(4)?,
        first_seen: row.get(5)?,
        last_seen: row.get(6)?,
        packets: row.get(7)?,
        last_game_clock: row.get(8)?,
        offline_replay: Default::default(),
        offline_replay_progress: None,
    })
}

impl Store {
    pub(crate) fn recommendations(&self, id: i64) -> Result<crate::replay::RecommendationHistory> {
        self.recommendation_cache.borrow_mut().read(&self.db, id)
    }
    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }

    /// Opening an archive reader must not run migrations or recover the writer's live session.
    pub fn read_only(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        blocks::install_reader(&db)?;
        Ok(Self {
            db,
            run_id: String::new(),
            local_game: None,
            history_tail_cache: Default::default(),
            review_cache: Default::default(),
            recommendation_cache: Default::default(),
            graph_cache: Default::default(),
            activity_cache: Default::default(),
            death_cache: Default::default(),
        })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        if db.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0))? == 0 {
            db.execute_batch("PRAGMA auto_vacuum=INCREMENTAL")?;
        }
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        anyhow::ensure!(
            version <= 3,
            "Database schema {version} is newer than this application supports; database preserved"
        );
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS matches (
                id INTEGER PRIMARY KEY, dota_match_id TEXT NOT NULL, account_id TEXT NOT NULL,
                hero TEXT NOT NULL, mode TEXT NOT NULL, result TEXT NOT NULL DEFAULT 'Unknown',
                first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, packets INTEGER NOT NULL DEFAULT 0,
                UNIQUE(dota_match_id,account_id));
            CREATE TABLE IF NOT EXISTS capture_sessions (
                id INTEGER PRIMARY KEY, match_id INTEGER NOT NULL REFERENCES matches(id),
                run_id TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER,
                close_reason TEXT, UNIQUE(match_id,run_id));
            CREATE TABLE IF NOT EXISTS gsi_packets (
                id INTEGER PRIMARY KEY, match_id INTEGER NOT NULL REFERENCES matches(id),
                session_id INTEGER NOT NULL REFERENCES capture_sessions(id),
                received_at INTEGER NOT NULL, provider_timestamp INTEGER, game_clock REAL,
                raw_json TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS packets_by_match ON gsi_packets(match_id,id);
            CREATE INDEX IF NOT EXISTS packets_by_clock ON gsi_packets(match_id,game_clock,id);
            CREATE INDEX IF NOT EXISTS matches_by_time ON matches(last_seen DESC);
            CREATE TABLE IF NOT EXISTS history_watermark(singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_id INTEGER NOT NULL);
            UPDATE capture_sessions SET ended_at=(SELECT MAX(received_at) FROM gsi_packets WHERE session_id=capture_sessions.id), close_reason='interrupted' WHERE ended_at IS NULL;")?;
        crate::overlay_coach::initialize(&db)?;
        crate::observed_enemies::initialize(&db)?;
        crate::kill_events::initialize(&db)?;
        crate::tavern::initialize(&db)?;
        crate::team_state::initialize(&db)?;
        crate::replay::initialize(&db)?;
        crate::dev_notes::initialize(&db)?;
        blocks::initialize(&db)?;
        offline_replay::initialize(&db)?;
        blocks::install_reader(&db)?;
        Ok(Self {
            db,
            run_id: uuid::Uuid::new_v4().to_string(),
            local_game: None,
            history_tail_cache: Default::default(),
            review_cache: Default::default(),
            recommendation_cache: Default::default(),
            graph_cache: Default::default(),
            activity_cache: Default::default(),
            death_cache: Default::default(),
        })
    }

    pub fn append(&mut self, packet: &Value, received: i64) -> Result<i64> {
        let account = text_at(packet, "/player/steamid");
        let mut next_local = None;
        let mut legacy_key = None;
        let mut late_local = false;
        let id = if let Some(real) = positive_match_id(packet) {
            // Some games acquire their public ID only after hero selection.
            if let Some(old) = self.local_game.as_ref().filter(|old| {
                old.account == account
                    && old.id.starts_with("local:")
                    && old.state.continues_draft(
                        &local_resume::Stamp::from(packet),
                        received.saturating_sub(old.received),
                    )
            }) {
                legacy_key = Some(old.id.clone());
            } else if let Some(old) =
                local_resume::late_positive(&self.db, &account, packet, received)?
            {
                legacy_key = Some(old);
                late_local = true;
            } else if is_local_test(packet)
                && self
                    .local_game
                    .as_ref()
                    .is_none_or(|old| old.id != real || old.account != account)
            {
                legacy_key = local_resume::legacy_positive(&self.db, &account, &real)?;
            }
            if is_local_test(packet) {
                next_local = Some(local_resume::Capture {
                    id: real.clone(),
                    account: account.clone(),
                    state: local_resume::Stamp::from(packet),
                    received,
                });
            }
            real
        } else if is_local_test(packet) {
            let stamp = local_resume::Stamp::from(packet);
            let old = self.local_game.as_ref();
            let id = if let Some(old) = old.filter(|o| {
                o.account == account
                    && !o.state.starts_new_game(&stamp)
                    && (0..=60_000).contains(&received.saturating_sub(o.received))
            }) {
                old.id.clone()
            } else {
                local_resume::resume(&self.db, &account, packet, received, &stamp)?
                    .unwrap_or_else(|| format!("local:{}", uuid::Uuid::new_v4()))
            };
            next_local = Some(local_resume::Capture {
                id: id.clone(),
                account: account.clone(),
                state: stamp,
                received,
            });
            id
        } else {
            text_at(packet, "/map/matchid")
        };
        let hero = text_at(packet, "/hero/name");
        let mut mode = mode_name(packet);
        let result = result_name(packet);
        let tx = self.db.transaction()?;
        if let Some(old) = legacy_key {
            let updated = tx.execute(
                "UPDATE matches SET dota_match_id=?1 WHERE dota_match_id=?2 AND account_id=?3
                AND NOT EXISTS(SELECT 1 FROM matches WHERE dota_match_id=?1 AND account_id=?3)",
                params![id, old, account],
            )?;
            if late_local && updated == 1 {
                mode = "Local bots / test".into();
            }
        }
        tx.execute("INSERT INTO matches(id,dota_match_id,account_id,hero,mode,result,first_seen,last_seen,packets)
            VALUES((SELECT MAX(COALESCE(MAX(id),0), COALESCE((SELECT last_id FROM history_watermark WHERE singleton=1),0)) + 1 FROM matches),?1,?2,?3,?4,?5,?6,?6,1)
            ON CONFLICT(dota_match_id,account_id) DO UPDATE SET
            hero=CASE WHEN excluded.hero<>'' THEN excluded.hero ELSE matches.hero END,
            mode=CASE WHEN matches.mode='Local bots / test' AND ?7 THEN matches.mode WHEN excluded.mode NOT LIKE 'Mode unavailable%' THEN excluded.mode ELSE matches.mode END,
            result=CASE WHEN excluded.result<>'Unknown' THEN excluded.result ELSE matches.result END,
            last_seen=excluded.last_seen, packets=matches.packets+1",
            params![id,account,hero,mode,result,received,text_at(packet, "/map/game_state") == "DOTA_GAMERULES_STATE_POST_GAME"])?;
        let match_id: i64 = tx.query_row(
            "SELECT id FROM matches WHERE dota_match_id=?1 AND account_id=?2",
            params![id, account],
            |r| r.get(0),
        )?;
        let mut enriched = packet.clone();
        crate::draft::inherit(&tx, match_id, &mut enriched)?;
        let packet = &enriched;
        let raw = serde_json::to_string(packet)?;
        // Each run/resume and each transition away/back creates a distinct capture session.
        tx.execute("UPDATE capture_sessions SET ended_at=(SELECT MAX(received_at) FROM gsi_packets WHERE session_id=capture_sessions.id),close_reason='match changed' WHERE ended_at IS NULL AND match_id<>?1", [match_id])?;
        let session: Option<i64> = tx.query_row("SELECT id FROM capture_sessions WHERE match_id=?1 AND run_id=?2 AND ended_at IS NULL", params![match_id,self.run_id], |r| r.get(0)).optional()?;
        let mut next_run_id = self.run_id.clone();
        let session_id = match session {
            Some(s) => s,
            None => {
                // Return to a previously observed match within this process: rotate run id.
                next_run_id = uuid::Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO capture_sessions(match_id,run_id,started_at) VALUES(?1,?2,?3)",
                    params![match_id, next_run_id, received],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.execute("INSERT INTO main.gsi_packets(match_id,session_id,received_at,provider_timestamp,game_clock,raw_json,pack_version) VALUES(?1,?2,?3,?4,?5,?6,1)",
            params![match_id, session_id, received, packet.pointer("/provider/timestamp").and_then(Value::as_i64), packet.pointer("/map/clock_time").and_then(Value::as_f64),raw])?;
        let packet_id = tx.last_insert_rowid();
        crate::observed_enemies::record(&tx, match_id, packet_id, packet)?;
        crate::kill_events::record(&tx, match_id, packet_id, session_id, received, packet)?;
        tx.commit()?;
        self.run_id = next_run_id;
        self.local_game = next_local;
        Ok(match_id)
    }

    pub fn list(&self) -> Result<Vec<MatchSummary>> {
        let mut stmt = self.db.prepare(
            "SELECT id,dota_match_id,hero,mode,result,first_seen,last_seen,packets,
            (SELECT MAX(game_clock) FROM gsi_packets WHERE match_id=matches.id)
            FROM matches ORDER BY last_seen DESC,id DESC LIMIT 500",
        )?;
        let rows = stmt
            .query_map([], summary)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut visible = Vec::with_capacity(rows.len());
        let mut cache = self.history_tail_cache.borrow_mut();
        cache.retain(|id, _| rows.iter().any(|row| row.id == *id));
        for mut row in rows {
            row.offline_replay = offline_replay::status(&self.db, row.id)?;
            row.offline_replay_progress = offline_replay::progress(row.id, row.offline_replay);
            if row.mode.starts_with("Mode unavailable") {
                let hidden = match cache.get(&row.id) {
                    Some(&(packets, last_seen, hidden))
                        if packets == row.packets && last_seen == row.last_seen =>
                    {
                        hidden
                    }
                    _ => {
                        let hidden = local_resume::is_historical_tail(&self.db, row.id)?;
                        cache.insert(row.id, (row.packets, row.last_seen, hidden));
                        hidden
                    }
                };
                if hidden {
                    continue;
                }
            }
            visible.push(row);
        }
        Ok(visible)
    }

    #[cfg(test)]
    pub fn detail(&self, id: i64) -> Result<MatchDetail> {
        self.detail_at(id, None)
    }

    pub fn detail_at(&self, id: i64, requested_clock: Option<f64>) -> Result<MatchDetail> {
        // All components of the selected moment see the same WAL snapshot,
        // even if a recorder or teammate commits another packet mid-query.
        let read = self.db.unchecked_transaction()?;
        let detail = self.read_detail(id, requested_clock, false)?;
        read.commit()?;
        Ok(detail)
    }

    pub fn detail_for_ui(&self, id: i64, requested_clock: Option<f64>) -> Result<MatchDetail> {
        let read = self.db.unchecked_transaction()?;
        let detail = self.read_detail(id, requested_clock, true)?;
        read.commit()?;
        Ok(detail)
    }
    pub(crate) fn activity(&self, id: i64) -> Result<ActivityAnalytics> {
        self.activity_cache.borrow_mut().get(&self.db, id)
    }
    pub(crate) fn deaths(&self, id: i64) -> Result<DeathAnalytics> {
        self.death_cache.borrow_mut().get(&self.db, id)
    }
    pub(crate) fn timeline(&self, id: i64) -> Result<crate::model::ArchiveTimeline> {
        Ok(crate::model::ArchiveTimeline {
            notes: crate::dev_notes::notes(&self.db, id)?,
            events: crate::kill_events::local_marks(&self.db, id)?,
            tavern: crate::tavern::intervals(&self.db, id)?,
        })
    }
    pub(crate) fn compute_review_index(&self, id: i64) -> Result<dota_review::report::ReviewIndex> {
        Ok(dota_review::report::ReviewIndex {
            version: dota_review::report::INDEX_VERSION,
            activity: self.activity(id)?,
            deaths: self.deaths(id)?,
            graphs: self.graphs(id)?,
            recommendations: self.recommendations(id)?,
        })
    }
    fn read_detail(
        &self,
        id: i64,
        requested_clock: Option<f64>,
        progressive: bool,
    ) -> Result<MatchDetail> {
        let row = self.db.query_row(
            "SELECT id,dota_match_id,hero,mode,result,first_seen,last_seen,packets,
            (SELECT MAX(game_clock) FROM gsi_packets WHERE match_id=matches.id)
            FROM matches WHERE id=?1",
            [id],
            summary,
        )?;
        let clock_bounds = self.db.query_row(
            "SELECT (SELECT MIN(game_clock) FROM gsi_packets WHERE match_id=?1),
                    (SELECT MAX(game_clock) FROM gsi_packets WHERE match_id=?1)",
            [id],
            |r| {
                let first = r.get::<_, Option<f64>>(0)?;
                let last = r.get::<_, Option<f64>>(1)?;
                Ok(first.zip(last).map(|(first, last)| [first, last]))
            },
        )?;
        let fields = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, String>(2)?,
            ))
        };
        let (packet_id, clock, raw) = match (requested_clock, clock_bounds) {
            (Some(target), Some([first,last])) => {
                anyhow::ensure!(target.is_finite(), "Invalid game clock");
                self.db.query_row(
                    "SELECT id,game_clock,raw_json FROM gsi_packets_read WHERE match_id=?1 AND game_clock<=?2 ORDER BY game_clock DESC,id DESC LIMIT 1",
                    params![id, target.clamp(first,last)], fields)?
            }
            _ => self.db.query_row(
                "SELECT id,game_clock,raw_json FROM gsi_packets_read WHERE match_id=?1 ORDER BY id DESC LIMIT 1",
                [id], fields)?,
        };
        let mut latest = serde_json::from_str(&raw)?;
        let teammates = if let Some(t) = requested_clock.or(clock) {
            let mut members = crate::team_state::history_at(&self.db, id, t)?;
            crate::team_state::proximity_at(&self.db, id, t, &latest, &mut members)?;
            members
        } else {
            Vec::new()
        };
        crate::draft::observe_peers(&mut latest, &teammates);
        // Seeking does not change the size of a recording. SQLite's octet_length
        // reads the stored byte length without loading each JSON payload.
        let bytes = blocks::stored_bytes(&self.db, id)?;
        let cached = blocks::cached_review(&self.db, id)?;
        let pending = progressive && cached.is_none() && blocks::closed(&self.db, id)?;
        let index = match cached {
            Some(index) => index,
            None if pending => Default::default(),
            None => self.compute_review_index(id)?,
        };
        let mut detail = MatchDetail {
            analytics_pending: pending,
            offline_stats: None,
            offline_chat: None,
            recommendation_history: index.recommendations,
            activity: index.activity,
            death_analytics: index.deaths,
            graphs: index.graphs,
            combat: crate::kill_events::history(&self.db, id)?,
            snapshot_bytes: Some(bytes),
            replay: self.review_cache.borrow_mut().review(
                &self.db,
                id,
                packet_id,
                clock,
                requested_clock.or(clock),
            )?,
            teammates,
            summary: row,
            latest,
            timeline: self.timeline(id)?,
            packet_id,
            clock,
            clock_bounds,
            requested_clock,
        };
        if let Err(e) = offline_replay::apply(&self.db, &mut detail) {
            eprintln!("Offline replay review: {e:#}");
        }
        Ok(detail)
    }

    pub fn close_sessions(&mut self, reason: &str) -> Result<()> {
        self.db.execute("UPDATE capture_sessions SET ended_at=(SELECT MAX(received_at) FROM gsi_packets WHERE session_id=capture_sessions.id),close_reason=?1 WHERE ended_at IS NULL", [reason])?;
        self.run_id = uuid::Uuid::new_v4().to_string();
        if reason != "recording paused" {
            self.local_game = None;
        }
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<()> {
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        Ok(())
    }
}

use rusqlite::OptionalExtension;
pub(crate) mod retention;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::now_ms;
    use serde_json::json;
    fn packet(id: &str) -> Value {
        json!({"auth":{"token":"secret"},"provider":{"appid":570,"steamid":"76561198000000000"},"map":{"matchid":id,"name":"start","clock_time":-20},"player":{"activity":"playing","team_name":"radiant","steamid":"76561198000000000"},"hero":{"name":"npc_dota_hero_axe"},"unrecognized":{"future":42}})
    }

    #[test]
    fn archive_reader_keeps_an_open_capture_and_does_not_block_new_packets() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("matches.sqlite3");
        let mut writer = Store::open(&path)?;
        let packet = packet("135");
        let match_id = writer.append(&packet, 100)?;
        let reader = Store::read_only(&path)?;
        let snapshot = reader.db.unchecked_transaction()?;
        let count = || {
            reader
                .db
                .query_row("SELECT COUNT(*) FROM gsi_packets", [], |r| {
                    r.get::<_, i64>(0)
                })
        };
        assert_eq!(count()?, 1);
        assert_eq!(writer.append(&packet, 200)?, match_id);
        assert_eq!(
            count()?,
            1,
            "Cursor no longer sees its consistent WAL snapshot"
        );
        snapshot.commit()?;
        let detail = reader.detail(match_id)?;
        assert_eq!(detail.summary.packets, 2);
        let stored: String = reader.db.query_row(
            "SELECT group_concat(raw_json, '') FROM gsi_packets_read WHERE match_id=?1",
            [match_id],
            |r| r.get(0),
        )?;
        assert_eq!(detail.snapshot_bytes, Some(stored.len() as u64));
        let open: i64 = reader.db.query_row(
            "SELECT COUNT(*) FROM capture_sessions WHERE ended_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(open, 1, "Archive reader closed the active recorder session");
        Ok(())
    }
    #[test]
    fn excludes_demo_custom_spectator_and_private() {
        assert!(classify(&packet("12"), None).is_ok());
        assert!(classify(&packet("0"), None).is_err());
        for (pointer, value) in [
            ("/player/activity", json!("spectating")),
            ("/player/steamid", json!("76561198000000001")),
            ("/map/name", json!("demo")),
        ] {
            let mut p = packet("12");
            *p.pointer_mut(pointer).expect("fixture field") = value;
            assert!(classify(&p, None).is_err(), "{pointer}");
        }
        let mut p = packet("12");
        p["map"]["customgamename"] = json!("custom");
        assert!(classify(&p, None).is_err());
        let mut p = packet("12");
        p["map"]["lobby_type"] = json!(1);
        assert!(classify(&p, None).is_err());
    }

    #[test]
    fn local_bot_games_are_admitted_and_separated_without_changing_raw_id() -> Result<()> {
        let mut p = sanitize(packet("0"));
        p["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_GAME_IN_PROGRESS");
        p["map"]["is_bot_game"] = json!(true);
        p["map"]["lobby_type"] = json!(1);
        p["map"]["clock_time"] = json!(10);
        assert!(classify(&p, None).is_ok());
        let mut s = Store::open(Path::new(":memory:"))?;
        let first = s.append(&p, 100)?;
        p["map"]["clock_time"] = json!(20);
        assert_eq!(s.append(&p, 101)?, first);
        s.close_sessions("recording paused")?;
        assert_eq!(s.append(&p, 102)?, first);
        assert!(s.detail(first)?.summary.dota_match_id.starts_with("local:"));
        assert_eq!(s.detail(first)?.summary.mode, "Local bots / test");
        assert_eq!(s.detail(first)?.latest["map"]["matchid"], "0");
        p["map"]["clock_time"] = json!(0);
        let second = s.append(&p, 103)?;
        assert_ne!(first, second);
        s.close_sessions("left eligible match")?;
        let third = s.append(&p, 104)?;
        assert_ne!(second, third);
        assert_eq!(s.list()?.len(), 3);
        p["map"]["is_demo"] = json!(true);
        assert!(classify(&p, None).is_err());
        Ok(())
    }
    #[test]
    fn stores_every_packet_and_recovers_same_match_across_restarts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db.sqlite");
        let clean = sanitize(packet("12"));
        {
            let mut s = Store::open(&path)?;
            s.append(&clean, 100)?;
            s.append(&clean, 101)?;
        }
        let mut s = Store::open(&path)?;
        let id = s.append(&clean, 200)?;
        assert_eq!(s.list()?.len(), 1);
        assert_eq!(s.detail(id)?.summary.packets, 3);
        assert_eq!(s.detail(id)?.latest["unrecognized"]["future"], 42);
        assert!(s.detail(id)?.latest.get("auth").is_none());
        let sessions: i64 =
            s.db.query_row("SELECT COUNT(*) FROM capture_sessions", [], |r| r.get(0))?;
        assert_eq!(sessions, 2);
        let reason: String = s.db.query_row(
            "SELECT close_reason FROM capture_sessions ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(reason, "interrupted");
        Ok(())
    }

    fn local_snapshot(clock: i64) -> Value {
        let mut p = sanitize(packet("0"));
        p["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_GAME_IN_PROGRESS");
        p["map"]["paused"] = json!(true);
        p["map"]["clock_time"] = json!(clock);
        p["map"]["game_time"] = json!(clock + 110);
        p["map"]["radiant_score"] = json!(4);
        p["map"]["dire_score"] = json!(3);
        p["hero"]["level"] = json!(8);
        p["player"]["commands_issued"] = json!(1020);
        p["player"]["last_hits"] = json!(26);
        p["items"] = json!({"slot0":{"name":"item_blink"}});
        p["abilities"] = json!({"ability0":{"name":"axe_berserkers_call","level":3}});
        p
    }

    #[test]
    fn unfinished_draft_survives_showcase_and_loading_then_accepts_late_picks() -> Result<()> {
        for (showcase, online_id, next_hero, same_game) in [
            (true, "0", "axe", true),
            (false, "0", "axe", true),
            (true, "1234", "axe", true),
            (false, "0", "lion", false),
        ] {
            let mut store = Store::open(Path::new(":memory:"))?;
            let mut raw = sanitize(packet("0"));
            raw["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_STRATEGY_TIME");
            raw["map"]["game_time"] = json!(50);
            raw["map"]["clock_time"] = json!(0);
            raw["player"]["team_slot"] = json!(0);
            let id = store.append(&raw, 1000)?;
            let mut edited = raw.clone();
            crate::draft::assign(&mut edited, 7, Some("lich"))?;
            store.append(&edited, 1100)?;
            if showcase {
                raw["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_TEAM_SHOWCASE");
                assert!(classify(&raw, None).is_ok());
                assert_eq!(store.append(&raw, 1200)?, id);
            } else {
                store.close_sessions("left eligible match")?;
            }
            raw["map"]["matchid"] = json!(online_id);
            raw["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_PRE_GAME");
            raw["map"]["game_time"] = json!(67);
            raw["map"]["clock_time"] = json!(-89);
            raw["hero"]["name"] = json!(format!("npc_dota_hero_{next_hero}"));
            let resumed = store.append(&raw, 18_100)?;
            assert_eq!(resumed == id, same_game);
            let mut latest = store.detail(resumed)?.latest;
            if same_game {
                assert_eq!(latest["dk2b_draft"]["7"]["hero"], "lich");
                crate::draft::assign(&mut latest, 8, Some("lina"))?;
                assert_eq!(store.append(&latest, 18_101)?, id);
                assert_eq!(store.detail(id)?.latest["dk2b_draft"]["8"]["hero"], "lina");
            } else {
                assert!(latest["dk2b_draft"]["7"].is_null());
            }
        }
        Ok(())
    }

    #[test]
    fn paused_bot_game_resumes_after_restart_and_keeps_all_rows() -> Result<()> {
        let t = tempfile::tempdir()?;
        let path = t.path().join("recording.db");
        let mut p = local_snapshot(450);
        let id = {
            let mut s = Store::open(&path)?;
            let id = s.append(&p, 1000)?;
            s.close_sessions("agent stopped")?;
            id
        };
        let mut s = Store::open(&path)?;
        p["provider"]["timestamp"] = json!(600_000);
        assert_eq!(s.append(&p, 86_401_000)?, id);
        assert_eq!(s.list()?.len(), 1);
        assert_eq!(s.detail(id)?.summary.packets, 2);
        assert_eq!(
            s.db.query_row(
                "SELECT COUNT(*) FROM capture_sessions WHERE match_id=?",
                [id],
                |r| r.get::<_, i64>(0)
            )?,
            2
        );
        Ok(())
    }

    #[test]
    fn continuing_clock_resumes_but_conflicting_or_ambiguous_evidence_starts_a_new_match()
    -> Result<()> {
        let base = local_snapshot(453);
        let mut continued = local_snapshot(463);
        continued["map"]["paused"] = json!(false);
        continued["player"]["last_hits"] = json!(28);
        continued["player"]["commands_issued"] = json!(1040);
        let mut cases = vec![
            (continued.clone(), 18_000, true),
            (continued.clone(), 86_400_000, false),
        ];
        for (pointer, value) in [
            ("/hero/name", json!("npc_dota_hero_lion")),
            ("/map/clock_time", json!(20)),
            ("/map/game_time", json!(680)),
            ("/player/last_hits", json!(0)),
            ("/map/game_state", json!("DOTA_GAMERULES_STATE_PRE_GAME")),
            ("/player/team_name", json!("dire")),
            ("/player/steamid", json!("another_account")),
        ] {
            let mut p = continued.clone();
            *p.pointer_mut(pointer).unwrap() = value;
            cases.push((p, 18_000, false));
        }
        for (next, gap, same) in cases {
            let t = tempfile::tempdir()?;
            let path = t.path().join("recording.db");
            let id = Store::open(&path)?.append(&base, 1_000)?;
            let resumed = Store::open(&path)?.append(&next, 1_000 + gap)?;
            assert_eq!(resumed == id, same, "{gap}ms gap: {next}");
        }
        Ok(())
    }

    fn bot_scoreboard(clock: i64) -> Value {
        let mut p = local_snapshot(clock);
        p["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
        p["map"]["win_team"] = json!("radiant");
        p["player"]["player_slot"] = json!(0);
        p
    }

    #[test]
    fn final_bot_match_id_rekeys_same_record_and_keeps_local_mode_across_restart() -> Result<()> {
        for restart in [false, true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("recording.db");
            let mut s = Store::open(&path)?;
            let mut p = bot_scoreboard(1801);
            let id = s.append(&p, 1000)?;
            if restart {
                drop(s);
                s = Store::open(&path)?;
            }
            p["map"]["matchid"] = json!("9163523808");
            assert_eq!(s.append(&p, 1301)?, id);
            p["map"]["game_mode"] = json!(1);
            assert_eq!(s.append(&p, 1500)?, id);
            let row = &s.list()?[0];
            assert_eq!(row.dota_match_id, "9163523808");
            assert_eq!(row.mode, "Local bots / test");
            assert_eq!(row.packets, 3);
            assert_eq!(s.list()?.len(), 1);
            assert_eq!(s.detail(id)?.latest["map"]["matchid"], "9163523808");
        }
        Ok(())
    }

    #[test]
    fn historic_postgame_only_duplicate_hidden_without_mutating_rows_and_distinct_online_visible()
    -> Result<()> {
        let mut s = Store::open(Path::new(":memory:"))?;
        let mut local = bot_scoreboard(2993);
        let original = s.append(&local, 1000)?;
        local["map"]["matchid"] = json!("9162752976");
        // Create the historical tail using a deliberately too-large initial gap,
        // then restore the recorded timestamps as old versions actually wrote them.
        let tail = s.append(&local, 30000)?;
        assert_ne!(original, tail);
        local["map"]["game_time"] = json!(2993 + 110 + 30);
        s.append(&local, 60000)?;
        s.db.execute(
            "UPDATE matches SET first_seen=1706,last_seen=31706 WHERE id=?",
            [tail],
        )?;
        s.db.execute(
            "UPDATE main.gsi_packets SET received_at=received_at-28294 WHERE match_id=?",
            [tail],
        )?;
        assert_eq!(
            s.list()?.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![original]
        );
        assert_eq!(
            s.db.query_row("SELECT count(*) FROM matches", [], |r| r.get::<_, i64>(0))?,
            2
        );
        assert_eq!(
            s.db.query_row("SELECT count(*) FROM gsi_packets", [], |r| r
                .get::<_, i64>(0))?,
            3
        );
        let mut distinct = local_snapshot(27);
        distinct["map"]["matchid"] = json!("9163704079");
        let online = s.append(&distinct, 50000)?;
        distinct["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
        distinct["map"]["win_team"] = json!("dire");
        s.append(&distinct, 60000)?;
        assert_eq!(
            s.list()?.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![online, original]
        );
        Ok(())
    }

    #[test]
    fn bot_scoreboard_boundary_must_be_unambiguous() -> Result<()> {
        for (gap, change) in [
            (20_000, None),
            (301, Some(("/player/last_hits", json!(99)))),
            (
                301,
                Some((
                    "/map/game_state",
                    json!("DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"),
                )),
            ),
            (301, Some(("/map/clock_time", json!(0)))),
        ] {
            let mut s = Store::open(Path::new(":memory:"))?;
            let mut p = bot_scoreboard(1801);
            let first = s.append(&p, 1000)?;
            p["map"]["matchid"] = json!("991");
            if let Some((key, value)) = change {
                *p.pointer_mut(key).unwrap() = value;
            }
            let second = s.append(&p, 1000 + gap)?;
            assert_ne!(first, second);
            assert_eq!(s.list()?.len(), 2);
        }
        Ok(())
    }

    #[test]
    fn bot_with_real_id_upgrades_a_legacy_synthetic_row_without_splitting_it() -> Result<()> {
        let t = tempfile::tempdir()?;
        let path = t.path().join("recording.db");
        let mut p = local_snapshot(453);
        p["map"]["matchid"] = json!("144423");
        p["map"]["is_bot_game"] = json!(true);
        let mut s = Store::open(&path)?;
        let id = s.append(&p, 100)?;
        assert_eq!(s.detail(id)?.summary.dota_match_id, "144423");
        // Simulate an old binary which synthesized the key despite its real GSI ID.
        s.db.execute(
            "UPDATE matches SET dota_match_id='local:legacy' WHERE id=?",
            [id],
        )?;
        drop(s);
        let mut s = Store::open(&path)?;
        assert_eq!(s.append(&p, 101)?, id);
        assert_eq!(s.detail(id)?.summary.dota_match_id, "144423");
        assert_eq!(s.list()?.len(), 1);
        Ok(())
    }
    #[test]
    fn result_and_multiple_matches_are_read_from_database() -> Result<()> {
        let mut s = Store::open(Path::new(":memory:"))?;
        let mut p = sanitize(packet("12"));
        p["map"]["win_team"] = json!("radiant");
        let first = s.append(&p, now_ms())?;
        s.append(&sanitize(packet("13")), now_ms() + 1)?;
        assert_eq!(s.list()?.len(), 2);
        assert_eq!(s.detail(first)?.summary.result, "Win");
        // Late/no-outcome packets cannot erase a known result.
        s.append(&sanitize(packet("12")), now_ms() + 2)?;
        assert_eq!(s.detail(first)?.summary.result, "Win");
        Ok(())
    }
}
