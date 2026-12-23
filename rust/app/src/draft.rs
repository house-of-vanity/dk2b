//! Explicit match-local player-slot identities. Stored in each subsequent GSI snapshot
//! so replay, exports and AI see only the roster known at that recorded moment.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// Ten per-slot registers, scoped to one match. An empty hero is a versioned clear.
// The author's account breaks ties when two offline peers edit the same slot.
type Edit = (u64, u64, String);
type Edits = BTreeMap<u8, Edit>;
pub(crate) const EDITS: &str = "dk2b_draft_edits";

fn edits(value: &Value) -> Option<Edits> {
    let object = value.as_object()?;
    if object.is_empty() || object.len() > 10 {
        return None;
    }
    let edits: Edits = serde_json::from_value(value.clone()).ok()?;
    edits
        .iter()
        .all(|(&slot, (revision, _, hero))| {
            slot < 10
                && *revision > 0
                && (hero.is_empty() || crate::observed_enemies::hero(hero) == Some(hero.as_str()))
        })
        .then_some(edits)
}

pub(crate) fn valid_edits(value: &Value) -> bool {
    edits(value).is_some()
}

fn apply_edits(raw: &mut Value, edits: &Edits) {
    let mut slots = raw["dk2b_draft"].as_object().cloned().unwrap_or_default();
    let mut ordered: Vec<_> = edits.iter().collect();
    ordered.sort_by_key(|(slot, edit)| (*edit, *slot));
    for (&slot, (_, _, hero)) in ordered {
        let key = slot.to_string();
        if slots.get(&key).is_some_and(|v| v["source"] == "gsi") {
            continue;
        }
        slots.remove(&key);
        if hero.is_empty()
            || slots
                .values()
                .any(|v| v["source"] == "gsi" && v["hero"] == hero.as_str())
        {
            continue;
        }
        slots.retain(|_, v| v["hero"] != hero.as_str());
        slots.insert(key, json!({"hero":hero,"source":"manual"}));
    }
    raw[EDITS] = json!(edits);
    raw["dk2b_draft"] = Value::Object(slots);
}

pub fn heroes() -> impl Iterator<Item = &'static str> {
    include_str!("../assets/hero_attack_types.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
}

fn add_observed(slots: &mut serde_json::Map<String, Value>, slot: u64, name: &str) {
    let Some(hero) = crate::observed_enemies::hero(name) else {
        return;
    };
    slots.retain(|_, value| value["hero"] != hero);
    slots.insert(
        slot.to_string(),
        json!({"hero":hero,"source":"gsi","ordered":true}),
    );
}

pub(crate) fn player_slot(player: &Value, team: Option<&str>) -> Option<u64> {
    if let Some(index) = player["team_slot"].as_u64().filter(|n| *n < 5) {
        match team {
            Some("radiant") => return Some(index),
            Some("dire") => return Some(5 + index),
            _ => {}
        }
    }
    match (player["player_slot"].as_u64()?, team) {
        (slot @ 128..=132, Some("dire")) => Some(slot - 128 + 5),
        // Plain participant IDs can be interleaved between the two teams.
        // Older agents sent only this ID. Never let it displace an assigned hero.
        _ => None,
    }
}

pub(crate) fn scoreboard_slot(player: &Value) -> Option<u8> {
    let team = player["team_name"].as_str()?;
    u8::try_from(player_slot(player, Some(team))?).ok()
}

pub fn assign(raw: &mut Value, slot: u8, hero: Option<&str>) -> Result<()> {
    ensure!(slot < 10, "Invalid player slot");
    ensure!(
        hero.is_none_or(|id| heroes().any(|known| known == id)),
        "Unknown hero"
    );
    let author = raw["player"]["steamid"]
        .as_u64()
        .or_else(|| raw["player"]["steamid"].as_str()?.parse().ok())
        .unwrap_or_default();
    let mut changes = edits(&raw[EDITS]).unwrap_or_default();
    let revision = changes
        .values()
        .map(|e| e.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("Draft revision exhausted"))?;
    if let Some(hero) = hero {
        for prior in 0..10u8 {
            let v = &raw["dk2b_draft"][prior.to_string()];
            if prior != slot && v["source"] != "gsi" && v["hero"] == hero {
                changes.insert(prior, (revision, author, String::new()));
            }
        }
    }
    changes.insert(
        slot,
        (revision, author, hero.unwrap_or_default().to_owned()),
    );
    apply_edits(raw, &changes);
    observe(raw);
    Ok(())
}

