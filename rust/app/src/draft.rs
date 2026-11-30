//! Explicit match-local player-slot identities. Stored in each subsequent GSI snapshot
//! so replay, exports and AI see only the roster known at that recorded moment.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub fn heroes() -> impl Iterator<Item = &'static str> {
    include_str!("../assets/hero_attack_types.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
}

pub fn assign(raw: &mut Value, slot: u8, hero: Option<&str>) -> Result<()> {
    ensure!(slot < 10, "Invalid player slot");
    ensure!(
        hero.is_none_or(|id| heroes().any(|known| known == id)),
        "Unknown hero"
    );
    let mut slots = raw["dk2b_draft"].as_object().cloned().unwrap_or_default();
    if let Some(hero) = hero {
        // Standard matches have one slot per hero; move an accidental duplicate.
        slots.retain(|_, value| value["hero"] != hero);
        slots.insert(slot.to_string(), json!({"hero":hero,"source":"manual"}));
    } else {
        slots.remove(&slot.to_string());
    }
    raw["dk2b_draft"] = Value::Object(slots);
    observe(raw);
    Ok(())
}

pub fn observe(raw: &mut Value) {
    let mut slots = raw["dk2b_draft"].as_object().cloned().unwrap_or_default();
    let mut add = |slot: u64, hero: &str| {
        let hero = hero.trim_start_matches("npc_dota_hero_");
        if slot < 10 && heroes().any(|known| known == hero) {
            slots.retain(|_, value| value["hero"] != hero);
            slots.insert(slot.to_string(), json!({"hero":hero,"source":"gsi"}));
        }
    };
    if let (Some(slot), Some(hero)) = (
        raw["player"]["player_slot"].as_u64(),
        raw["hero"]["name"].as_str(),
    ) {
        add(slot, hero);
    }
    for team in ["team2", "team3"] {
        for index in 0..10 {
            let player = format!("player{index}");
            let expected_team = if team == "team2" { "radiant" } else { "dire" };
            if (index < 5) != (team == "team2")
                || raw["player"][team][&player]["team_name"]
                    .as_str()
                    .is_some_and(|name| name != expected_team)
            {
                continue;
            }
            if let Some(hero) = raw["hero"][team][&player]["name"].as_str() {
                add(index, hero);
            }
        }
    }
    raw["dk2b_draft"] = Value::Object(slots);
}

/// Peer slots are game identities, independent of party ordering or endpoint IDs.
pub fn observe_peers(raw: &mut Value, members: &[crate::team_state::TeamMember]) {
    for member in members.iter().filter(|member| !member.stale) {
        if let (Some(slot), Some(hero)) = (
            member.frame.state["player"]["player_slot"].as_u64(),
            member.frame.state["hero"]["name"].as_str(),
        ) {
            if slot < 10 && heroes().any(|id| id == hero.trim_start_matches("npc_dota_hero_")) {
                let _ = assign(
                    raw,
                    slot as u8,
                    Some(hero.trim_start_matches("npc_dota_hero_")),
                );
                raw["dk2b_draft"][slot.to_string()]["source"] = json!("gsi");
            }
        }
    }
    observe(raw);
}

pub fn inherit(db: &Connection, match_id: i64, raw: &mut Value) -> Result<()> {
    if raw.get("dk2b_draft").is_none() {
        let saved: Option<String> = db.query_row(
            "SELECT json_extract(raw_json,'$.dk2b_draft') FROM gsi_packets WHERE match_id=? ORDER BY id DESC LIMIT 1",
            [match_id], |row| row.get(0)).optional()?.flatten();
        if let Some(saved) = saved {
            raw["dk2b_draft"] = serde_json::from_str(&saved)?;
        }
    }
    observe(raw);
    Ok(())
}

pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS draft_rosters(match_id INTEGER PRIMARY KEY, roster TEXT NOT NULL, own_team TEXT NOT NULL, own_hero TEXT NOT NULL);")?;
    Ok(())
}

