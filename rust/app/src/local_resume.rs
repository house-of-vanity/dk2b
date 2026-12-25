//! Native local bot games report matchid=0. Recover only the immediately preceding
//! capture, and only when its clock, player and progress support continuity.
use crate::model::text_at;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

const LIVE: &str = "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS";
const ENDED: &str = "DOTA_GAMERULES_STATE_POST_GAME";
const COUNTERS: &[&str] = &[
    "/map/radiant_score",
    "/map/dire_score",
    "/hero/level",
    "/player/kills",
    "/player/deaths",
    "/player/assists",
    "/player/last_hits",
    "/player/denies",
    "/player/gold_from_income",
    "/player/commands_issued",
];

pub(super) struct Capture {
    pub id: String,
    pub account: String,
    pub received: i64,
    pub state: Stamp,
}

pub(super) struct Stamp {
    clock: Option<f64>,
    game_time: Option<f64>,
    phase: String,
    winner: String,
    team: String,
    hero: String,
    slot: Option<u64>,
    counters: Vec<Option<u64>>,
}

impl Stamp {
    pub fn from(packet: &Value) -> Self {
        Self {
            clock: packet.pointer("/map/clock_time").and_then(Value::as_f64),
            game_time: packet.pointer("/map/game_time").and_then(Value::as_f64),
            phase: text_at(packet, "/map/game_state"),
            winner: text_at(packet, "/map/win_team"),
            team: text_at(packet, "/player/team_name"),
            hero: text_at(packet, "/hero/name"),
            slot: packet
                .pointer("/player/player_slot")
                .and_then(Value::as_u64),
            counters: COUNTERS
                .iter()
                .map(|p| packet.pointer(p).and_then(Value::as_u64))
                .collect(),
        }
    }

    // At the showcase the match clock resets for pre-game; game_time keeps advancing.
    pub fn continues_draft(&self, next: &Self, gap_ms: i64) -> bool {
        let phase = |s: &str| match s {
            "DOTA_GAMERULES_STATE_HERO_SELECTION" => 1,
            "DOTA_GAMERULES_STATE_STRATEGY_TIME" => 2,
            "DOTA_GAMERULES_STATE_TEAM_SHOWCASE" => 3,
            "DOTA_GAMERULES_STATE_PRE_GAME" => 4,
            _ => 0,
        };
        let (before, after) = (phase(&self.phase), phase(&next.phase));
        (1..=3).contains(&before)
            && after > before
            && (0..=60_000).contains(&gap_ms)
            && !self.hero.is_empty()
            && self.hero == next.hero
            && !self.team.is_empty()
            && self.team == next.team
            && !self.slot.zip(next.slot).is_some_and(|(a, b)| a != b)
            && self
                .game_time
                .zip(next.game_time)
                .is_some_and(|(a, b)| b >= a && b - a <= gap_ms as f64 / 1000. + 3.)
    }

    // Bot GSI can assign a genuine match ID only after the final scoreboard.
    // Require the same frozen final state, not merely a similar hero or clock.
    fn continues_finished(&self, next: &Self, gap_ms: i64) -> bool {
        let anchors: Vec<_> = self
            .counters
            .iter()
            .zip(&next.counters)
            .filter_map(|(a, b)| a.zip(*b))
            .collect();
        self.phase == ENDED
            && next.phase == ENDED
            && (0..=10_000).contains(&gap_ms)
            && !self.hero.is_empty()
            && self.hero == next.hero
            && !self.team.is_empty()
            && self.team == next.team
            && self.slot.is_some()
            && self.slot == next.slot
            && matches!(self.winner.as_str(), "radiant" | "dire")
            && self.winner == next.winner
            && self
                .clock
                .zip(next.clock)
                .is_some_and(|(a, b)| a > 0. && (a - b).abs() <= 1.)
            && self
                .game_time
                .zip(next.game_time)
                .is_some_and(|(a, b)| a > 0. && (a - b).abs() <= 1.)
            && anchors.len() >= 4
            && anchors.iter().all(|(a, b)| a == b)
    }