pub fn observe(raw: &mut Value) {
    let mut slots = raw["dk2b_draft"].as_object().cloned().unwrap_or_default();
    slots.retain(|_, v| v["source"] != "gsi" || v["ordered"] == true);
    if let (Some(slot), Some(hero)) = (
        player_slot(&raw["player"], raw["player"]["team_name"].as_str()),
        crate::observed_enemies::player_hero(&raw["hero"]),
    ) {
        add_observed(&mut slots, slot, hero);
    }
    for team in ["team2", "team3"] {
        for index in 0..10 {
            let player = format!("player{index}");
            let expected_team = if team == "team2" { "radiant" } else { "dire" };
            let stats = &raw["player"][team][&player];
            if stats["team_name"]
                .as_str()
                .is_some_and(|name| name != expected_team)
            {
                continue;
            }
            let slot = player_slot(stats, Some(expected_team));
            if let (Some(hero), Some(slot)) = (
                crate::observed_enemies::player_hero(&raw["hero"][team][&player]),
                slot,
            ) {
                add_observed(&mut slots, slot, hero);
            }
        }
    }
    raw["dk2b_draft"] = Value::Object(slots);
}

/// Peer slots are game identities, independent of party ordering or endpoint IDs.
pub fn observe_peers(raw: &mut Value, members: &[crate::team_state::TeamMember]) {
    let mut changes = edits(&raw[EDITS]).unwrap_or_default();
    let mut changed = false;
    for member in members.iter().filter(|m| !m.stale) {
        for (slot, edit) in edits(&member.frame.state[EDITS]).unwrap_or_default() {
            if changes.get(&slot).is_none_or(|old| old < &edit) {
                changes.insert(slot, edit);
                changed = true;
            }
        }
    }
    if changed {
        apply_edits(raw, &changes);
    }
    let mut slots = raw["dk2b_draft"].as_object().cloned().unwrap_or_default();
    for member in members.iter().filter(|member| !member.stale) {
        if let (Some(slot), Some(hero)) = (
            player_slot(&member.frame.state["player"], Some(&member.frame.team)),
            member.frame.state["hero"]["name"].as_str(),
        ) {
            add_observed(&mut slots, slot, hero);
        }
    }
    raw["dk2b_draft"] = Value::Object(slots);
    observe(raw);
}

