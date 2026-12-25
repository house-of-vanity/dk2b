//! Index the retained GSI event buffer by match. A native HERO_KILL carries
//! the victim and killer's player IDs, and its inner time is the match clock.
use crate::model::{CombatHistory, FinalPlayerStats, HeroKill, LocalCombatEvent, LocalCombatKind};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::Value;

pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS match_kill_events (
            match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
            stamp_source INTEGER NOT NULL, stamp REAL NOT NULL,
            victim_slot INTEGER NOT NULL, killer_slot INTEGER NOT NULL,
            game_clock REAL, local_slot INTEGER,
            first_packet_id INTEGER NOT NULL REFERENCES gsi_packets(id),
            PRIMARY KEY(match_id,stamp_source,stamp,victim_slot,killer_slot)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS match_kills_by_clock ON match_kill_events(match_id,game_clock);
        CREATE TABLE IF NOT EXISTS match_scoreboard_slots (
            match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
            slot INTEGER NOT NULL, PRIMARY KEY(match_id,slot)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS scoreboard_index_progress (
            session_id INTEGER PRIMARY KEY REFERENCES capture_sessions(id) ON DELETE CASCADE,
            packet_id INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS packets_by_session ON gsi_packets(session_id,id);",
    )?;
    Ok(())
}

fn player_slot(v: &Value) -> Option<i64> {
    v.as_i64().filter(|slot| (0..=9).contains(slot))
}

fn record_kills(db: &Connection, match_id: i64, packet_id: i64, raw: &Value) -> Result<()> {
    let local = crate::draft::scoreboard_slot(&raw["player"]);
    if let Some(slot) = local {
        db.prepare_cached(
            "INSERT OR IGNORE INTO match_scoreboard_slots(match_id,slot) VALUES(?,?)",
        )?
        .execute(params![match_id, slot])?;
    }
    let events = &raw["events"];
    let mut insert = db.prepare_cached(
        "INSERT INTO match_kill_events(match_id,stamp_source,stamp,victim_slot,killer_slot,
                                       game_clock,local_slot,first_packet_id)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(match_id,stamp_source,stamp,victim_slot,killer_slot) DO UPDATE SET
             game_clock=coalesce(match_kill_events.game_clock,excluded.game_clock),
             local_slot=coalesce(excluded.local_slot,match_kill_events.local_slot),
             first_packet_id=min(match_kill_events.first_packet_id,excluded.first_packet_id)
         WHERE (match_kill_events.game_clock IS NULL AND excluded.game_clock IS NOT NULL)
            OR (excluded.local_slot IS NOT NULL AND match_kill_events.local_slot IS NOT excluded.local_slot)
            OR excluded.first_packet_id<match_kill_events.first_packet_id",
    )?;
    let list = events.as_array().into_iter().flatten();
    let named = events.as_object().into_iter().flat_map(|m| m.values());
    for event in list.chain(named) {
        if event["event_type"] != "generic_event" {
            continue;
        }
        let decoded;
        let payload = if let Some(s) = event["data"].as_str() {
            if !s.contains("CHAT_MESSAGE_HERO_KILL") {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(s) else {
                continue;
            };
            decoded = value;
            &decoded
        } else {
            &event["data"]
        };
        if payload["type"] != "CHAT_MESSAGE_HERO_KILL" {
            continue;
        }
        // Real GSI spells these playerid1/playerid2. Some protobuf serializers
        // expose the wire field names playerid_1/playerid_2. Slot zero is valid.
        let slot = |name: &str, alternate: &str| {
            payload
                .get(name)
                .or_else(|| payload.get(alternate))
                .and_then(player_slot)
                .unwrap_or(-1)
        };
        let (victim, killer) = (
            slot("playerid1", "playerid_1"),
            slot("playerid2", "playerid_2"),
        );
        let (source, stamp, clock) = if let Some(time) = payload["time"].as_f64() {
            (0, time, Some(time))
        } else if let Some(outer) = event["game_time"].as_f64() {
            let converted = raw["map"]["clock_time"]
                .as_f64()
                .zip(raw["map"]["game_time"].as_f64())
                .map(|(clock, now)| clock + (outer - now));
            (1, outer, converted)
        } else {
            // Still stored in the original packet; receipt time would count
            // the same buffered event repeatedly and invent a match clock.
            continue;
        };
        insert.execute(params![
            match_id, source, stamp, victim, killer, clock, local, packet_id
        ])?;
    }
    Ok(())
}

pub fn record(
    db: &Connection,
    match_id: i64,
    packet_id: i64,
    session_id: i64,
    received: i64,
    raw: &Value,
) -> Result<()> {
    record_kills(db, match_id, packet_id, raw)?;
    crate::tavern::record(db, match_id, packet_id, session_id, received, raw)?;
    db.prepare_cached(
        "INSERT INTO scoreboard_index_progress(session_id,packet_id) VALUES(?1,?2)
         ON CONFLICT(session_id) DO UPDATE SET packet_id=excluded.packet_id WHERE packet_id<excluded.packet_id"
    )?.execute(params![session_id,packet_id])?;
    Ok(())
}

/// Upgrade only the requested archive. A live capture starts a fresh session
/// and commits its projection with each packet. Historical sessions never
/// overwrite that cursor. A failed/interrupted batch can be replayed.
pub fn ensure_indexed(db: &mut Connection, match_id: i64) -> Result<()> {
    crate::store::blocks::install_reader(db)?;
    const NEXT: &str = "SELECT s.id,coalesce(t.packet_id,0) FROM capture_sessions s
         LEFT JOIN scoreboard_index_progress t ON t.session_id=s.id
         WHERE s.match_id=? AND EXISTS (SELECT 1 FROM gsi_packets p
             WHERE p.match_id=s.match_id AND p.session_id=s.id AND p.id>coalesce(t.packet_id,0))
         ORDER BY s.id LIMIT 1";
    loop {
        let remaining = db
            .prepare_cached(NEXT)?
            .query_row([match_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?;
        let Some((session_id, through)) = remaining else {
            return Ok(());
        };
        // The retained GSI documents can be large. Locate and decode them on
        // the reader before competing with live ingestion for SQLite's writer.
        let batch = {
            let mut stmt = db.prepare_cached(
                "SELECT id,received_at,raw_json FROM gsi_packets_read WHERE match_id=? AND session_id=? AND id>? ORDER BY id LIMIT 32"
            )?;
            let mut rows = stmt.query(params![match_id, session_id, through])?;
            let mut batch = Vec::new();
            while let Some(row) = rows.next()? {
                let raw = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
                batch.push((row.get(0)?, row.get(1)?, raw));
            }
            batch
        };
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT packet_id FROM scoreboard_index_progress WHERE session_id=?",
                [session_id],
                |row| row.get(0),
            )
            .optional()?;
        if current.unwrap_or(0) != through {
            // Another reviewer already committed this batch while it was decoded.
            continue;
        }
        for (packet, received, raw) in batch {
            record(&tx, match_id, packet, session_id, received, &raw)?;
        }
        tx.commit()?;
    }
}

pub fn local_marks(db: &Connection, match_id: i64) -> Result<Vec<LocalCombatEvent>> {
    let mut query = db.prepare_cached(
        "SELECT game_clock,victim_slot,killer_slot,
             (SELECT CASE WHEN count(*)=1 THEN min(slot) END FROM match_scoreboard_slots WHERE match_id=?1) AS actor
         FROM match_kill_events WHERE match_id=?1 AND game_clock IS NOT NULL
         AND (victim_slot=actor OR (killer_slot=actor AND victim_slot>=0))
         ORDER BY game_clock,victim_slot,killer_slot"
    )?;
    Ok(query
        .query_map([match_id], |r| {
            let victim: i64 = r.get(1)?;
            let killer: i64 = r.get(2)?;
            let actor: i64 = r.get(3)?;
            let (kind, other) = if victim == actor {
                (LocalCombatKind::Death, killer)
            } else {
                (LocalCombatKind::Kill, victim)
            };
            Ok(LocalCombatEvent {
                clock: r.get(0)?,
                kind,
                other_slot: (other >= 0).then_some(other),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Read from the same deduplicated event index for both audiences. An AI
/// query may only use events whose first observation was already recorded.
pub fn kills(
    db: &Connection,
    match_id: i64,
    through: i64,
    range: Option<(f64, f64)>,
    limit: i64,
) -> Result<Vec<HeroKill>> {
    let mut query = db.prepare_cached(
        "SELECT game_clock,killer_slot,victim_slot FROM match_kill_events
         WHERE match_id=?1 AND first_packet_id<=?2 AND game_clock BETWEEN ?3 AND ?4
         ORDER BY game_clock DESC,first_packet_id DESC,victim_slot,killer_slot LIMIT ?5",
    )?;
    let slot = |id: i64| (0..10).contains(&id).then_some(id as u8);
    let (from, to) = range.unwrap_or((f64::MIN, f64::MAX));
    let rows = query.query_map(params![match_id, through, from, to, limit], |r| {
        Ok(HeroKill {
            clock: r.get(0)?,
            killer: slot(r.get(1)?),
            victim: slot(r.get(2)?),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn stat_number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .or_else(|| {
            value
                .as_f64()
                .filter(|n| *n >= 0. && *n < u64::MAX as f64 && n.fract() == 0.)
                .map(|n| n as u64)
        })
}

fn observed_player(player: &Value, clock: Option<f64>) -> FinalPlayerStats {
    let total = stat_number(&player["total_gold"]);
    let earned = stat_number(&player["gold_earned"]);
    let mut stats = FinalPlayerStats {
        kills: stat_number(&player["kills"]),
        deaths: stat_number(&player["deaths"]),
        assists: stat_number(&player["assists"]),
        gpm: stat_number(&player["gpm"]),
        xpm: stat_number(&player["xpm"]),
        // These are explicit cumulative fields. Spendable gold and net worth
        // are not measures of cumulative earnings, and we never estimate it.
        total_gold: match (total, earned) {
            (Some(a), Some(b)) if a != b => None,
            (a, b) => a.or(b),
        },
        gold_balance: stat_number(&player["gold"]),
        ..Default::default()
    };
    if has_reported_stats(&stats) {
        stats.observed_clock = clock.filter(|n| n.is_finite());
    }
    stats
}

fn has_reported_stats(stats: &FinalPlayerStats) -> bool {
    [
        stats.kills,
        stats.deaths,
        stats.assists,
        stats.gpm,
        stats.xpm,
        stats.total_gold,
        stats.gold_balance,
    ]
    .iter()
    .any(Option::is_some)
}

fn merge_player(target: &mut FinalPlayerStats, incoming: FinalPlayerStats, authoritative: bool) {
    if !has_reported_stats(&incoming) {
        return;
    }
    if !has_reported_stats(target)
        || match (target.observed_clock, incoming.observed_clock) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => b > a,
            _ => false,
        }
    {
        *target = incoming;
    } else if target.observed_clock == incoming.observed_clock {
        // Same recorded game second: merge only missing fields or prefer the
        // direct local player's final packet. Never blend two different times.
        for (to, from) in [
            (&mut target.kills, incoming.kills),
            (&mut target.deaths, incoming.deaths),
            (&mut target.assists, incoming.assists),
            (&mut target.gpm, incoming.gpm),
            (&mut target.xpm, incoming.xpm),
            (&mut target.total_gold, incoming.total_gold),
            (&mut target.gold_balance, incoming.gold_balance),
        ] {
            if from.is_some() && (authoritative || to.is_none()) {
                *to = from;
            }
        }
    }
}

fn stats_slot(
    heroes: &[Option<String>; 10],
    team: &str,
    player: &Value,
    unit: &Value,
) -> Option<usize> {
    let offset = match team {
        "radiant" => 0,
        "dire" => 5,
        _ => return None,
    };
    if player["team_name"]
        .as_str()
        .is_some_and(|name| name != team)
    {
        return None;
    }
    let hero = crate::observed_enemies::player_hero(unit);
    if let Some(slot) = crate::draft::player_slot(player, Some(team)).map(|slot| slot as usize) {
        // Never move observed stats from a conflicting explicit team slot
        // onto a different hero just because the hero name exists elsewhere.
        if !(offset..offset + 5).contains(&slot)
            || hero
                .zip(heroes[slot].as_deref())
                .is_some_and(|(a, b)| a != b)
            || hero.is_some_and(|name| {
                (offset..offset + 5).any(|i| i != slot && heroes[i].as_deref() == Some(name))
            })
        {
            return None;
        }
        return Some(slot);
    }
    // Older clients sent only the interleaved participant/player ID. A unique
    // observed hero in the correct side is the only safe fallback.
    let hero = hero?;
    let mut matching = (offset..offset + 5).filter(|i| heroes[*i].as_deref() == Some(hero));
    let slot = matching.next()?;
    matching.next().is_none().then_some(slot)
}

fn final_packet_stats(raw: &Value, combat: &mut CombatHistory) {
    let clock = raw["map"]["clock_time"].as_f64().filter(|n| n.is_finite());
    let mut seen = [false; 10];
    let mut conflict = [false; 10];
    for (key, team) in [("team2", "radiant"), ("team3", "dire")] {
        for (name, player) in raw["player"][key].as_object().into_iter().flatten() {
            if !name
                .strip_prefix("player")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                continue;
            }
            if let Some(slot) = stats_slot(&combat.heroes, team, player, &raw["hero"][key][name]) {
                let stats = observed_player(player, clock);
                if !has_reported_stats(&stats) {
                    continue;
                }
                if conflict[slot] {
                    continue;
                }
                if seen[slot] && combat.final_stats[slot] != stats {
                    // Duplicate ordered slot with conflicting data: do not
                    // trust either row. A direct player sample can still win.
                    combat.final_stats[slot] = Default::default();
                    conflict[slot] = true;
                } else {
                    seen[slot] = true;
                    combat.final_stats[slot] = stats;
                }
            }
        }
    }
    if let Some(team) = raw["player"]["team_name"].as_str()
        && let Some(slot) = stats_slot(&combat.heroes, team, &raw["player"], &raw["hero"])
    {
        merge_player(
            &mut combat.final_stats[slot],
            observed_player(&raw["player"], clock),
            true,
        );
    }
}

fn apply_observed_minima(combat: &mut CombatHistory) {
    for event in &combat.kills {
        // A self/ally death (denies, suicides) is not a credited enemy hero kill.
        if let (Some(killer), Some(victim)) = (event.killer, event.victim)
            && killer / 5 != victim / 5
            && let Some(stats) = combat.final_stats.get_mut(killer as usize)
        {
            stats.observed_kills_min =
                Some(stats.observed_kills_min.unwrap_or(0).saturating_add(1));
        }
        if let Some(victim) = event.victim
            && let Some(stats) = combat.final_stats.get_mut(victim as usize)
        {
            stats.observed_deaths_min =
                Some(stats.observed_deaths_min.unwrap_or(0).saturating_add(1));
        }
    }
}

pub fn history(db: &Connection, match_id: i64) -> Result<CombatHistory> {
    use crate::model::ArchivedParticipant;
    let raw = final_packet(db, match_id)?;
    let mut combat = CombatHistory {
        heroes: roster(&raw),
        kills: kills(db, match_id, i64::MAX, None, -1)?,
        ..Default::default()
    };
    final_packet_stats(&raw, &mut combat);
    // The durable per-peer heads survive disconnects and are independent of the replay cursor.
    let mut stmt = db.prepare_cached("SELECT endpoint_id,nickname,frame FROM teammate_heads WHERE match_id=?1 ORDER BY received_ms")?;
    let mut rows = stmt.query([match_id])?;
    let mut played_together = false;
    while let Some(row) = rows.next()? {
        let frame: crate::team_state::TeamFrame = serde_json::from_str(&row.get::<_, String>(2)?)?;
        played_together = true;
        if let Some(slot) = archive_slot(
            &mut combat.heroes,
            &frame.team,
            &frame.state["player"],
            &frame.state["hero"],
        ) {
            combat.party_slots[slot] = Some(ArchivedParticipant::Peer {
                endpoint_id: row.get(0)?,
                nickname: row.get(1)?,
            });
            // Keep the durable last peer sample even after disconnecting, but
            // require its recorded match/team/slot identity and don't override
            // a later coherent final GSI observation.
            if frame.valid()
                && frame.dota_match_id == crate::model::text_at(&raw, "/map/matchid")
                && raw["player"]["team_name"].as_str() == Some(frame.team.as_str())
                && stats_slot(
                    &combat.heroes,
                    &frame.team,
                    &frame.state["player"],
                    &frame.state["hero"],
                ) == Some(slot)
            {
                merge_player(
                    &mut combat.final_stats[slot],
                    observed_player(&frame.state["player"], Some(frame.clock)),
                    false,
                );
            }
        }
    }
    if played_together
        && let Some(team) = raw["player"]["team_name"].as_str()
        && let Some(slot) = archive_slot(&mut combat.heroes, team, &raw["player"], &raw["hero"])
    {
        combat.party_slots[slot] = Some(ArchivedParticipant::Local);
    }
    apply_observed_minima(&mut combat);
    Ok(combat)
}

fn archive_slot(
    heroes: &mut [Option<String>; 10],
    team: &str,
    player: &Value,
    unit: &Value,
) -> Option<usize> {
    let hero = crate::observed_enemies::player_hero(unit);
    let offset = match team {
        "radiant" => 0,
        "dire" => 5,
        _ => return None,
    };
    if let Some(slot) = crate::draft::player_slot(player, Some(team)).map(|n| n as usize) {
        if heroes[slot].is_none()
            && !hero.is_some_and(|id| {
                heroes[offset..offset + 5]
                    .iter()
                    .any(|entry| entry.as_deref() == Some(id))
            })
        {
            heroes[slot] = hero.map(str::to_owned);
        }
        if hero.is_none() || heroes[slot].as_deref() == hero {
            return Some(slot);
        }
    }
    // Older agents reported only a participant ID, which is not a scoreboard position.
    let hero = hero?;
    let mut matches = (offset..offset + 5).filter(|&i| heroes[i].as_deref() == Some(hero));
    let slot = matches.next()?;
    matches.next().is_none().then_some(slot)
}

fn final_packet(db: &Connection, match_id: i64) -> Result<Value> {
    let raw: String = db.query_row(
        "SELECT raw_json FROM gsi_packets_read WHERE match_id=? ORDER BY id DESC LIMIT 1",
        [match_id],
        |r| r.get(0),
    )?;
    let mut raw = serde_json::from_str(&raw)?;
    crate::draft::observe(&mut raw);
    Ok(raw)
}

fn roster(raw: &Value) -> [Option<String>; 10] {
    std::array::from_fn(|i| {
        raw["dk2b_draft"][i.to_string()]["hero"]
            .as_str()
            .map(str::to_owned)
    })
}

pub fn heroes(db: &Connection, match_id: i64) -> Result<[Option<String>; 10]> {
    Ok(roster(&final_packet(db, match_id)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;
    use std::path::Path;

    fn packet(clock: i64, events: Value) -> Value {
        json!({"map":{"matchid":"42","clock_time":clock,"game_time":clock+110},
            "player":{"steamid":"test","team_name":"radiant","team_slot":0,"player_slot":8},
            "hero":{"name":"npc_dota_hero_sniper","alive":true}, "events":events})
    }

    fn event(victim: i64, killer: i64, time: f64) -> Value {
        json!({"event_type":"generic_event","game_time":time.floor() as i64+110,
            "data":json!({"type":"CHAT_MESSAGE_HERO_KILL","playerid1":victim,
                          "playerid2":killer,"time":time,"value":200}).to_string()})
    }

    #[test]
    fn final_stats_are_recording_wide_and_keep_balance_distinct_from_total_gold() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut raw = packet(1, Value::Null);
        raw["player"]["kills"] = json!(0);
        raw["player"]["gold"] = json!(600);
        let id = store.append(&raw, 100)?;
        let mut final_raw = packet(
            50,
            json!([
                event(5, 0, 25.),
                event(0, 0, 30.),
                event(7, 5, 40.),
                event(5, -1, 45.)
            ]),
        );
        final_raw["player"]["kills"] = json!(8);
        final_raw["player"]["deaths"] = json!(2);
        final_raw["player"]["assists"] = json!(11);
        final_raw["player"]["gpm"] = json!(540);
        final_raw["player"]["xpm"] = json!(660);
        final_raw["player"]["gold"] = json!(123);
        final_raw["player"]["net_worth"] = json!(12345);
        final_raw["player"]["team3"] = json!({
            "player5":{"team_name":"dire","team_slot":0,"gpm":411,"xpm":566,"gold":200,"total_gold":7654},
            "player6":{"team_name":"radiant","team_slot":1,"kills":99,"gold":9999}
        });
        final_raw["hero"]["team3"] = json!({
            "player5":{"name":"npc_dota_hero_axe"},
            "player6":{"name":"npc_dota_hero_lion"}
        });
        store.append(&final_raw, 200)?;
        let detail = store.detail_at(id, Some(1.))?;
        let local = &detail.combat.final_stats[0];
        assert_eq!(local.kda_metric(0), (Some(8), false));
        assert_eq!(local.kda_metric(1), (Some(2), false));
        assert_eq!(local.kda_metric(2), (Some(11), false));
        assert_eq!(
            (local.gpm, local.xpm, local.gold_balance, local.total_gold),
            (Some(540), Some(660), Some(123), None)
        );
        assert_eq!(local.observed_clock, Some(50.));
        let enemy = &detail.combat.final_stats[5];
        assert_eq!(enemy.kda_metric(0), (None, false)); // ally deny is not a credited kill
        assert_eq!(enemy.kda_metric(1), (Some(2), true));
        assert_eq!(enemy.kda_metric(2), (None, false));
        assert_eq!(
            (enemy.gpm, enemy.xpm, enemy.gold_balance, enemy.total_gold),
            (Some(411), Some(566), Some(200), Some(7654))
        );
        assert!(detail.combat.final_stats[6].gold_balance.is_none()); // conflicting team
        assert!(detail.combat.final_stats[6].assists.is_none());
        Ok(())
    }

    #[test]
    fn final_peer_stats_survive_disconnect_and_never_blend_different_timestamps() -> Result<()> {
        use crate::team_state::{self, TeamFrame, TeamMember};
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut raw = packet(100, Value::Null);
        raw["player"]["team2"] =
            json!({"player1":{"team_name":"radiant","team_slot":1,"kills":7,"gpm":450}});
        raw["hero"]["team2"] = json!({"player1":{"name":"npc_dota_hero_axe"}});
        let id = store.append(&raw, 1000)?;
        let mut peer = packet(90, Value::Null);
        peer["hero"]["name"] = json!("npc_dota_hero_axe");
        peer["player"] = json!({"steamid":"200","team_name":"radiant","team_slot":1,"player_slot":1,"kills":6,"assists":11,"gold":200});
        let member = TeamMember {
            endpoint_id: "peer-id".into(),
            nickname: "Peer".into(),
            frame: TeamFrame::from_gsi(&peer).unwrap(),
            stale: false,
            proximity_trend: None,
        };
        team_state::record(store.connection(), id, &member, 1100)?;
        team_state::record_stale(store.connection(), id, "peer-id", 100., 1200)?;
        let older = store.detail(id)?.combat.final_stats[1].clone();
        assert_eq!(older.kills, Some(7));
        assert_eq!(older.gpm, Some(450));
        assert_eq!(older.assists, None);
        assert_eq!(older.gold_balance, None);
        assert_eq!(older.observed_clock, Some(100.));

        let mut later = member;
        later.frame.clock = 110.;
        later.frame.state["player"]["kills"] = json!(8);
        team_state::record(store.connection(), id, &later, 1300)?;
        let newer = store.detail(id)?.combat.final_stats[1].clone();
        assert_eq!(newer.kills, Some(8));
        assert_eq!(newer.assists, Some(11));
        assert_eq!(newer.gold_balance, Some(200));
        assert_eq!(newer.gpm, None); // older full GSI rate is not the 110s sample
        assert_eq!(newer.observed_clock, Some(110.));
        Ok(())
    }

    #[test]
    fn final_stats_wire_defaults_and_lower_bounds_are_explicit() -> Result<()> {
        let old = json!({"heroes":vec![Value::Null; 10],"kills":[]});
        let combat: CombatHistory = serde_json::from_value(old)?;
        assert!(
            combat
                .final_stats
                .iter()
                .all(|s| s.kda_metric(0) == (None, false))
        );
        let stats = FinalPlayerStats {
            kills: Some(0),
            observed_kills_min: Some(1),
            observed_deaths_min: Some(2),
            ..Default::default()
        };
        assert_eq!(stats.kda_metric(0), (Some(1), true));
        assert_eq!(stats.kda_metric(1), (Some(2), true));
        assert_eq!(stats.kda_metric(2), (None, false));
        let explicit_zero = FinalPlayerStats {
            kills: Some(0),
            ..Default::default()
        };
        assert_eq!(explicit_zero.kda_metric(0), (Some(0), false));
        Ok(())
    }

    #[test]
    fn archived_party_survives_disconnect_and_rewinding_before_first_peer_frame() -> Result<()> {
        use crate::model::ArchivedParticipant;
        use crate::team_state::{self, TeamFrame, TeamMember};
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut raw = packet(1, Value::Null);
        crate::draft::assign(&mut raw, 2, Some("lich"))?;
        let id = store.append(&raw, 100)?;
        assert!(
            store
                .detail(id)?
                .combat
                .party_slots
                .iter()
                .all(Option::is_none)
        );
        let mut peer = packet(10, Value::Null);
        peer["hero"]["name"] = json!("npc_dota_hero_axe");
        peer["player"]["team_slot"] = json!(1);
        peer["player"]["steamid"] = json!("200");
        let member = TeamMember {
            endpoint_id: "peer-id".into(),
            nickname: "Archived name".into(),
            frame: TeamFrame::from_gsi(&peer).unwrap(),
            stale: false,
            proximity_trend: None,
        };
        team_state::record(store.connection(), id, &member, 200)?;
        team_state::record_stale(store.connection(), id, "peer-id", 20., 300)?;
        let detail = store.detail_at(id, Some(1.))?;
        assert!(detail.teammates.is_empty());
        assert!(matches!(
            detail.combat.party_slots[0],
            Some(ArchivedParticipant::Local)
        ));
        assert!(
            matches!(&detail.combat.party_slots[1], Some(ArchivedParticipant::Peer { endpoint_id, nickname }) if endpoint_id == "peer-id" && nickname == "Archived name")
        );
        assert!(detail.combat.party_slots[2..].iter().all(Option::is_none));
        assert_eq!(detail.combat.heroes[1].as_deref(), Some("axe"));
        assert_eq!(detail.combat.heroes[2].as_deref(), Some("lich"));
        Ok(())
    }

    #[test]
    fn repeated_buffers_count_each_slot_pair_once_and_project_only_local_actions() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let events = json!([event(5,0,273.266), event(6,0,273.266), event(7,9,274.0),
            event(0,-1,280.3),event(0,0,290.0),
            {"event_type":"generic_event","data":{"type":"CHAT_MESSAGE_STREAK_KILL","playerid1":0,"time":280}},
            {"event_type":"generic_event","data":"malformed"}]);
        let first = packet(290, events.clone());
        let id = store.append(&first, 100)?;
        store.close_sessions("recording paused")?;
        store.append(&packet(295, events.clone()), 200)?;
        let mut other = first;
        other["map"]["matchid"] = json!("43");
        store.append(&other, 300)?;
        let db = store.connection();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM match_kill_events WHERE match_id=?",
                [id],
                |r| r.get::<_, i64>(0)
            )?,
            5
        );
        let markers = store.detail_at(id, Some(290.0))?.timeline.events;
        assert_eq!(
            markers,
            vec![
                LocalCombatEvent {
                    clock: 273.266,
                    kind: LocalCombatKind::Kill,
                    other_slot: Some(5)
                },
                LocalCombatEvent {
                    clock: 273.266,
                    kind: LocalCombatKind::Kill,
                    other_slot: Some(6)
                },
                LocalCombatEvent {
                    clock: 280.3,
                    kind: LocalCombatKind::Death,
                    other_slot: None
                },
                LocalCombatEvent {
                    clock: 290.0,
                    kind: LocalCombatKind::Death,
                    other_slot: Some(0)
                }
            ]
        );
        Ok(())
    }

    #[test]
    fn outer_clock_fallback_and_only_unambiguous_local_slot_linkage() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let old = json!({"event0":{"event_type":"generic_event","game_time":100,
            "data":{"type":"CHAT_MESSAGE_HERO_KILL","playerid_1":9,"playerid_2":5}}});
        let mut first = packet(-5, old);
        first["player"].as_object_mut().unwrap().remove("team_slot");
        let id = store.append(&first, 100)?;
        assert!(local_marks(store.connection(), id)?.is_empty());
        let mut next = packet(0, Value::Null);
        next["player"]["team_name"] = json!("dire");
        store.append(&next, 200)?;
        assert_eq!(
            local_marks(store.connection(), id)?,
            vec![LocalCombatEvent {
                clock: -10.,
                kind: LocalCombatKind::Kill,
                other_slot: Some(9)
            }]
        );
        next["player"]["team_slot"] = json!(2);
        store.append(&next, 300)?;
        assert!(local_marks(store.connection(), id)?.is_empty());
        Ok(())
    }

    #[test]
    fn archived_labels_follow_corrected_draft_but_ai_only_knows_its_packet() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("archive.sqlite");
        let mut store = Store::open(&path)?;
        let mut raw = packet(
            20,
            json!([event(2, 7, 18.), event(7, 3, 19.), event(4, 9, 20.)]),
        );
        raw["player"] = json!({"steamid":"test","team_name":"dire","team_slot":2,"player_slot":9});
        let id = store.append(&raw, 100)?;
        let cursor = crate::model::ReviewCursor {
            packet_id: store.detail(id)?.packet_id,
            requested_clock: Some(20.),
        };
        // A pick and another buffered kill arrive later on the very same game tick.
        crate::draft::assign(&mut raw, 2, Some("axe"))?;
        raw["events"] = json!([event(1, 7, 17.)]);
        store.append(&raw, 200)?;
        crate::draft::assign(&mut raw, 2, Some("lion"))?;
        store.append(&raw, 300)?;
        let detail = store.detail(id)?;
        assert_eq!(detail.combat.heroes[2].as_deref(), Some("lion"));
        assert_eq!(detail.combat.heroes[7].as_deref(), Some("sniper"));
        assert_eq!(detail.combat.kills.len(), 4);
        assert_eq!(detail.timeline.events.len(), 3);
        let db = crate::ai_db::AiDb::new(path)?;
        let mut late = db.create(Some(id), "later", "m", None, None, None)?;
        late.answer = "later roster".into();
        late.status = "completed".into();
        db.save(&late)?;
        let later = crate::ai_tools::local(&db, &late, "current_state", &json!({}))?;
        assert_eq!(later["recent_hero_kills"][2]["victim"]["hero"], "lion");
        let early = db.create(Some(id), "earlier", "m", None, None, Some(cursor))?;
        assert!(db.history(&early)?.is_empty());
        for (tool, args, key) in [
            ("current_state", json!({}), "recent_hero_kills"),
            (
                "state_at",
                json!({"clock_seconds":100}),
                "recent_hero_kills",
            ),
            (
                "match_timeline",
                json!({"from_seconds":0,"to_seconds":100}),
                "hero_kills",
            ),
        ] {
            let result = crate::ai_tools::local(&db, &early, tool, &args)?;
            let events = result[key].as_array().unwrap();
            assert_eq!(events.len(), 3);
            assert_eq!(events[2]["killer"]["hero"], "sniper");
            assert_eq!(events[2]["victim"], json!({"slot":2,"hero":null}));
        }
        Ok(())
    }

    #[test]
    fn upgrading_a_match_indexes_old_sessions_alongside_new_live_packets_only_once() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("test.sqlite");
        let mut store = Store::open(&file)?;
        let mut before = packet(1, json!([event(0, 7, 1.2)]));
        before["hero"]["alive"] = json!(false);
        let id = store.append(&before, 1000)?;
        for time in 2..70 {
            before["map"]["clock_time"] = json!(time);
            store.append(&before, time * 1000)?;
        }
        drop(store);
        let mut reader = Connection::open(&file)?;
        reader.execute_batch(
            "UPDATE match_kill_events SET local_slot=8;
             CREATE TABLE match_local_slots(match_id INTEGER,slot INTEGER);
             INSERT INTO match_local_slots SELECT match_id,8 FROM match_scoreboard_slots;
             CREATE TABLE timeline_index_progress AS SELECT * FROM scoreboard_index_progress;
             DELETE FROM scoreboard_index_progress;
                              DELETE FROM match_scoreboard_slots; DELETE FROM tavern_intervals;",
        )?;
        let mut store = Store::open(&file)?;
        store.append(&packet(100, json!([event(5, 0, 99.9)])), 100_000)?;
        assert_eq!(local_marks(&reader, id)?.len(), 2);
        // A failed batch cannot move the cursor past unprocessed history.
        reader.execute_batch(
            "CREATE TEMP TRIGGER fail_migration BEFORE INSERT ON scoreboard_index_progress
                             BEGIN SELECT raise(ABORT,'simulated write failure'); END;",
        )?;
        assert!(ensure_indexed(&mut reader, id).is_err());
        assert_eq!(local_marks(&reader, id)?.len(), 2);
        reader.execute_batch("DROP TRIGGER fail_migration")?;
        ensure_indexed(&mut reader, id)?;
        let timeline = store.detail(id)?.timeline;
        assert_eq!(timeline.events.len(), 2);
        assert_eq!(timeline.events[0].clock, 1.2);
        assert_eq!(timeline.tavern.len(), 1);
        let changes = reader.total_changes();
        ensure_indexed(&mut reader, id)?;
        assert_eq!(reader.total_changes(), changes);
        Ok(())
    }
}