    pub fn starts_new_game(&self, next: &Self) -> bool {
        if (!self.team.is_empty() && !next.team.is_empty() && self.team != next.team)
            || self.slot.zip(next.slot).is_some_and(|(a, b)| a != b)
            || (self.phase == ENDED && next.phase != ENDED)
            || (next.phase == "DOTA_GAMERULES_STATE_HERO_SELECTION"
                && matches!(
                    self.phase.as_str(),
                    "DOTA_GAMERULES_STATE_STRATEGY_TIME"
                        | "DOTA_GAMERULES_STATE_TEAM_SHOWCASE"
                        | "DOTA_GAMERULES_STATE_PRE_GAME"
                ))
        {
            return true;
        }
        if self.phase != LIVE {
            return false;
        }
        if !matches!(next.phase.as_str(), LIVE | ENDED) {
            return true;
        }
        if self.hero != next.hero && !self.hero.is_empty() && !next.hero.is_empty() {
            return true;
        }
        self.clock
            .zip(next.clock)
            .is_some_and(|(old, new)| new < old - 5.0)
            || self
                .game_time
                .zip(next.game_time)
                .is_some_and(|(old, new)| new < old - 5.0)
    }
}

struct Previous {
    id: String,
    received: i64,
    raw: Value,
}

fn latest_local(db: &Connection, account: &str, finished: bool) -> Result<Option<Previous>> {
    // Select the most recent game *before* testing local/result; never skip over
    // an intervening online or completed game in search of a convenient match.
    let row = db.query_row("SELECT m.dota_match_id,p.received_at,p.raw_json
        FROM matches m JOIN gsi_packets_read p ON p.id=(SELECT id FROM gsi_packets_read WHERE match_id=m.id ORDER BY id DESC LIMIT 1)
        WHERE m.id=(SELECT id FROM matches WHERE account_id=? ORDER BY last_seen DESC,id DESC LIMIT 1)
        AND m.dota_match_id LIKE 'local:%' AND (?2 OR m.result='Unknown')", rusqlite::params![account, finished],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?))).optional()?;
    row.map(|(id, received, raw)| {
        Ok(Previous {
            id,
            received,
            raw: serde_json::from_str(&raw)?,
        })
    })
    .transpose()
}

pub(super) fn resume(
    db: &Connection,
    account: &str,
    next: &Value,
    now: i64,
    stamp: &Stamp,
) -> Result<Option<String>> {
    let Some(old) = latest_local(db, account, false)? else {
        return Ok(None);
    };
    if crate::store::positive_match_id(&old.raw).is_some() {
        return Ok(None);
    }
    let previous = Stamp::from(&old.raw);
    if previous.continues_draft(stamp, now.saturating_sub(old.received)) {
        return Ok(Some(old.id));
    }
    if previous.phase != LIVE
        || !matches!(stamp.phase.as_str(), LIVE | ENDED)
        || previous.starts_new_game(stamp)
        || stamp.hero.is_empty()
        || stamp.hero != previous.hero
        || stamp.team.is_empty()
        || stamp.team != previous.team
        || now < old.received
    {
        return Ok(None);
    }
    let Some((before, after)) = previous.clock.zip(stamp.clock) else {
        return Ok(None);
    };
    if before <= 0.0 || after < before {
        return Ok(None);
    }
    let anchors: Vec<_> = previous
        .counters
        .iter()
        .zip(&stamp.counters)
        .filter_map(|(a, b)| a.zip(*b))
        .collect();
    if anchors.len() < 3 || anchors.iter().any(|(a, b)| b < a) {
        return Ok(None);
    }
    // Identical, paused mid-game snapshots are distinctive even after hours.
    // Timestamp/auth and transient event/delta sections intentionally differ.
    if before == after
        && old.raw.pointer("/map/paused").and_then(Value::as_bool) == Some(true)
        && next.pointer("/map/paused").and_then(Value::as_bool) == Some(true)
        && ["map", "hero", "player", "abilities", "items"]
            .iter()
            .all(|&key| old.raw.get(key).is_some() && old.raw.get(key) == next.get(key))
    {
        return Ok(Some(old.id));
    }
    let seconds = (now - old.received) as f64 / 1000.0;
    // Game time includes the pre-game period. Both clocks should advance by
    // the same amount once the horn sounds (allow integer rounding).
    if let Some((g0, g1)) = previous.game_time.zip(stamp.game_time)
        && (g1 < g0 || ((g1 - g0) - (after - before)).abs() > 2.0)
    {
        return Ok(None);
    }
    let age = stamp.game_time.unwrap_or(after);
    if seconds + 3.0 < after - before
        || age <= seconds + 3.0
        || !anchors.iter().any(|(a, _)| *a > 1)
    {
        return Ok(None);
    }
    Ok(Some(old.id))
}

/// Older application versions synthesized an ID even when bot GSI included a
/// genuine match ID. Retain the recording's row/children when it is unambiguous.
pub(super) fn legacy_positive(
    db: &Connection,
    account: &str,
    game: &str,
) -> Result<Option<String>> {
    let Some(last) = latest_local(db, account, false)? else {
        return Ok(None);
    };
    Ok((crate::store::positive_match_id(&last.raw).as_deref() == Some(game)).then_some(last.id))
}

/// Rekey only the immediately preceding synthetic match when the independent
/// final GSI observations prove that an ID appeared on that same scoreboard.
pub(super) fn late_positive(
    db: &Connection,
    account: &str,
    packet: &Value,
    now: i64,
) -> Result<Option<String>> {
    let next = Stamp::from(packet);
    if next.phase != ENDED {
        return Ok(None);
    }
    let Some(old) = latest_local(db, account, true)? else {
        return Ok(None);
    };
    if crate::store::positive_match_id(&old.raw).is_some() {
        return Ok(None);
    }
    Ok(Stamp::from(&old.raw)
        .continues_finished(&next, now.saturating_sub(old.received))
        .then_some(old.id))
}

/// Old versions produced a second, post-game-only row once native bot GSI
/// acquired a real ID. Suppress it in the normal history view only when the
/// preceding same-account local row and the entire tail prove the boundary.
pub(super) fn is_historical_tail(db: &Connection, id: i64) -> Result<bool> {
    let candidate = db.query_row("SELECT p.received_at,p.raw_json,m.dota_match_id,m.account_id,m.first_seen
        FROM matches m JOIN gsi_packets_read p ON p.id=(SELECT id FROM gsi_packets_read WHERE match_id=m.id ORDER BY id LIMIT 1)
        WHERE m.id=?1 AND m.mode LIKE 'Mode unavailable%' AND m.dota_match_id NOT LIKE 'local:%'", [id],
        |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?))).optional()?;
    let Some((received, raw, game, account, first_seen)) = candidate else {
        return Ok(false);
    };
    let first: Value = serde_json::from_str(&raw)?;
    if text_at(&first, "/map/game_state") != ENDED
        || crate::store::positive_match_id(&first).as_deref() != Some(&game)
    {
        return Ok(false);
    }
    let predecessor=db.query_row("SELECT p.received_at,p.raw_json,m.dota_match_id,m.result,m.mode
        FROM matches m JOIN gsi_packets_read p ON p.id=(SELECT id FROM gsi_packets_read WHERE match_id=m.id ORDER BY id DESC LIMIT 1)
        WHERE m.id=(SELECT id FROM matches WHERE account_id=?1 AND last_seen<=?2 AND id<>?3 ORDER BY last_seen DESC,id DESC LIMIT 1)",rusqlite::params![account,first_seen,id],
        |r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?))).optional()?;
    let Some((before, raw, old_id, result, mode)) = predecessor else {
        return Ok(false);
    };
    if !old_id.starts_with("local:") || result == "Unknown" || mode != "Local bots / test" {
        return Ok(false);
    }
    let old: Value = serde_json::from_str(&raw)?;
    if crate::store::positive_match_id(&old).is_some()
        || !Stamp::from(&old)
            .continues_finished(&Stamp::from(&first), received.saturating_sub(before))
    {
        return Ok(false);
    }
    // Read only that candidate tail, not arbitrary historical match bodies.
    // Must be entirely the same frozen final state; never hide normal gameplay.
    let stamp = Stamp::from(&first);
    let mut stmt = db.prepare(
        "SELECT received_at,raw_json FROM gsi_packets_read WHERE match_id=? ORDER BY id",
    )?;
    let rows = stmt.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (at, raw) = row?;
        let raw: Value = serde_json::from_str(&raw)?;
        let mut current = Stamp::from(&raw);
        // The scoreboard is frozen, but game_time keeps advancing after the
        // ancient falls. Permit only elapsed-time-consistent advancement.
        if !stamp
            .game_time
            .zip(current.game_time)
            .is_some_and(|(a, b)| {
                b >= a && b - a <= (at.saturating_sub(received) as f64 / 1000.) + 3.
            })
        {
            return Ok(false);
        }
        current.game_time = stamp.game_time;
        if crate::store::positive_match_id(&raw).as_deref() != Some(&game)
            || !stamp.continues_finished(&current, 0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