pub fn inherit(db: &Connection, match_id: i64, raw: &mut Value) -> Result<()> {
    if raw.get("dk2b_draft").is_none() {
        let saved: Option<(Option<String>,Option<String>)> = db.query_row(
            "SELECT json_extract(raw_json,'$.dk2b_draft'),json_extract(raw_json,'$.dk2b_draft_edits') FROM gsi_packets WHERE match_id=? ORDER BY id DESC LIMIT 1",
            [match_id], |row| Ok((row.get(0)?,row.get(1)?))).optional()?;
        if let Some(fields) = raw.as_object_mut() {
            fields.remove(EDITS);
        }
        if let Some((roster, edits)) = saved {
            if let Some(roster) = roster {
                raw["dk2b_draft"] = serde_json::from_str(&roster)?;
            }
            if let Some(edits) = edits {
                raw[EDITS] = serde_json::from_str(&edits)?;
            } else {
                // A match already in progress when upgrading may have unversioned picks.
                let legacy: Edits = (0..10u8)
                    .filter_map(|slot| {
                        let pick = &raw["dk2b_draft"][slot.to_string()];
                        (pick["source"] == "manual").then(|| {
                            (
                                slot,
                                (1, 0, pick["hero"].as_str().unwrap_or_default().to_owned()),
                            )
                        })
                    })
                    .collect();
                if !legacy.is_empty() {
                    raw[EDITS] = json!(legacy);
                }
            }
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
    fn bex_and_bogg_are_pickable_offline_and_recognized_from_gsi() {
        let mut raw = json!({});
        assign(&mut raw, 6, Some("bex")).unwrap();
        assert_eq!(raw["dk2b_draft"]["6"]["hero"], "bex");
        assert_eq!(
            crate::observed_enemies::player_hero(&json!({"id":150})),
            Some("bex")
        );
        assert_eq!(crate::entities::hero_title("bex"), "Bex & Bogg");
    }

    fn participant(id: &str) -> Value {
        json!({"player":{"steamid":id,"team_name":"dire","player_slot":128},
            "map":{"matchid":"787","clock_time":0,"game_state":"DOTA_GAMERULES_STATE_HERO_SELECTION"}})
    }

    fn receive(local: &mut Value, peer: &Value) {
        let frame = crate::team_state::TeamFrame::from_gsi(peer).unwrap();
        assert!(frame.valid());
        observe_peers(
            local,
            &[crate::team_state::TeamMember {
                frame,
                stale: false,
                proximity_trend: None,
                endpoint_id: String::new(),
                nickname: String::new(),
            }],
        );
    }

    #[test]
    fn legacy_peers_with_interleaved_player_ids_do_not_undo_the_scoreboard_order() {
        let mut keeper = json!({"player":{"steamid":"10","team_name":"radiant","team_slot":2,"player_slot":8},
            "hero":{"name":"npc_dota_hero_keeper_of_the_light"},
            "dk2b_draft":{"1":{"hero":"necrolyte","source":"gsi"},"3":{"hero":"gyrocopter","source":"gsi"},
                "8":{"hero":"keeper_of_the_light","source":"gsi"},"0":{"hero":"spectre","source":"manual"}}});
        let gyro = json!({"map":{"matchid":"787","clock_time":742},
            "player":{"steamid":"20","team_name":"radiant","player_slot":3},
            "hero":{"name":"npc_dota_hero_gyrocopter"}});
        receive(&mut keeper, &gyro);
        assert!(keeper["dk2b_draft"]["1"].is_null());
        assert!(keeper["dk2b_draft"]["8"].is_null());
        assign(&mut keeper, 1, Some("gyrocopter")).unwrap();
        assign(&mut keeper, 3, Some("necrolyte")).unwrap();
        receive(&mut keeper, &gyro);
        for (slot, name) in ["spectre", "gyrocopter", "keeper_of_the_light", "necrolyte"]
            .iter()
            .enumerate()
        {
            assert_eq!(keeper["dk2b_draft"][slot.to_string()]["hero"], *name);
        }
    }

    #[test]
    fn team_slot_matches_the_dota_draft_order_locally_and_on_the_peer() {
        let mut keeper = json!({"map":{"matchid":"787","clock_time":0},
            "player":{"steamid":"10","team_name":"radiant","player_slot":8,"team_slot":2},
            "hero":{"name":"npc_dota_hero_keeper_of_the_light"}});
        let mut necro = json!({"map":{"matchid":"787","clock_time":0},
            "player":{"steamid":"20","team_name":"radiant","player_slot":0,"team_slot":3},
            "hero":{"name":"npc_dota_hero_necrolyte"}});
        receive(&mut keeper, &necro);
        receive(&mut necro, &keeper);
        assert_eq!(keeper["dk2b_draft"], necro["dk2b_draft"]);
        assert_eq!(keeper["dk2b_draft"]["2"]["hero"], "keeper_of_the_light");
        assert_eq!(keeper["dk2b_draft"]["3"]["hero"], "necrolyte");
        assert!(keeper["dk2b_draft"]["8"].is_null());
    }

    #[test]
    fn simultaneous_edits_converge_and_a_reconnected_peer_cannot_revive_a_cleared_pick() {
        let mut a = participant("10");
        let mut b = participant("20");
        assign(&mut a, 2, Some("lion")).unwrap();
        assign(&mut b, 7, Some("axe")).unwrap();
        receive(&mut a, &b);
        receive(&mut b, &a);
        assert_eq!(a["dk2b_draft"], b["dk2b_draft"]);
        assert_eq!(a["dk2b_draft"]["7"]["hero"], "axe");
        let old = b.clone();
        assign(&mut a, 2, None).unwrap();
        assign(&mut b, 2, Some("lina")).unwrap();
        receive(&mut b, &a);
        receive(&mut a, &b);
        assert_eq!(a["dk2b_draft"]["2"]["hero"], "lina");
        assign(&mut a, 2, None).unwrap();
        receive(&mut a, &old);
        receive(&mut b, &a);
        assert!(a["dk2b_draft"]["2"].is_null());
        assert_eq!(a["dk2b_draft"], b["dk2b_draft"]);
        b["hero"]["name"] = json!("npc_dota_hero_axe");
        receive(&mut a, &b);
        assert_eq!(a["dk2b_draft"]["5"]["hero"], "axe");
        assert!(a["dk2b_draft"]["7"].is_null());
    }
    #[test]
    fn slot_assignments_move_duplicates_and_observed_local_wins() {
        let mut raw = json!({"player":{"team_name":"radiant","team_slot":0,"player_slot":8},"hero":{"name":"npc_dota_hero_axe"}});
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
        let mut raw = json!({"provider":{"appid":570},"map":{"matchid":"1234","clock_time":0,"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"},
            "player":{"steamid":"100","team_name":"radiant","player_slot":0},"hero":{"name":"npc_dota_hero_axe"}});
        let id = store.append(&raw, 1)?;
        assign(&mut raw, 5, Some("lion"))?;
        raw["map"]["clock_time"] = json!(1);
        store.append(&raw, 2)?;
        let old = store.detail_at(id, Some(1.))?;
        assert!(
            crate::ai_tools::compact(&store.detail_at(id, Some(0.))?.latest)["player_slot_roster"]
                ["5"]
                .is_null()
        );
        assert_eq!(
            crate::ai_tools::compact(&old.latest)["player_slot_roster"]["5"]["hero"],
            "lion"
        );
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
