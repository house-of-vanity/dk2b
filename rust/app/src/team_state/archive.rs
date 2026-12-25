use super::{STALE_AFTER_MS, TeamDelta, TeamFrame, TeamMember, merge};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::Value;
use std::collections::BTreeMap;

const CHECKPOINT_INTERVAL: i64 = 32;

/// Recompute the short distance trend at the cursor, independently of the
/// order in which the viewer opens or seeks through an existing recording.
pub fn proximity_at(
    db: &Connection,
    match_id: i64,
    cursor: f64,
    local: &Value,
    members: &mut [TeamMember],
) -> Result<()> {
    if members.is_empty() {
        return Ok(());
    }
    crate::store::blocks::install_reader(db)?;
    let mut windows: Vec<_> = members
        .iter()
        .map(|_| super::proximity::Samples::default())
        .collect();
    let mut point = db.prepare_cached("SELECT game_clock,raw_json FROM gsi_packets_read
        WHERE match_id=?1 AND game_clock BETWEEN ?2-2 AND ?2 ORDER BY game_clock DESC,id DESC LIMIT 1")?;
    for seconds in [6., 4., 2.] {
        let t = cursor - seconds;
        let packet = point
            .query_row(params![match_id, t], |r| {
                Ok((r.get::<_, f64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        let Some((observed, json)) = packet else {
            continue;
        };
        let raw: Value = serde_json::from_str(&json)?;
        let peers = history_at(db, match_id, observed)?;
        for (window, member) in windows.iter_mut().zip(members.iter()) {
            if let Some(peer) = peers.iter().find(|p| {
                !p.stale
                    && p.endpoint_id == member.endpoint_id
                    && p.frame.same_player(&member.frame)
            }) {
                window.observe(observed, &raw, peer.frame.clock, &peer.frame.state);
            } else {
                *window = Default::default();
            }
        }
    }
    if let Some(clock) = local["map"]["clock_time"]
        .as_f64()
        .filter(|t| (cursor - t).abs() <= 3.)
    {
        for (mut window, member) in windows.into_iter().zip(members.iter_mut()) {
            if !member.stale {
                member.proximity_trend =
                    window.observe(clock, local, member.frame.clock, &member.frame.state);
            }
        }
    }
    Ok(())
}

pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS teammate_changes(
            id INTEGER PRIMARY KEY, match_id INTEGER NOT NULL REFERENCES matches(id),
            endpoint_id TEXT NOT NULL, clock REAL NOT NULL, received_ms INTEGER NOT NULL,
            observed_clock REAL NOT NULL, nickname TEXT NOT NULL, stale INTEGER NOT NULL,
            checkpoint INTEGER, body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS teammate_by_time
            ON teammate_changes(match_id,endpoint_id,clock DESC,id DESC);
        CREATE INDEX IF NOT EXISTS teammate_checkpoint ON teammate_changes(checkpoint,id);
        CREATE TABLE IF NOT EXISTS teammate_heads(
            match_id INTEGER NOT NULL REFERENCES matches(id), endpoint_id TEXT NOT NULL,
            checkpoint INTEGER NOT NULL REFERENCES teammate_changes(id), depth INTEGER NOT NULL,
            clock REAL NOT NULL, received_ms INTEGER NOT NULL, nickname TEXT NOT NULL,
            stale INTEGER NOT NULL, frame TEXT NOT NULL, PRIMARY KEY(match_id,endpoint_id)
        );",
    )?;
    Ok(())
}

struct Head {
    checkpoint: i64,
    depth: i64,
    clock: f64,
    received_ms: i64,
    nickname: String,
    stale: bool,
    frame: TeamFrame,
}

fn head(db: &Connection, match_id: i64, endpoint: &str) -> Result<Option<Head>> {
    let row = db
        .prepare_cached(
            "SELECT checkpoint,depth,clock,received_ms,nickname,stale,frame
         FROM teammate_heads WHERE match_id=?1 AND endpoint_id=?2",
        )?
        .query_row(params![match_id, endpoint], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get::<_, String>(6)?,
            ))
        })
        .optional()?;
    row.map(
        |(checkpoint, depth, clock, received_ms, nickname, stale, raw)| {
            Ok(Head {
                checkpoint,
                depth,
                clock,
                received_ms,
                nickname,
                stale,
                frame: serde_json::from_str(&raw)?,
            })
        },
    )
    .transpose()
}

/// The caller establishes the network member's identity and the local player's
/// match/team before recording. This is deliberately separate from GSI capture sessions.
pub fn record(db: &Connection, match_id: i64, member: &TeamMember, received_ms: i64) -> Result<()> {
    ensure!(member.frame.valid(), "Invalid teammate projection");
    // Acquire the writer before reading the patch baseline. With a deferred
    // transaction another GSI commit could invalidate that read snapshot.
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let prior = head(&tx, match_id, &member.endpoint_id)?;
    if prior
        .as_ref()
        .is_none_or(|p| !p.frame.same_player(&member.frame))
    {
        let matches: bool = tx
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM matches
            WHERE id=?1 AND dota_match_id=?2 AND account_id<>?3)",
            )?
            .query_row(
                params![
                    match_id,
                    member.frame.dota_match_id,
                    member.frame.account_id
                ],
                |r| r.get(0),
            )?;
        ensure!(
            matches,
            "Teammate observation belongs to a different recording or to the local player"
        );
    }
    write(
        &tx,
        match_id,
        member,
        member.frame.clock,
        received_ms,
        prior.as_ref(),
    )?;
    tx.commit()?;
    Ok(())
}

