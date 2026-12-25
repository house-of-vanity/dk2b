//! Durable AI jobs share the archive file but use independent WAL connections.
use crate::model::{AiRequest, ReviewCursor, now_ms};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::PathBuf;

pub enum QuestionPoint {
    Live(Vec<crate::team_state::TeamMember>),
    Archive(ReviewCursor),
}

impl QuestionPoint {
    pub fn new(
        cursor: Option<ReviewCursor>,
        teammates: Vec<crate::team_state::TeamMember>,
    ) -> Self {
        match cursor {
            Some(cursor) => Self::Archive(cursor),
            None => Self::Live(teammates),
        }
    }
}

#[cfg(test)]
impl From<Option<ReviewCursor>> for QuestionPoint {
    fn from(cursor: Option<ReviewCursor>) -> Self {
        Self::new(cursor, Vec::new())
    }
}

#[derive(Clone)]
pub struct AiDb {
    pub path: PathBuf,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AiRequest> {
    let trace: String = r.get(13)?;
    Ok(AiRequest {
        id: r.get(0)?,
        match_id: r.get(1)?,
        question: r.get(2)?,
        answer: r.get(3)?,
        status: r.get(4)?,
        error: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
        anchor_packet_id: r.get(8)?,
        requested_clock: r.get(14)?,
        anchor_clock: r.get(15)?,
        history_end_packet_id: r.get(16)?,
        retry_of: r.get(9)?,
        progress: r.get(10)?,
        finish_reason: r.get(11)?,
        tool_trace: serde_json::from_str(&trace).unwrap_or(json!([])),
    })
}
const COLUMNS: &str = "id,match_id,question,answer,status,error,created_at,updated_at,anchor_packet_id,retry_of,progress,finish_reason,model,tool_trace,requested_clock,anchor_clock,history_end_packet_id";
impl AiDb {
    pub fn new(path: PathBuf) -> Result<Self> {
        let this = Self { path };
        let mut db = this.connect()?;
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS ai_requests (
            id TEXT PRIMARY KEY,match_id INTEGER REFERENCES matches(id),question TEXT NOT NULL,
            answer TEXT NOT NULL DEFAULT '',status TEXT NOT NULL,error TEXT,created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,anchor_packet_id INTEGER REFERENCES gsi_packets(id),retry_of TEXT REFERENCES ai_requests(id),
            progress TEXT NOT NULL DEFAULT '',finish_reason TEXT,model TEXT NOT NULL,tool_trace TEXT NOT NULL DEFAULT '[]');
            CREATE INDEX IF NOT EXISTS ai_by_match ON ai_requests(match_id,created_at);
            CREATE TABLE IF NOT EXISTS ai_question_team(
                request_id TEXT PRIMARY KEY REFERENCES ai_requests(id), known_at_ms INTEGER NOT NULL,
                teammates TEXT NOT NULL);
            CREATE UNIQUE INDEX IF NOT EXISTS ai_active_match ON ai_requests(match_id) WHERE status IN ('queued','running','streaming','tools');
            UPDATE ai_requests SET status='interrupted',error='The agent stopped during generation. Partial text is saved; retry is available.',progress='Interrupted by restart' WHERE status IN ('queued','running','streaming','tools');")?;
        let has_cursor: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ai_requests') WHERE name='requested_clock')",
            [], |r| r.get(0),
        )?;
        if !has_cursor {
            tx.execute_batch("ALTER TABLE ai_requests ADD COLUMN requested_clock REAL;
                ALTER TABLE ai_requests ADD COLUMN anchor_clock REAL;
                ALTER TABLE ai_requests ADD COLUMN history_end_packet_id INTEGER REFERENCES gsi_packets(id);
                UPDATE ai_requests SET anchor_clock=(SELECT game_clock FROM gsi_packets WHERE id=ai_requests.anchor_packet_id);")?;
        }
        tx.commit()?;
        Ok(this)
    }
    pub fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        crate::store::blocks::install_reader(&db)?;
        Ok(db)
    }
    pub fn create(
        &self,
        match_id: Option<i64>,
        question: &str,
        model: &str,
        retry_of: Option<&str>,
        request_id: Option<&str>,
        point: impl Into<QuestionPoint>,
    ) -> Result<AiRequest> {
        anyhow::ensure!(
            !question.trim().is_empty() && question.len() <= 16000,
            "Question must contain 1 to 16000 bytes"
        );
        let point = point.into();
        let cursor = match &point {
            QuestionPoint::Archive(cursor) => Some(*cursor),
            QuestionPoint::Live(_) => None,
        };
        let mut connection = self.connect()?;
        let db = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(id) = request_id {
            anyhow::ensure!(uuid::Uuid::parse_str(id).is_ok(), "Invalid request ID");
            if let Some(existing) = db
                .query_row(
                    &format!("SELECT {COLUMNS} FROM ai_requests WHERE id=?1"),
                    [id],
                    row,
                )
                .optional()?
            {
                anyhow::ensure!(
                    existing.match_id == match_id
                        && existing.question == question.trim()
                        && existing.history_end_packet_id.is_some() == cursor.is_some()
                        && cursor.is_none_or(|c| Some(c.packet_id) == existing.anchor_packet_id
                            && c.requested_clock == existing.requested_clock),
                    "Request ID already belongs to another question"
                );
                return Ok(existing);
            }
        }
        if let Some(id) = match_id {
            let busy:i64=db.query_row("SELECT COUNT(*) FROM ai_requests WHERE match_id=?1 AND status IN ('queued','running','streaming','tools')",[id],|r|r.get(0))?;
            anyhow::ensure!(
                busy == 0,
                "A request is already running for this match. Wait or cancel it."
            );
        }
        let (anchor, requested_clock, anchor_clock, history_end): (
            Option<i64>,
            Option<f64>,
            Option<f64>,
            Option<i64>,
        ) = if let Some(old) = retry_of {
            db.query_row(
                "SELECT anchor_packet_id, requested_clock, anchor_clock, CASE WHEN history_end_packet_id IS NOT NULL THEN anchor_packet_id END FROM ai_requests WHERE id=?1 AND match_id IS ?2",
                params![old, match_id],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
            )?
        } else if let Some(cursor) = cursor {
            anyhow::ensure!(
                cursor.requested_clock.is_none_or(f64::is_finite),
                "Invalid review clock"
            );
            let actual: Option<f64> = db
                .query_row(
                    "SELECT game_clock FROM gsi_packets WHERE match_id=?1 AND id=?2",
                    params![match_id, cursor.packet_id],
                    |r| r.get(0),
                )
                .optional()?
                .context("Selected snapshot does not belong to this match")?;
            (
                Some(cursor.packet_id),
                cursor.requested_clock,
                actual,
                Some(cursor.packet_id),
            )
        } else {
            let (id, clock) = db.query_row("SELECT id, game_clock FROM gsi_packets WHERE match_id=?1 ORDER BY id DESC LIMIT 1",
                [match_id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?.unwrap_or_default();
            (id, None, clock, None)
        };
        let id = request_id
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let now = now_ms();
        let status = if anchor.is_some() { "queued" } else { "failed" };
        let error = if anchor.is_none() {
            Some("No saved data for this match. Wait for GSI data or select a recorded match.")
        } else {
            None
        };
        db.execute("INSERT INTO ai_requests(id,match_id,question,status,error,created_at,updated_at,anchor_packet_id,retry_of,progress,model,requested_clock,anchor_clock,history_end_packet_id) VALUES(?1,?2,?3,?4,?5,?6,?6,?7,?8,?9,?10,?11,?12,?13)",params![id,match_id,question.trim(),status,error,now,anchor,retry_of,"Queued",model,requested_clock,anchor_clock,history_end])?;
        if history_end.is_some() {
            let received: i64 = db.query_row(
                "SELECT received_at FROM gsi_packets WHERE id=?",
                [anchor],
                |r| r.get(0),
            )?;
            let allies = crate::team_state::history_known_at(
                &db,
                match_id.context("Missing match")?,
                anchor_clock,
                received,
            )?;
            db.execute(
                "INSERT INTO ai_question_team VALUES(?1,?2,?3)",
                params![id, received, serde_json::to_string(&allies)?],
            )?;
        } else if let Some(old) = retry_of {
            db.execute(
                "INSERT INTO ai_question_team
                SELECT ?1,COALESCE(t.known_at_ms,a.created_at),COALESCE(t.teammates,'[]')
                FROM ai_requests a LEFT JOIN ai_question_team t ON t.request_id=a.id WHERE a.id=?2",
                params![id, old],
            )?;
        } else {
            let allies = match point {
                QuestionPoint::Live(members) => members,
                QuestionPoint::Archive(_) => Vec::new(),
            };
            db.execute(
                "INSERT INTO ai_question_team VALUES(?1,?2,?3)",
                params![id, now, serde_json::to_string(&allies)?],
            )?;
        }
        db.commit()?;
        self.get(&id)
    }
    pub fn get(&self, id: &str) -> Result<AiRequest> {
        self.connect()?
            .query_row(
                &format!("SELECT {COLUMNS} FROM ai_requests WHERE id=?1"),
                [id],
                row,
            )
            .context("AI request not found")
    }
    pub fn list(&self, live: Option<i64>, selected: Option<i64>) -> Result<Vec<AiRequest>> {
        let db = self.connect()?;
        let mut stmt=db.prepare(&format!("SELECT {COLUMNS} FROM (SELECT * FROM ai_requests WHERE match_id=?1 OR match_id=?2 OR match_id IS NULL OR status IN ('queued','running','streaming','tools') OR rowid IN (SELECT rowid FROM ai_requests ORDER BY rowid DESC LIMIT 20) ORDER BY rowid DESC LIMIT 150) ORDER BY created_at ASC"))?;
        Ok(stmt
            .query_map(params![live, selected], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn save(&self, r: &AiRequest) -> Result<()> {
        self.connect()?.execute("UPDATE ai_requests SET status=?2,answer=?3,error=?4,progress=?5,finish_reason=?6,tool_trace=?7,updated_at=?8 WHERE id=?1 AND status IN ('queued','running','streaming','tools')",params![r.id,r.status,r.answer,r.error,r.progress,r.finish_reason,r.tool_trace.to_string(),now_ms()])?;
        Ok(())
    }
    pub fn history(&self, request: &AiRequest) -> Result<Vec<Value>> {
        let db = self.connect()?;
        let mut stmt=db.prepare("SELECT question,answer,anchor_clock FROM (SELECT question,answer,anchor_clock,rowid AS seq FROM ai_requests WHERE match_id=?1 AND status='completed' AND anchor_packet_id<=?3 AND coalesce(history_end_packet_id,anchor_packet_id)<=?3 AND rowid<(SELECT rowid FROM ai_requests WHERE id=?2) ORDER BY rowid DESC LIMIT 10) ORDER BY seq ASC")?;
        let pairs = stmt
            .query_map(
                params![
                    request.match_id,
                    request.retry_of.as_deref().unwrap_or(&request.id),
                    request.anchor_packet_id
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<f64>>(2)?,
                    ))
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(pairs
            .into_iter()
            .flat_map(|(q, a, clock)| {
                let q = match clock {
                    Some(t) => format!("[Previous snapshot, game clock {t} s] {q}"),
                    None => q,
                };
                [
                    json!({"role":"user","content":q}),
                    json!({"role":"assistant","content":a}),
                ]
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    fn fixture() -> Result<(tempfile::TempDir, Store, AiDb, i64)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("matches.sqlite3");
        let mut store = Store::open(&path)?;
        let id=store.append(&json!({"map":{"matchid":"123","clock_time":10},"player":{"steamid":"76561198000000000","kills":1},"hero":{"name":"npc_dota_hero_axe"}}),100)?;
        let db = AiDb::new(path)?;
        Ok((dir, store, db, id))
    }
    #[test]
    fn requests_are_idempotent_and_retry_keeps_original_snapshot() -> Result<()> {
        let (_dir, mut store, db, match_id) = fixture()?;
        let key = uuid::Uuid::new_v4().to_string();
        let mut first = db.create(Some(match_id), "question", "model", None, Some(&key), None)?;
        assert_eq!(
            db.create(Some(match_id), "question", "model", None, Some(&key), None)?
                .id,
            first.id
        );
        first.status = "completed".into();
        first.answer = "answer".into();
        db.save(&first)?;
        store.append(&json!({"map":{"matchid":"123","clock_time":20},"player":{"steamid":"76561198000000000","kills":99}}),200)?;
        let retry = db.create(
            Some(match_id),
            "question",
            "model",
            Some(&first.id),
            None,
            None,
        )?;
        assert_eq!(retry.anchor_packet_id, first.anchor_packet_id);
        assert_ne!(retry.id, first.id);
        assert!(db.history(&retry)?.is_empty());
        let context =
            crate::ai_tools::local(&db, &retry, "state_at", &json!({"clock_seconds":20}))?;
        assert_eq!(context["state"]["player"]["kills"], 1);
        Ok(())
    }
    #[test]
    fn partial_output_survives_restart_and_terminal_state_cannot_regress() -> Result<()> {
        let (_dir, _store, db, match_id) = fixture()?;
        let mut r = db.create(Some(match_id), "question", "model", None, None, None)?;
        r.status = "streaming".into();
        r.answer = "partial".into();
        db.save(&r)?;
        let reopened = AiDb::new(db.path.clone())?;
        let recovered = reopened.get(&r.id)?;
        assert_eq!(recovered.status, "interrupted");
        assert_eq!(recovered.answer, "partial");
        assert!(recovered.error.is_some());
        db.save(&r)?;
        assert_eq!(db.get(&r.id)?.status, "interrupted");
        Ok(())
    }

    #[test]
    fn chat_metrics_match_the_pinned_snapshot_even_after_new_observations() -> Result<()> {
        use crate::ai_tools::{local, prompt_snapshot};
        use crate::overlay_metrics::PlayerTracker;
        let (_dir, mut store, db, id) = fixture()?;
        let mut tracker = PlayerTracker::default();
        let mut expected = Value::Null;
        for clock in 11..=21 {
            let raw = json!({"map":{"matchid":"123","clock_time":clock},
                "player":{"steamid":"76561198000000000","gpm":250,"xpm":500},
                "hero":{"name":"npc_dota_hero_axe","alive":true,"mana":100+2*clock,"max_mana":350}});
            let measure = tracker.observe(id, &raw);
            measure.add_to_context(&mut expected);
            store.append(&raw, clock * 1000)?;
        }
        assert_eq!(expected["metrics"]["mana_regen"], 2.);
        assert_eq!(expected["metrics"]["mana_regen_estimated"], true);
        let mut question = db.create(Some(id), "q", "m", None, None, None)?;
        let pinned = local(&db, &question, "current_state", &json!({}))?;
        assert_eq!(
            prompt_snapshot(&pinned, true)["metrics"],
            expected["metrics"]
        );
        question.status = "completed".into();
        db.save(&question)?;
        let later = json!({"map":{"matchid":"123","clock_time":22},"player":{"steamid":"76561198000000000"},
            "hero":{"name":"npc_dota_hero_axe","alive":true,"mana_regen":50,"mana":200,"max_mana":500}});
        store.append(&later, 22000)?;
        let mut retry = db.create(Some(id), "q", "m", Some(&question.id), None, None)?;
        assert_eq!(
            local(&db, &retry, "current_state", &json!({}))?["metrics"],
            expected["metrics"]
        );
        retry.status = "completed".into();
        db.save(&retry)?;
        let mut archive = db.create(
            Some(id),
            "q2",
            "m",
            None,
            None,
            Some(ReviewCursor {
                packet_id: question.anchor_packet_id.unwrap(),
                requested_clock: Some(21.),
            }),
        )?;
        assert_eq!(
            local(&db, &archive, "current_state", &json!({}))?["metrics"],
            expected["metrics"]
        );
        let before = local(&db, &archive, "state_at", &json!({"clock_seconds":12}))?;
        assert_eq!(before["metrics"]["gpm"], 250.);
        assert!(before["metrics"].get("mana_regen").is_none());
        archive.status = "completed".into();
        db.save(&archive)?;
        Ok(())
    }

    #[test]
    fn teammate_context_is_live_on_submit_and_pinned_to_review_clock_and_retry() -> Result<()> {
        use crate::ai_tools::{local, prompt_snapshot};
        use crate::team_state::{TeamFrame, TeamMember, record};
        let (_dir, mut store, db, match_id) = fixture()?;
        let member = |clock: f64, cd: f64| {
            TeamMember {
            proximity_trend: None,
            nickname: "Purple".into(), endpoint_id: "peer-a".into(), stale:false,
            frame:TeamFrame::from_gsi(&json!({"map":{"matchid":"123","clock_time":clock},
                "player":{"steamid":"222","team_name":"radiant"},
                "hero":{"name":"npc_dota_hero_enigma","alive":true,"mana":500},
                "abilities":{"ability2":{"name":"enigma_black_hole","level":1,"ultimate":true,"cooldown":cd,"can_cast": cd == 0.0}}})).unwrap()
        }
        };
        let current = |r: &AiRequest| local(&db, r, "current_state", &json!({}));
        let available = |v: &Value| {
            v["teammates"][0]["abilities"][0]["availability"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        // A peer's state can arrive while the local GSI clock is still at 10.
        let mut live = db.create(
            Some(match_id),
            "q",
            "m",
            None,
            None,
            QuestionPoint::Live(vec![member(20.0, 165.0)]),
        )?;
        assert_eq!(
            available(&prompt_snapshot(&current(&live)?, true)),
            "Cooldown: 165 s"
        );
        live.status = "completed".into();
        db.save(&live)?;
        record(store.connection(), match_id, &member(13.0, 0.0), 130)?;
        record(store.connection(), match_id, &member(19.0, 165.0), 190)?;
        store.append(&json!({"map":{"matchid":"123","clock_time":15},"player":{"steamid":"76561198000000000"}}),150)?;
        let mut reviewed = db.create(
            Some(match_id),
            "q",
            "m",
            None,
            None,
            Some(ReviewCursor {
                packet_id: store.detail(match_id)?.packet_id,
                requested_clock: Some(15.0),
            }),
        )?;
        assert_eq!(available(&current(&reviewed)?), "Ready");
        assert_eq!(
            available(&local(
                &db,
                &reviewed,
                "state_at",
                &json!({"clock_seconds":20})
            )?),
            "Ready"
        );
        reviewed.status = "completed".into();
        db.save(&reviewed)?;
        // An observation arriving after the question at the same game clock cannot change a retry.
        record(
            store.connection(),
            match_id,
            &member(19.0, 0.0),
            reviewed.created_at + 1,
        )?;
        let retry = db.create(Some(match_id), "q", "m", Some(&reviewed.id), None, None)?;
        assert_eq!(available(&current(&retry)?), "Ready");
        assert_eq!(
            available(&local(
                &db,
                &retry,
                "state_at",
                &json!({"clock_seconds":20})
            )?),
            "Ready"
        );
        Ok(())
    }
    #[test]
    fn archive_cursor_bounds_all_tools_and_retries_to_the_selected_moment() -> Result<()> {
        use crate::ai_tools::local;
        let (_dir, mut store, db, match_id) = fixture()?;
        let first_packet = db.connect()?.query_row(
            "SELECT MIN(id) FROM gsi_packets WHERE match_id=?1",
            [match_id],
            |r| r.get(0),
        )?;
        let packet = |clock, kills| json!({"map":{"matchid":"123","clock_time":clock},"player":{"steamid":"76561198000000000","kills":kills}});
        store.append(&packet(20, 2), 200)?;
        let another = store.append(&json!({"map":{"matchid":"456","clock_time":10},"player":{"steamid":"76561198000000000"}}), 201)?;
        let cursor = ReviewCursor {
            packet_id: first_packet,
            requested_clock: Some(16.0),
        };
        assert!(
            db.create(Some(another), "q", "m", None, None, Some(cursor))
                .is_err()
        );
        let key = uuid::Uuid::new_v4().to_string();
        let mut review = db.create(Some(match_id), "q", "m", None, Some(&key), Some(cursor))?;
        assert_eq!(
            db.create(Some(match_id), "q", "m", None, Some(&key), Some(cursor))?
                .id,
            review.id
        );
        assert!(
            db.create(Some(match_id), "q", "m", None, Some(&key), None)
                .is_err()
        );
        assert_eq!(review.anchor_clock, Some(10.0));
        assert_eq!(review.history_end_packet_id, Some(first_packet));
        let selected = local(&db, &review, "current_state", &json!({}))?;
        assert_eq!(selected["clock_seconds"], 10.0);
        assert_eq!(selected["requested_clock_seconds"], 16.0);
        assert_eq!(
            local(&db, &review, "state_at", &json!({"clock_seconds":20}))?["state"]["player"]["kills"],
            1
        );
        assert_eq!(
            local(
                &db,
                &review,
                "match_timeline",
                &json!({"from_seconds":10,"to_seconds":20})
            )?["matching_packets"],
            1
        );
        let coverage = local(&db, &review, "match_summary", &json!({}))?;
        assert_eq!(coverage["observed_packets_at_anchor"], 1);
        assert_eq!(coverage["last_clock"], 10.0);
        review.status = "completed".into();
        db.save(&review)?;
        let mut ending = packet(30, 3);
        ending["map"]["win_team"] = json!("radiant");
        ending["player"]["team_name"] = json!("radiant");
        store.append(&ending, 300)?;
        let retry = db.create(Some(match_id), "q", "m", Some(&review.id), None, None)?;
        assert_eq!(retry.requested_clock, Some(16.0));
        assert_eq!(retry.anchor_packet_id, Some(first_packet));
        assert_eq!(retry.history_end_packet_id, Some(first_packet));
        assert_eq!(
            local(&db, &retry, "state_at", &json!({"clock_seconds":30}))?["clock_seconds"],
            10.0
        );
        let listed = local(&db, &retry, "find_matches", &json!({}))?;
        let summary = listed["matches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == match_id)
            .unwrap();
        assert_eq!(summary["result"], "Unknown");
        assert_eq!(summary["last_seen_ms"], 100);
        Ok(())
    }

    #[test]
    fn cursor_migration_preserves_existing_question_and_live_cutoff() -> Result<()> {
        let (_dir, _store, db, match_id) = fixture()?;
        let old = db.create(Some(match_id), "old", "m", None, None, None)?;
        db.connect()?.execute_batch(
            "ALTER TABLE ai_requests DROP COLUMN requested_clock;
            ALTER TABLE ai_requests DROP COLUMN anchor_clock;
            ALTER TABLE ai_requests DROP COLUMN history_end_packet_id;",
        )?;
        let reopened = AiDb::new(db.path.clone())?.get(&old.id)?;
        assert_eq!(reopened.question, "old");
        assert_eq!(reopened.anchor_clock, Some(10.0));
        assert_eq!(reopened.anchor_packet_id, old.anchor_packet_id);
        assert_eq!(reopened.history_end_packet_id, None);
        Ok(())
    }
    #[test]
    fn existing_v1_game_archive_is_preserved_during_upgrade() -> Result<()> {
        let (_dir, store, db, match_id) = fixture()?;
        drop(store);
        db.connect()?.execute_batch("PRAGMA user_version=1;")?;
        let upgraded = Store::open(&db.path)?;
        let ai = AiDb::new(db.path.clone())?;
        assert_eq!(upgraded.detail(match_id)?.summary.packets, 1);
        assert_eq!(upgraded.detail(match_id)?.latest["player"]["kills"], 1);
        assert_eq!(
            ai.connect()?
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
            3
        );
        Ok(())
    }
    #[test]
    fn persisted_dialogue_is_scoped_to_match_even_at_same_timestamp() -> Result<()> {
        let (_dir, mut store, db, match_id) = fixture()?;
        let mut first = db.create(Some(match_id), "first", "model", None, None, None)?;
        first.status = "completed".into();
        first.answer = "persisted".into();
        db.save(&first)?;
        let second = db.create(Some(match_id), "follow up", "model", None, None, None)?;
        assert_eq!(db.history(&second)?.len(), 2);
        let another=store.append(&json!({"map":{"matchid":"456","clock_time":10},"player":{"steamid":"76561198000000000"}}),200)?;
        let other = db.create(Some(another), "other game", "model", None, None, None)?;
        assert!(db.history(&other)?.is_empty());
        Ok(())
    }
}
