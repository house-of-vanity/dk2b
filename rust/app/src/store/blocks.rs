//! Version 3 packet storage. Metadata rows and packet IDs never move.
use anyhow::{Result, ensure};
use buddy_report_blocks as codec;
use rusqlite::{
    Connection, OptionalExtension, TransactionBehavior, functions::FunctionFlags, params,
};
use std::sync::Mutex;

pub fn initialize(db: &Connection) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS gsi_packet_blocks(
        id INTEGER PRIMARY KEY AUTOINCREMENT,match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
        session_id INTEGER NOT NULL REFERENCES capture_sessions(id) ON DELETE CASCADE,
        codec INTEGER NOT NULL,packet_count INTEGER NOT NULL,raw_bytes INTEGER NOT NULL,data BLOB NOT NULL);
        CREATE INDEX IF NOT EXISTS gsi_blocks_match ON gsi_packet_blocks(match_id);
        CREATE TABLE IF NOT EXISTS match_review_index(
        match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
        version INTEGER NOT NULL,head INTEGER NOT NULL,plans INTEGER NOT NULL,events INTEGER NOT NULL,
        body TEXT NOT NULL);")?;
    let has = |column: &str| -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('gsi_packets') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )
    };
    if !has("block_id")? {
        tx.execute_batch(
            "ALTER TABLE gsi_packets ADD COLUMN block_id INTEGER REFERENCES gsi_packet_blocks(id);",
        )?;
    }
    if !has("block_slot")? {
        tx.execute_batch("ALTER TABLE gsi_packets ADD COLUMN block_slot INTEGER;")?;
    }
    if !has("pack_version")? {
        tx.execute_batch(
            "ALTER TABLE gsi_packets ADD COLUMN pack_version INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    tx.execute_batch("CREATE INDEX IF NOT EXISTS gsi_pending_pack ON gsi_packets(match_id,session_id,id) WHERE pack_version=1 AND block_id IS NULL;
        PRAGMA user_version=3;")?;
    tx.commit()?;
    Ok(())
}
/// An explicit TEMP read view makes existing JSON expressions work for both legacy TEXT and
/// compressed rows, without a new SQL query for each consumer. No view is
/// created on older/synthetic schemas; the physical table remains available for schema changes.
pub fn install_reader(db: &Connection) -> Result<()> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='gsi_packet_blocks')",[],|r|r.get(0))?;
    let installed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM temp.sqlite_schema WHERE type='view' AND name='gsi_packets_read')",[],|r|r.get(0))?;
    if installed {
        return Ok(());
    }
    if !exists {
        let table:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='gsi_packets')",[],|r|r.get(0))?;
        if table {
            db.execute_batch("CREATE TEMP VIEW IF NOT EXISTS gsi_packets_read AS SELECT * FROM main.gsi_packets;")?;
        }
        return Ok(());
    }
    let cache = Mutex::new(None::<(i64, Vec<String>)>);
    db.create_scalar_function(
        "buddy_unpack_snapshot",
        4,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        move |ctx| {
            let id: i64 = ctx.get(0)?;
            let version: i64 = ctx.get(1)?;
            let slot: usize = ctx
                .get::<i64>(2)?
                .try_into()
                .map_err(|_| error("Invalid snapshot slot"))?;
            if version != codec::VERSION {
                return Err(error("Unknown snapshot codec"));
            }
            let mut cache = cache.lock().map_err(|_| error("Snapshot cache poisoned"))?;
            if cache.as_ref().is_none_or(|(key, _)| *key != id) {
                let data = ctx
                    .get_raw(3)
                    .as_blob()
                    .map_err(|_| error("Missing compressed block"))?;
                let packets = codec::decode(data).map_err(|e| error(&format!("{e:#}")))?;
                *cache = Some((id, packets));
            }
            cache
                .as_ref()
                .and_then(|(_, p)| p.get(slot))
                .cloned()
                .ok_or_else(|| error("Snapshot slot out of bounds"))
        },
    )?;
    db.execute_batch("CREATE TEMP VIEW IF NOT EXISTS gsi_packets_read AS
        SELECT p.id,p.match_id,p.session_id,p.received_at,p.provider_timestamp,p.game_clock,
          CASE WHEN p.block_id IS NULL THEN p.raw_json ELSE buddy_unpack_snapshot(p.block_id,b.codec,p.block_slot,b.data) END AS raw_json,
          p.block_id,p.block_slot,p.pack_version
        FROM main.gsi_packets p LEFT JOIN main.gsi_packet_blocks b ON b.id=p.block_id;")?;
    Ok(())
}
fn error(s: &str) -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(Box::new(std::io::Error::other(s.to_owned())))
}
struct Pending {
    id: i64,
    raw: String,
}
/// Pack one bounded group, outside the write transaction until compression
/// and exact round trip succeed. The last minute is left hot during a match.
/// Closed sessions also pack the remaining partial block.
pub fn pack_one(db: &mut Connection, now: i64) -> Result<bool> {
    let cutoff = now.saturating_sub(60_000);
    let next:Option<(i64,i64,bool)>=db.query_row("SELECT p.match_id,p.session_id,s.ended_at IS NOT NULL FROM main.gsi_packets p
        JOIN capture_sessions s ON s.id=p.session_id
        WHERE p.pack_version=1 AND p.block_id IS NULL AND octet_length(p.raw_json)<=16777206 AND (s.ended_at IS NOT NULL OR p.received_at<=?1)
        GROUP BY p.match_id,p.session_id HAVING COUNT(*)>=64 OR s.ended_at IS NOT NULL ORDER BY MIN(p.id) LIMIT 1",[cutoff],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((match_id, session_id, closed)) = next else {
        return Ok(false);
    };
    let mut stmt=db.prepare("SELECT id,raw_json FROM main.gsi_packets WHERE match_id=?1 AND session_id=?2
        AND pack_version=1 AND block_id IS NULL AND octet_length(raw_json)<=16777206 AND (?3 OR received_at<=?4) ORDER BY id LIMIT 64")?;
    let mut rows = stmt.query(params![match_id, session_id, closed, cutoff])?;
    let mut pending = Vec::new();
    let mut size = 6;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(1)?;
        if raw.len() + 10 > codec::MAX_RAW_BYTES {
            break;
        }
        if !pending.is_empty() && size + raw.len() + 4 > codec::TARGET_BYTES {
            break;
        }
        size += raw.len() + 4;
        pending.push(Pending {
            id: row.get(0)?,
            raw,
        });
    }
    drop(rows);
    drop(stmt);
    if pending.is_empty() {
        return Ok(false);
    }
    let packed = codec::encode(pending.iter().map(|p| p.raw.as_str()))?;
    let decoded = codec::decode(&packed)?;
    ensure!(
        decoded
            .iter()
            .map(String::as_str)
            .eq(pending.iter().map(|p| p.raw.as_str())),
        "Lossless block validation failed"
    );
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Retention or a concurrent writer may have removed the source session.
    let present: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM capture_sessions WHERE id=?1 AND match_id=?2)",
        params![session_id, match_id],
        |r| r.get(0),
    )?;
    if !present {
        return Ok(false);
    }
    tx.execute("INSERT INTO main.gsi_packet_blocks(match_id,session_id,codec,packet_count,raw_bytes,data) VALUES(?1,?2,?3,?4,?5,?6)",
        params![match_id,session_id,codec::VERSION,pending.len() as i64,size as i64,packed])?;
    let block = tx.last_insert_rowid();
    for (slot, p) in pending.iter().enumerate() {
        let updated=tx.execute("UPDATE main.gsi_packets SET block_id=?1,block_slot=?2,raw_json='{}' WHERE id=?3 AND match_id=?4 AND session_id=?5 AND block_id IS NULL AND raw_json=?6",
            params![block,slot as i64,p.id,match_id,session_id,p.raw])?;
        ensure!(updated == 1, "Snapshot changed during block compaction");
    }
    tx.commit()?;
    Ok(true)
}
/// Actual stored payload size, not the expanded JSON byte count.
pub fn stored_bytes(db: &Connection, id: i64) -> Result<u64> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='gsi_packet_blocks')",[],|r|r.get(0))?;
    if !exists {
        return Ok(db.query_row("SELECT COALESCE(SUM(octet_length(raw_json)),0) FROM main.gsi_packets WHERE match_id=?1",[id],|r|r.get(0))?);
    }
    Ok(db.query_row("SELECT
        (SELECT COALESCE(SUM(octet_length(raw_json)),0) FROM main.gsi_packets WHERE match_id=?1 AND block_id IS NULL)
        +(SELECT COALESCE(SUM(octet_length(data)),0) FROM main.gsi_packet_blocks WHERE match_id=?1)",[id],|r|r.get(0))?)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_lossless_replay_and_legacy_rows() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("PRAGMA foreign_keys=ON;CREATE TABLE matches(id INTEGER PRIMARY KEY);INSERT INTO matches VALUES(1);
      CREATE TABLE capture_sessions(id INTEGER PRIMARY KEY,match_id INTEGER,ended_at INTEGER);INSERT INTO capture_sessions VALUES(1,1,1);
      CREATE TABLE gsi_packets(id INTEGER PRIMARY KEY,match_id INTEGER,session_id INTEGER,received_at INTEGER,provider_timestamp INTEGER,game_clock REAL,raw_json TEXT NOT NULL);")?;
        initialize(&db)?;
        install_reader(&db)?;
        let mut db = db;
        for i in 1..=65 {
            let raw = format!(r#"{{"n":{i},"repeat":"{}"}}"#, "x".repeat(1000));
            db.execute("INSERT INTO main.gsi_packets(id,match_id,session_id,received_at,game_clock,raw_json,pack_version) VALUES(?1,1,1,?1,?1,?2,?3)",params![i,raw,i64::from(i>1)])?;
        }
        let read = |db: &Connection| {
            db.prepare("SELECT raw_json FROM gsi_packets_read ORDER BY id")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        };
        let original = read(&db)?;
        let before = stored_bytes(&db, 1)?;
        assert!(pack_one(&mut db, 100000)?);
        assert!(!pack_one(&mut db, 100000)?);
        assert_eq!(read(&db)?, original);
        assert!(stored_bytes(&db, 1)? < before / 10);
        assert_eq!(
            db.query_row(
                "SELECT json_extract(raw_json,'$.n') FROM gsi_packets_read WHERE id=65",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            65
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM main.gsi_packets WHERE block_id IS NULL",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    }
}

pub const REVIEW_VERSION: i64 = dota_review::report::INDEX_VERSION as i64;
type ReviewKey = (i64, i64, i64);
fn review_key(db: &Connection, id: i64) -> Result<ReviewKey> {
    Ok(db.query_row("SELECT
        (SELECT COALESCE(MAX(id),0) FROM main.gsi_packets WHERE match_id=?1),
        (SELECT COUNT(*) FROM recorded_overlay_plans WHERE match_id=?1),
        (SELECT COUNT(*) FROM match_kill_events WHERE match_id=?1)+1000000*(SELECT COUNT(*) FROM match_scoreboard_slots WHERE match_id=?1)",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)
}
pub fn closed(db: &Connection, id: i64) -> Result<bool> {
    Ok(db.query_row("SELECT (EXISTS(SELECT 1 FROM matches WHERE id=?1 AND result IN ('Win','Loss')) OR NOT EXISTS(SELECT 1 FROM capture_sessions WHERE match_id=?1 AND ended_at IS NULL))",[id],|r|r.get(0))?)
}
pub fn ready(db: &Connection, id: i64) -> Result<bool> {
    let key = review_key(db, id)?;
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM match_review_index WHERE match_id=?1 AND version=?2 AND head=?3 AND plans=?4 AND events=?5)",params![id,REVIEW_VERSION,key.0,key.1,key.2],|r|r.get(0))?)
}
pub fn cached_review(db: &Connection, id: i64) -> Result<Option<dota_review::report::ReviewIndex>> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name='match_review_index' AND type='table')",[],|r|r.get(0))?;
    if !exists {
        return Ok(None);
    }
    let key = review_key(db, id)?;
    let row:Option<String>=db.query_row("SELECT body FROM match_review_index WHERE match_id=?1 AND version=?2 AND head=?3 AND plans=?4 AND events=?5",
        params![id,REVIEW_VERSION,key.0,key.1,key.2],|r|r.get(0)).optional()?;
    Ok(row.and_then(|s| serde_json::from_str(&s).ok()))
}
/// Precompute a finished recording's review on an independent WAL reader.
/// Never block ingestion or publish a stale index if another packet arrived.
#[cfg(test)]
pub fn materialize_next(db: &mut Connection, path: &std::path::Path) -> Result<bool> {
    materialize_priority(db, path, None)
}
pub fn materialize_priority(
    db: &mut Connection,
    path: &std::path::Path,
    priority: Option<i64>,
) -> Result<bool> {
    let id:Option<i64>=db.query_row("SELECT m.id FROM matches m LEFT JOIN match_review_index r ON r.match_id=m.id
        WHERE (m.result IN ('Win','Loss') OR NOT EXISTS(SELECT 1 FROM capture_sessions s WHERE s.match_id=m.id AND s.ended_at IS NULL))
        AND EXISTS(SELECT 1 FROM main.gsi_packets p WHERE p.match_id=m.id)
        AND (r.match_id IS NULL OR r.version<>?1 OR r.head<>(SELECT COALESCE(MAX(id),0) FROM main.gsi_packets WHERE match_id=m.id)
          OR r.plans<>(SELECT COUNT(*) FROM recorded_overlay_plans WHERE match_id=m.id)
          OR r.events<>(SELECT COUNT(*) FROM match_kill_events WHERE match_id=m.id)+1000000*(SELECT COUNT(*) FROM match_scoreboard_slots WHERE match_id=m.id))
        ORDER BY CASE WHEN m.id=?2 THEN 0 ELSE 1 END,m.last_seen DESC LIMIT 1",params![REVIEW_VERSION,priority],|r|r.get(0)).optional()?;
    let Some(id) = id else { return Ok(false) };
    install_reader(db)?;
    crate::kill_events::ensure_indexed(db, id)?;
    let reader = super::Store::read_only(path)?;
    let read = reader.connection().unchecked_transaction()?;
    let key = review_key(&read, id)?;
    let index = reader.compute_review_index(id)?;
    read.commit()?;
    let body = serde_json::to_string(&index)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if review_key(&tx, id)? != key || key.0 == 0 {
        return Ok(false);
    }
    let closed:bool=tx.query_row("SELECT (EXISTS(SELECT 1 FROM matches WHERE id=?1 AND result IN ('Win','Loss')) OR NOT EXISTS(SELECT 1 FROM capture_sessions WHERE match_id=?1 AND ended_at IS NULL))",[id],|r|r.get(0))?;
    if !closed {
        return Ok(false);
    }
    tx.execute("INSERT INTO match_review_index(match_id,version,head,plans,events,body) VALUES(?1,?2,?3,?4,?5,?6)
       ON CONFLICT(match_id) DO UPDATE SET version=excluded.version,head=excluded.head,plans=excluded.plans,events=excluded.events,body=excluded.body",
       params![id,REVIEW_VERSION,key.0,key.1,key.2,body])?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
#[test]
fn materialized_review_is_reused_and_invalidated_after_new_packet() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("matches.db");
    let mut store = super::Store::open(&path)?;
    let raw = serde_json::json!({"map":{"matchid":"1234","clock_time":30},"player":{"steamid":"76561197960265729","team_name":"radiant","gold":100,"gpm":450},"hero":{"name":"npc_dota_hero_sniper","alive":true,"xpos":1,"ypos":0}});
    let id = store.append(&raw, 1000)?;
    store.close_sessions("test complete")?;
    let preview = store.detail_for_ui(id, None)?;
    assert!(preview.analytics_pending);
    assert!(preview.graphs.is_empty());
    assert_eq!(preview.latest["player"]["gold"], 100);
    let mut writer = Connection::open(&path)?;
    writer.execute_batch("PRAGMA foreign_keys=ON")?;
    assert!(materialize_next(&mut writer, &path)?);
    let read = super::Store::read_only(&path)?;
    assert_eq!(
        cached_review(read.connection(), id)?.unwrap().graphs[0].gold,
        Some(100.)
    );
    let ready = read.detail_for_ui(id, None)?;
    assert!(!ready.analytics_pending);
    assert_eq!(ready.graphs[0].gold, Some(100.));
    assert!(!materialize_next(&mut writer, &path)?);
    let mut next = raw;
    next["map"]["clock_time"] = serde_json::json!(35);
    next["player"]["gold"] = serde_json::json!(200);
    assert_eq!(store.append(&next, 2000)?, id);
    assert!(cached_review(read.connection(), id)?.is_none());
    store.close_sessions("test complete")?;
    assert!(materialize_next(&mut writer, &path)?);
    assert_eq!(
        cached_review(read.connection(), id)?
            .unwrap()
            .graphs
            .last()
            .unwrap()
            .gold,
        Some(200.)
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn export_packed_match_preserves_snapshot_and_receipt_payload() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("matches.db");
    let mut store = super::Store::open(&path)?;
    let mut id = 0;
    for i in 1..=70 {
        let raw = serde_json::json!({"map":{"matchid":"1234","clock_time":i},"player":{"steamid":"76561197960265729","team_name":"radiant","gold":100+i},"hero":{"name":"npc_dota_hero_sniper","alive":true,"xpos":i,"ypos":0}});
        id = store.append(&raw, i * 1000)?;
    }
    store.close_sessions("test complete")?;
    let last = store.detail(id)?.packet_id;
    let mut db = Connection::open(&path)?;
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    while pack_one(&mut db, 999999)? {}
    let report = crate::report_export::export(
        &path,
        id,
        crate::model::ReviewCursor {
            packet_id: last,
            requested_clock: Some(70.),
        },
        &uuid::Uuid::new_v4().to_string(),
        "packed fixture",
        false,
    )?;
    assert_eq!(report.packets.len(), 70);
    assert_eq!(report.selected().unwrap().state()?["player"]["gold"], 170);
    let bytes = dk2b_report_wire::encode(&report)?;
    let decoded = dk2b_report_wire::decode(&bytes)?;
    assert_eq!(decoded.packets.len(), 70);
    for (a, b) in report.packets.iter().zip(decoded.packets.iter()) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.raw.get(), b.raw.get());
    }
    Ok(())
}