/// Store when we lost contact, retaining the source clock of the last real GSI.
pub fn record_stale(
    db: &Connection,
    match_id: i64,
    endpoint_id: &str,
    clock: f64,
    received_ms: i64,
) -> Result<()> {
    ensure!(clock.is_finite(), "Invalid disconnect clock");
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if let Some(prior) = head(&tx, match_id, endpoint_id)?
        && !prior.stale
    {
        let member = TeamMember {
            proximity_trend: None,
            endpoint_id: endpoint_id.to_owned(),
            nickname: prior.nickname.clone(),
            frame: prior.frame.clone(),
            stale: true,
        };
        write(
            &tx,
            match_id,
            &member,
            clock.max(prior.clock),
            received_ms,
            Some(&prior),
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn write(
    db: &Connection,
    match_id: i64,
    member: &TeamMember,
    clock: f64,
    received_ms: i64,
    prior: Option<&Head>,
) -> Result<()> {
    if prior.is_some_and(|p| {
        p.frame == member.frame
            && p.stale == member.stale
            && p.nickname == member.nickname
            && clock == p.clock
            && received_ms.saturating_sub(p.received_ms) < 10_000
    }) {
        return Ok(());
    }
    let delta = prior
        .filter(|p| p.depth + 1 < CHECKPOINT_INTERVAL)
        .and_then(|p| TeamDelta::between(&p.frame, &member.frame).map(|diff| (p, diff)));
    let full = serde_json::to_string(&member.frame)?;
    let (checkpoint, depth, body) = if let Some((p, delta)) = delta {
        (
            Some(p.checkpoint),
            p.depth + 1,
            serde_json::to_string(&delta.patch)?,
        )
    } else {
        (None, 0, full.clone())
    };

    db.prepare_cached(
        "INSERT INTO teammate_changes(match_id,endpoint_id,clock,received_ms,
        observed_clock,nickname,stale,checkpoint,body) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )?
    .execute(params![
        match_id,
        member.endpoint_id,
        clock,
        received_ms,
        member.frame.clock,
        member.nickname,
        member.stale,
        checkpoint,
        body
    ])?;
    let checkpoint = checkpoint.unwrap_or_else(|| db.last_insert_rowid());
    db.prepare_cached(
        "INSERT INTO teammate_heads(match_id,endpoint_id,checkpoint,depth,clock,
            received_ms,nickname,stale,frame) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
            ON CONFLICT(match_id,endpoint_id) DO UPDATE SET checkpoint=excluded.checkpoint,
            depth=excluded.depth,clock=excluded.clock,received_ms=excluded.received_ms,
            nickname=excluded.nickname,stale=excluded.stale,frame=excluded.frame",
    )?
    .execute(params![
        match_id,
        member.endpoint_id,
        checkpoint,
        depth,
        clock,
        received_ms,
        member.nickname,
        member.stale,
        full
    ])?;
    Ok(())
}

pub fn history_at(db: &Connection, match_id: i64, clock: f64) -> Result<Vec<TeamMember>> {
    history_known_at(db, match_id, Some(clock), i64::MAX)
}

/// Both axes are pinned for AI retries: the game cursor selects what happened,
/// and the receive cutoff excludes observations arriving after the question.
pub fn history_known_at(
    db: &Connection,
    match_id: i64,
    clock: Option<f64>,
    known_at_ms: i64,
) -> Result<Vec<TeamMember>> {
    ensure!(
        clock.is_none_or(f64::is_finite),
        "Invalid teammate history clock"
    );
    // A game clock can stand still during a pause or while the recorder is
    // offline. Use the local observation time at the same cursor as a second
    // freshness check. Looking at wall time today would mark every archive stale.
    let comparison_ms = if let Some(cursor) = clock {
        db.prepare_cached(
            "SELECT received_at FROM gsi_packets WHERE match_id=?1
            AND game_clock<=?2 AND received_at<=?3 ORDER BY game_clock DESC,id DESC LIMIT 1",
        )?
        .query_row(params![match_id, cursor, known_at_ms], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?
    } else {
        Some(known_at_ms)
    };
    // If we lose a peer while the game is paused, its disconnect can have
    // the same game clock as the last good sample. Only show that marker at
    // this exact tick if it was already known by the selected local snapshot.
    // One indexed seek per contributing endpoint, then at most 31 patches.
    let mut stmt = db.prepare_cached(
        "SELECT c.id,c.endpoint_id,c.nickname,c.clock,c.observed_clock,c.received_ms,c.stale,
                COALESCE(c.checkpoint,c.id),base.body
         FROM teammate_heads h JOIN teammate_changes c ON c.id=(
            SELECT id FROM teammate_changes t WHERE t.match_id=h.match_id AND t.endpoint_id=h.endpoint_id
                AND t.clock<=?2 AND t.received_ms<=?3
                AND (t.stale=0 OR t.observed_clock<?2 OR t.received_ms<=?4)
                ORDER BY t.clock DESC,t.id DESC LIMIT 1)
         JOIN teammate_changes base ON base.id=COALESCE(c.checkpoint,c.id)
         WHERE h.match_id=?1 ORDER BY c.observed_clock,c.stale DESC,c.id"
    )?;
    let mut rows = stmt.query(params![
        match_id,
        clock.unwrap_or(f64::MAX),
        known_at_ms,
        comparison_ms
    ])?;
    let mut patches = db.prepare_cached(
        "SELECT body FROM teammate_changes WHERE checkpoint=?1 AND id<=?2 ORDER BY id",
    )?;
    // If a user changes endpoint during this match they still occupy one player slot.
    let mut players = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let received_ms: i64 = row.get(5)?;
        let checkpoint: i64 = row.get(7)?;
        let mut frame: TeamFrame = serde_json::from_str(&row.get::<_, String>(8)?)?;
        if id != checkpoint {
            let mut changes = patches.query(params![checkpoint, id])?;
            while let Some(patch) = changes.next()? {
                let patch: Value = serde_json::from_str(&patch.get::<_, String>(0)?)?;
                merge(&mut frame.state, &patch);
            }
        }
        frame.clock = row.get(4)?;
        let stale = row.get::<_, bool>(6)?
            || clock.is_some_and(|cursor| (cursor - frame.clock) * 1000.0 > STALE_AFTER_MS as f64)
            || comparison_ms.is_some_and(|at| at.saturating_sub(received_ms) > STALE_AFTER_MS);
        players.insert(
            frame.account_id.clone(),
            TeamMember {
                proximity_trend: None,
                endpoint_id: row.get(1)?,
                nickname: row.get(2)?,
                frame,
                stale,
            },
        );
    }
    Ok(players.into_values().collect())
}