pub fn record(db: &Connection, match_id: i64, raw: &Value) -> Result<()> {
    db.execute("INSERT INTO draft_rosters VALUES(?1,?2,?3,?4) ON CONFLICT(match_id) DO UPDATE SET roster=excluded.roster,own_team=excluded.own_team,own_hero=excluded.own_hero",
        params![match_id,raw["dk2b_draft"].to_string(),raw["player"]["team_name"].as_str().unwrap_or(""),raw["hero"]["name"].as_str().unwrap_or("").trim_start_matches("npc_dota_hero_")])?;
    Ok(())
}

pub fn enrich_evidence(
    db: &Connection,
    match_id: i64,
    evidence: &mut crate::observed_enemies::Evidence,
) -> Result<()> {
    let row: Option<(String, String, String)> = db
        .query_row(
            "SELECT roster,own_team,own_hero FROM draft_rosters WHERE match_id=?",
            [match_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((roster, team, local)) = row else {
        return Ok(());
    };
    if !matches!(team.as_str(), "radiant" | "dire") {
        return Ok(());
    }
    let roster: Value = serde_json::from_str(&roster)?;
    for (slot, value) in roster.as_object().into_iter().flatten() {
        let (Ok(slot), Some(hero)) = (slot.parse::<u8>(), value["hero"].as_str()) else {
            continue;
        };
        if slot >= 10 || hero == local || !heroes().any(|id| id == hero) {
            continue;
        }
        // Observed identities win over manual team assignments.
        if evidence.allies.contains_key(hero) || evidence.enemies.contains_key(hero) {
            continue;
        }
        let allied = (slot < 5) == (team == "radiant");
        let target = if allied {
            &mut evidence.allies
        } else {
            &mut evidence.enemies
        };
        target.entry(hero.into()).or_default();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slot_assignments_move_duplicates_and_observed_local_wins() {
        let mut raw = json!({"player":{"player_slot":0},"hero":{"name":"npc_dota_hero_axe"}});
        assign(&mut raw, 5, Some("lion")).unwrap();
        assign(&mut raw, 6, Some("lion")).unwrap();
        assert!(raw["dk2b_draft"]["5"].is_null());
        assign(&mut raw, 0, Some("lina")).unwrap();
        assert_eq!(raw["dk2b_draft"]["0"]["hero"], "axe");
        assert_eq!(raw["dk2b_draft"]["6"]["hero"], "lion");
        assert!(assign(&mut raw, 10, Some("lion")).is_err());
        assert!(assign(&mut raw, 3, Some("invalid")).is_err());
    }
}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    #[test]
    fn roster_survives_restart_is_match_scoped_and_replay_keeps_earlier_slots() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("draft.db");
        let mut store = crate::store::Store::open(&path)?;
        let mut raw = json!({"provider":{"appid":570},"map":{"matchid":"1234","clock_time":0},
            "player":{"steamid":"100","team_name":"radiant","player_slot":0},"hero":{"name":"npc_dota_hero_axe"}});
        let id = store.append(&raw, 1)?;
        assign(&mut raw, 5, Some("lion"))?;
        raw["map"]["clock_time"] = json!(1);
        store.append(&raw, 2)?;
        let old = store.detail_at(id, Some(1.))?;
        assert_eq!(old.latest["dk2b_draft"]["5"]["hero"], "lion");
        assign(&mut raw, 5, Some("lina"))?;
        raw["map"]["clock_time"] = json!(2);
        store.append(&raw, 3)?;
        let evidence = crate::observed_enemies::evidence(store.connection(), id)?;
        assert!(evidence.enemies.contains_key("lina") && !evidence.enemies.contains_key("lion"));
        drop(store);
        let mut store = crate::store::Store::open(&path)?;
        raw.as_object_mut().unwrap().remove("dk2b_draft");
        raw["map"]["clock_time"] = json!(3);
        assert_eq!(store.append(&raw, 4)?, id);
        assert_eq!(store.detail(id)?.latest["dk2b_draft"]["5"]["hero"], "lina");
        assert_eq!(
            store.detail_at(id, Some(1.))?.latest["dk2b_draft"]["5"]["hero"],
            "lion"
        );
        raw["map"]["matchid"] = json!("5678");
        let other = store.append(&raw, 5)?;
        assert!(store.detail(other)?.latest["dk2b_draft"]["5"].is_null());
        Ok(())
    }
}
