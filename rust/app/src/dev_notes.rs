//! Local playtest notes and durable delivery flags; independent of the recording schema.
use crate::model::{ReportDraft, ReviewCursor, now_ms};
use anyhow::{Context, Result, ensure};
pub use dk2b_report_types::DevNote;
use rusqlite::{Connection, OptionalExtension, params};

pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS dev_notes(
        id TEXT PRIMARY KEY, match_id INTEGER NOT NULL REFERENCES matches(id),
        packet_id INTEGER NOT NULL REFERENCES gsi_packets(id), clock REAL,
        comment TEXT NOT NULL, created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL,
        editing INTEGER NOT NULL DEFAULT 1);
        CREATE INDEX IF NOT EXISTS dev_notes_match ON dev_notes(match_id,created_ms);
        CREATE TABLE IF NOT EXISTS match_uploads(
        match_id INTEGER PRIMARY KEY REFERENCES matches(id), draft TEXT NOT NULL,
        status TEXT NOT NULL, updated_ms INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS automatic_uploads(
        match_id INTEGER PRIMARY KEY REFERENCES matches(id), draft TEXT NOT NULL,
        status TEXT NOT NULL, updated_ms INTEGER NOT NULL);",
    )?;
    // An interrupted editor is a saved note, never a reason to lose it or stall delivery.
    db.execute("UPDATE dev_notes SET editing=0 WHERE editing!=0", [])?;
    Ok(())
}
pub fn save(
    db: &Connection,
    id: &str,
    match_id: i64,
    clock: Option<f64>,
    comment: &str,
) -> Result<()> {
    ensure!(uuid::Uuid::parse_str(id).is_ok(), "Invalid note ID");
    ensure!(
        comment.len() <= 8192 && clock.is_none_or(f64::is_finite),
        "Invalid developer note"
    );
    let old: Option<(i64,)> = db
        .query_row("SELECT match_id FROM dev_notes WHERE id=?1", [id], |r| {
            Ok((r.get(0)?,))
        })
        .optional()?;
    if let Some((old_match,)) = old {
        ensure!(old_match == match_id, "Note belongs to another match");
        db.execute(
            "UPDATE dev_notes SET comment=?2,updated_ms=?3 WHERE id=?1",
            params![id, comment, now_ms()],
        )?;
    } else {
        let (packet_id, packet_clock): (i64, Option<f64>) = db.query_row(
            "SELECT id,game_clock FROM gsi_packets WHERE match_id=?1 AND (?2 IS NULL OR game_clock<=?2)
            ORDER BY CASE WHEN ?2 IS NULL THEN id ELSE game_clock END DESC,id DESC LIMIT 1", params![match_id, clock], |r| Ok((r.get(0)?, r.get(1)?)))
            .context("No recorded game state for this note")?;
        db.execute("INSERT INTO dev_notes(id,match_id,packet_id,clock,comment,created_ms,updated_ms) VALUES(?1,?2,?3,?4,?5,?6,?6)", params![id, match_id, packet_id, clock.or(packet_clock), comment, now_ms()])?;
    }
    Ok(())
}
pub fn delete(db: &Connection, id: &str) -> Result<()> {
    db.execute("DELETE FROM dev_notes WHERE id=?1", [id])?;
    Ok(())
}
pub fn finish(db: &Connection, id: &str) -> Result<()> {
    db.execute(
        "UPDATE dev_notes SET editing=0,updated_ms=?2 WHERE id=?1",
        params![id, now_ms()],
    )?;
    Ok(())
}
pub fn notes(db: &Connection, match_id: i64) -> Result<Vec<DevNote>> {
    // Legacy read-only report databases might predate the feature.
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='dev_notes')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(vec![]);
    }
    let mut query = db.prepare("SELECT id,match_id,packet_id,clock,comment,created_ms FROM dev_notes WHERE match_id=?1 ORDER BY created_ms,id")?;
    Ok(query
        .query_map([match_id], |r| {
            Ok(DevNote {
                id: r.get(0)?,
                match_id: r.get(1)?,
                packet_id: r.get(2)?,
                clock: r.get(3)?,
                comment: r.get(4)?,
                created_ms: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn uploads(db: &Connection) -> Result<std::collections::HashMap<i64, String>> {
    let mut query = db.prepare("SELECT match_id,status FROM match_uploads")?;
    Ok(query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn delivery(db: &Connection, draft: &ReportDraft, status: &str) -> Result<()> {
    db.execute("UPDATE automatic_uploads SET status=?2,updated_ms=?3 WHERE json_extract(draft,'$.report_id')=?1",params![draft.report_id,status,now_ms()])?;
    db.execute("INSERT INTO match_uploads(match_id,draft,status,updated_ms) VALUES(?1,?2,?3,?4)
        ON CONFLICT(match_id) DO UPDATE SET draft=excluded.draft,status=excluded.status,updated_ms=excluded.updated_ms
        WHERE match_uploads.status!='sent' OR excluded.status='sent'",
        params![draft.match_id, serde_json::to_string(draft)?, status, now_ms()])?;
    Ok(())
}
pub fn next_auto(db: &Connection, now: i64) -> Result<Option<ReportDraft>> {
    let mut query = db.prepare(
        "SELECT m.id,u.draft FROM matches m
        LEFT JOIN automatic_uploads u ON u.match_id=m.id
        WHERE m.result IN ('Win','Loss') AND m.last_seen<?1-5000
        AND EXISTS(SELECT 1 FROM dev_notes n WHERE n.match_id=m.id)
        AND NOT EXISTS(SELECT 1 FROM dev_notes n WHERE n.match_id=m.id AND n.updated_ms>?1-5000)
        AND NOT EXISTS(SELECT 1 FROM dev_notes n WHERE n.match_id=m.id AND n.editing!=0)
        AND (u.match_id IS NULL OR (u.status!='sent' AND u.updated_ms<?1-30000))
        ORDER BY m.last_seen LIMIT 1",
    )?;
    let row = query
        .query_row([now], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .optional()?;
    let Some((match_id, previous)) = row else {
        return Ok(None);
    };
    if let Some(json) = previous {
        return Ok(Some(serde_json::from_str(&json)?));
    }
    let note = notes(db, match_id)?
        .into_iter()
        .next()
        .context("Developer note disappeared")?;
    let draft = ReportDraft {
        report_id: uuid::Uuid::new_v4().to_string(),
        match_id,
        cursor: ReviewCursor {
            packet_id: note.packet_id,
            requested_clock: note.clock,
        },
        comment: "Developer playtest notes".into(),
        include_chat: false,
    };
    db.execute(
        "INSERT INTO automatic_uploads(match_id,draft,status,updated_ms) VALUES(?1,?2,'queued',?3)",
        params![match_id, serde_json::to_string(&draft)?, now],
    )?;
    Ok(Some(draft))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn archive() -> (crate::store::Store, tempfile::TempDir, i64) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = crate::store::Store::open(&dir.path().join("matches.sqlite3")).unwrap();
        let raw = json!({"provider":{"appid":570},"map":{"matchid":"100","clock_time":20},"player":{"steamid":"76561198000000000","activity":"playing","team_name":"radiant"},"hero":{"name":"npc_dota_hero_axe"}});
        let id = store.append(&raw, 1000).unwrap();
        (store, dir, id)
    }
    #[test]
    fn notes_freeze_the_clicked_moment_survive_restart_and_cancel_cleanly() {
        let (store, dir, match_id) = archive();
        let id = uuid::Uuid::new_v4().to_string();
        save(store.connection(), &id, match_id, Some(20.), "").unwrap();
        save(
            store.connection(),
            &id,
            match_id,
            Some(200.),
            "Комментарий β",
        )
        .unwrap();
        let note = notes(store.connection(), match_id).unwrap().remove(0);
        assert_eq!(note.clock, Some(20.));
        assert_eq!(note.comment, "Комментарий β");
        let report = crate::report_export::export(
            &dir.path().join("matches.sqlite3"),
            match_id,
            ReviewCursor {
                packet_id: note.packet_id,
                requested_clock: note.clock,
            },
            &uuid::Uuid::new_v4().to_string(),
            "test",
            false,
        )
        .unwrap();
        assert_eq!(report.timeline["notes"][0]["comment"], "Комментарий β");
        drop(store);
        let store = crate::store::Store::open(&dir.path().join("matches.sqlite3")).unwrap();
        assert_eq!(notes(store.connection(), match_id).unwrap(), vec![note]);
        delete(store.connection(), &id).unwrap();
        assert!(notes(store.connection(), match_id).unwrap().is_empty());
    }
    #[test]
    fn auto_reports_require_a_finished_match_and_closed_note_and_keep_retry_identity() {
        let (store, _dir, match_id) = archive();
        let db = store.connection();
        let id = uuid::Uuid::new_v4().to_string();
        save(db, &id, match_id, Some(20.), "").unwrap();
        let future = now_ms() + 60_000;
        assert!(next_auto(db, future).unwrap().is_none());
        db.execute("UPDATE matches SET result='Win' WHERE id=?1", [match_id])
            .unwrap();
        assert!(
            next_auto(db, future).unwrap().is_none(),
            "Open editor must not auto-upload"
        );
        finish(db, &id).unwrap();
        let draft = next_auto(db, future).unwrap().unwrap();
        assert!(!draft.include_chat);
        delivery(db, &draft, "failed").unwrap();
        let retry = next_auto(db, future).unwrap().unwrap();
        assert_eq!(retry, draft);
        delivery(db, &draft, "sent").unwrap();
        assert_eq!(uploads(db).unwrap()[&match_id], "sent");
        assert!(next_auto(db, future).unwrap().is_none());
        delivery(db, &draft, "failed").unwrap();
        assert_eq!(uploads(db).unwrap()[&match_id], "sent");
    }
}
