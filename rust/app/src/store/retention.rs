use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

fn pages(db: &Connection) -> Result<(u64, u64)> {
    Ok(db.query_row(
        "SELECT page_size*page_count, page_size*(page_count-freelist_count)
        FROM pragma_page_size, pragma_page_count, pragma_freelist_count",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn exists(db: &Connection, table: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
        [table],
        |r| r.get(0),
    )
}

/// One transaction per match; the recorder and a changed limit get a turn between matches.
/// Page accounting includes the committed WAL view and excludes pages SQLite can reuse.
pub(crate) fn step(db: &mut Connection, limit: u64) -> Result<bool> {
    let (allocated, used) = pages(db)?;
    if allocated <= limit {
        return Ok(false);
    }
    if used <= limit {
        let incremental: i64 = db.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        if incremental == 2 {
            db.execute_batch("PRAGMA incremental_vacuum(8192)")?;
        } else {
            let active: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM capture_sessions WHERE ended_at IS NULL)",
                [],
                |r| r.get(0),
            )?;
            if active {
                return Ok(false);
            }
            // Legacy files need a one-time rebuild to release their free pages to the OS.
            db.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM")?;
        }
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        return Ok(pages(db)?.0 < allocated);
    }

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(id) = oldest(&tx)? else {
        return Ok(false);
    };
    erase(&tx, id)?;
    tx.commit()?;
    Ok(true)
}

fn oldest(db: &Connection) -> Result<Option<i64>> {
    Ok(db.query_row("SELECT id FROM matches m WHERE NOT EXISTS(SELECT 1 FROM capture_sessions s WHERE s.match_id=m.id AND s.ended_at IS NULL) ORDER BY first_seen,id LIMIT 1", [], |r| r.get(0)).optional()?)
}

fn erase(tx: &Connection, id: i64) -> Result<()> {
    tx.execute("INSERT INTO history_watermark(singleton,last_id) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET last_id=MAX(last_id,excluded.last_id)", [id])?;
    // Keep foreign keys enabled. These child indexes also bound the cost of deleting
    // many packet IDs while other games still contain references to their own packets.
    for (table, column) in [
        ("ai_requests", "anchor_packet_id"),
        ("ai_requests", "history_end_packet_id"),
        ("dev_notes", "packet_id"),
        ("recorded_overlay_plans", "packet_id"),
        ("replay_simulations", "packet_id"),
        ("match_kill_events", "first_packet_id"),
    ] {
        if exists(tx, table)? {
            tx.execute_batch(&format!(
                "CREATE INDEX IF NOT EXISTS retention_{table}_{column} ON {table}({column})"
            ))?;
        }
    }
    if exists(tx, "ai_question_team")? {
        tx.execute("DELETE FROM ai_question_team WHERE request_id IN (SELECT id FROM ai_requests WHERE match_id=?1)", [id])?;
    }
    for table in [
        "ai_requests",
        "teammate_heads",
        "teammate_changes",
        "dev_notes",
        "match_uploads",
        "automatic_uploads",
        "recorded_overlay_plans",
        "replay_simulations",
        "match_kill_events",
        "tavern_intervals",
        "overlay_plans",
        "match_references",
        "draft_rosters",
        "gsi_packets",
        "capture_sessions",
    ] {
        if exists(tx, table)? {
            tx.execute(&format!("DELETE FROM main.{table} WHERE match_id=?1"), [id])?;
        }
    }
    tx.execute("DELETE FROM matches WHERE id=?1", [id])?;
    Ok(())
}

pub(crate) fn preview(path: &std::path::Path, limit: u64) -> Result<Vec<i64>> {
    let source = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let snapshot = source.unchecked_transaction()?;
    if pages(&snapshot)?.1 <= limit || oldest(&snapshot)?.is_none() {
        return Ok(Vec::new());
    }
    // A consistent disposable SQLite copy lets the live recorder keep writing while
    // we measure the actual page reclamation of the prospective deletions.
    let temp = tempfile::tempdir()?;
    let mut scratch = Connection::open(temp.path().join("preview.sqlite3"))?;
    {
        let copy = rusqlite::backup::Backup::new(&snapshot, &mut scratch)?;
        copy.run_to_completion(2048, std::time::Duration::from_millis(2), None)?;
    }
    snapshot.commit()?;
    scratch
        .execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF")?;
    let tx = scratch.transaction()?;
    let mut ids = Vec::new();
    while pages(&tx)?.1 > limit {
        let Some(id) = oldest(&tx)? else { break };
        erase(&tx, id)?;
        ids.push(id);
    }
    tx.commit()?;
    Ok(ids)
}

/// If new data changed the number or identity of candidate matches, roll everything back.
pub(crate) fn confirm(db: &Connection, limit: u64, approved: &[i64]) -> Result<bool> {
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    for &id in approved {
        if pages(&tx)?.1 <= limit || oldest(&tx)? != Some(id) {
            return Ok(false);
        }
        erase(&tx, id)?;
    }
    if pages(&tx)?.1 > limit && oldest(&tx)?.is_some() {
        return Ok(false);
    }
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_counts_exact_evictions_cancel_is_read_only_and_changed_plan_rolls_back() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("matches.sqlite3");
        let mut store = super::super::Store::open(&path)?;
        let packet = |id: &str| serde_json::json!({"map":{"matchid":id,"clock_time":1.0},"player":{"steamid":"5","team_name":"radiant"},"hero":{"name":"npc_dota_hero_axe"},"payload":"x".repeat(380_000)});
        let first = store.append(&packet("984"), 1000)?;
        let second = store.append(&packet("235"), 2000)?;
        let live = store.append(&packet("468"), 3000)?;
        let db = store.connection();
        let limit = pages(db)?.1 - 460_000;
        let ids = preview(&path, limit)?;
        assert_eq!(ids, vec![first, second]);
        assert_eq!(store.list()?.len(), 3);
        assert!(!confirm(db, limit, &[first])?);
        assert_eq!(store.list()?.len(), 3);
        assert!(confirm(db, limit, &ids)?);
        assert_eq!(
            store.list()?.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![live]
        );
        assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
        let mut maint = Connection::open(&path)?;
        while step(&mut maint, limit)? {}
        assert!(pages(&maint)?.0 <= limit);
        assert!(!step(&mut maint, 1)?, "never evict the active match");
        Ok(())
    }
}
