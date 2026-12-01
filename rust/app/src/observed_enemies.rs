//! Match-local evidence reported by the player's GSI connection. The minimap
//! gives identities; only explicitly joined team/player slots give K/D or items.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Evidence {
    pub enemies: BTreeMap<String, UnitEvidence>,
    pub allies: BTreeMap<String, UnitEvidence>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct UnitEvidence {
    pub kills: Option<i64>,
    pub deaths: Option<i64>,
    /// Last reported equipped items. An empty set is not evidence of an empty inventory.
    pub items: BTreeSet<String>,
}

// A confirmed allied identity wins over a conflicting enemy minimap marker
// (e.g. a hostile illusion of an ally). The local player never counts as a teammate.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Side {
    Enemy = 0,
    Ally = 1,
    Local = 2,
}

/// An equipped slot and each scoreboard field have independent observation
/// times. Identifying the same hero again on the minimap does not refresh them.
#[derive(Serialize, Deserialize)]
struct Sample<T>(T, Option<i64>, i64);

impl<T> Sample<T> {
    fn recent(self, clock: Option<i64>, packet_id: Option<i64>) -> Option<T> {
        let fresh = Some(self.2) == packet_id
            || clock
                .zip(self.1)
                .is_some_and(|(now, then)| (0..=300).contains(&now.saturating_sub(then)));
        fresh.then_some(self.0)
    }
}

fn game_clock(packet: &Value) -> Option<i64> {
    packet
        .pointer("/map/clock_time")?
        .as_f64()
        .map(|clock| clock.floor() as i64)
}

#[derive(Default, Serialize, Deserialize)]
struct Fields {
    #[serde(skip_serializing_if = "Option::is_none")]
    kills: Option<Sample<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deaths: Option<Sample<i64>>,
    #[serde(flatten)]
    slots: BTreeMap<String, Option<Sample<String>>>,
}

type Observations = BTreeMap<&'static str, (Side, Fields)>;

static HEROES: LazyLock<HashMap<&'static str, u16>> = LazyLock::new(|| {
    include_str!("../assets/hero_attack_types.txt")
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((parts.next()?, parts.nth(1)?.parse().ok()?))
        })
        .collect()
});

pub(crate) fn hero(name: &str) -> Option<&'static str> {
    HEROES
        .get_key_value(name.strip_prefix("npc_dota_hero_").unwrap_or(name))
        .map(|(key, _)| *key)
}

fn hero_by_id(value: &Value) -> Option<&'static str> {
    let id = u16::try_from(value.as_u64()?).ok()?;
    HEROES.iter().find_map(|(&name, &number)| (id == number).then_some(name))
}

pub(crate) fn player_hero(unit: &Value) -> Option<&'static str> {
    unit["name"].as_str().and_then(hero).or_else(|| hero_by_id(&unit["id"]))
}

fn enemy_team(packet: &Value) -> Option<u8> {
    if packet
        .pointer("/player/activity")
        .and_then(Value::as_str)
        .is_some_and(|s| s != "playing")
    {
        return None;
    }
    match packet.pointer("/player/team_name")?.as_str()? {
        "radiant" => Some(3),
        "dire" => Some(2),
        _ => None,
    }
}

fn minimap(packet: &Value, enemy: u8) -> impl Iterator<Item = (&'static str, Side)> + '_ {
    packet["minimap"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(move |entry| {
            let team = entry["team"].as_u64()?;
            let side = match (entry["image"].as_str()?, team) {
                ("minimap_enemyicon", t) if t == u64::from(enemy) => Side::Enemy,
                ("minimap_herocircle" | "minimap_herocircle_self", t)
                    if t == u64::from(5 - enemy) =>
                {
                    Side::Ally
                }
                _ => return None,
            };
            let unit = entry["unitname"].as_str()?.strip_prefix("npc_dota_hero_")?;
            Some((hero(unit)?, side))
        })
}

/// Confirmed picks and identifiable minimap portraits give team membership,
/// but neither pick order nor the minimap object number gives the scoreboard slot.
pub(crate) fn draft_candidates(packet: &Value, radiant: bool) -> BTreeSet<&'static str> {
    let team = if radiant { 2 } else { 3 };
    let picks = &packet["draft"][if radiant { "team2" } else { "team3" }];
    let mut result: BTreeSet<_> = (0..5).filter_map(|n| pick(picks, n)).collect();
    if let Some(enemy) = enemy_team(packet) {
        result.extend(minimap(packet, enemy).filter_map(|(hero,side)| {
            ((side == Side::Enemy) == (team == enemy)).then_some(hero)
        }));
    }
    result
}

pub fn visible(packet: &Value) -> BTreeSet<String> {
    let Some(enemy) = enemy_team(packet) else {
        return BTreeSet::new();
    };
    let own = packet
        .pointer("/hero/name")
        .and_then(Value::as_str)
        .and_then(hero);
    let mut markers = BTreeMap::new();
    for (name, side) in minimap(packet, enemy) {
        markers
            .entry(name)
            .and_modify(|s: &mut Side| *s = (*s).max(side))
            .or_insert(side);
    }
    markers
        .into_iter()
        .filter(|(name, side)| *side == Side::Enemy && Some(*name) != own)
        .map(|(name, _)| name.to_owned())
        .collect()
}

pub(crate) fn pick(team: &Value, slot: u8) -> Option<&'static str> {
    let class = team
        .get(format!("pick{slot}_class"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let number = team.get(format!("pick{slot}_id"));
    // These are numbered committed picks. The top-level "pick" means pick phase,
    // and neither it, a hover/selection, nor ban slots identify a picked hero.
    match (class, number) {
        (Some(raw), Some(id)) => hero(raw).filter(|&h| Some(h) == hero_by_id(id)),
        (Some(raw), None) => hero(raw),
        (None, id) => hero_by_id(id?),
    }
}

fn observe<'a>(
    roster: &'a mut Observations,
    name: &'static str,
    side: Side,
) -> Option<&'a mut Fields> {
    let entry = roster
        .entry(name)
        .or_insert_with(|| (side, Fields::default()));
    if side > entry.0 {
        *entry = (side, Fields::default());
    }
    (entry.0 == side).then_some(&mut entry.1)
}

fn read_packet(roster: &mut Observations, packet: &Value, packet_id: i64) {
    let Some(enemy) = enemy_team(packet) else {
        return;
    };
    if let Some(name) = packet
        .pointer("/hero/name")
        .and_then(Value::as_str)
        .and_then(hero)
    {
        observe(roster, name, Side::Local);
    }
    for (name, side) in minimap(packet, enemy) {
        observe(roster, name, side);
    }
    let clock = game_clock(packet);
    for (team, key) in [(2, "team2"), (3, "team3")] {
        let side = if team == enemy {
            Side::Enemy
        } else {
            Side::Ally
        };
        if let Some(draft) = packet["draft"].get(key) {
            for name in (0..5).filter_map(|i| pick(draft, i)) {
                observe(roster, name, side);
            }
        }
        let Some(players) = packet["hero"][key].as_object() else {
            continue;
        };
        for (slot, unit) in players {
            if !slot
                .strip_prefix("player")
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
            {
                continue;
            }
            let Some(name) = unit["name"].as_str().and_then(hero) else {
                continue;
            };
            let stats = &packet["player"][key][slot];
            if stats["team_name"]
                .as_str()
                .is_some_and(|s| s != if team == 2 { "radiant" } else { "dire" })
            {
                continue;
            }
            let Some(fields) = observe(roster, name, side) else {
                continue;
            };
            let score = |key: &str| stats[key].as_i64().filter(|&x| x >= 0);
            if let Some(k) = score("kills") {
                fields.kills = Some(Sample(k, clock, packet_id));
            }
            if let Some(d) = score("deaths") {
                fields.deaths = Some(Sample(d, clock, packet_id));
            }
            let Some(items) = packet["items"][key][slot].as_object() else {
                continue;
            };
            for (slot_key, item) in items {
                if !matches!(
                    slot_key.as_str(),
                    "slot0" | "slot1" | "slot2" | "slot3" | "slot4" | "slot5" | "neutral0"
                ) {
                    continue;
                }
                let Some(raw) = item["name"].as_str() else {
                    continue;
                };
                let value = match raw {
                    "empty" | "item_empty" => None,
                    raw => {
                        let Some(id) = raw
                            .strip_prefix("item_")
                            .filter(|id| crate::assets::valid("items", id))
                        else {
                            continue;
                        };
                        Some(Sample(id.to_owned(), clock, packet_id))
                    }
                };
                fields.slots.insert(slot_key.clone(), value);
            }
        }
    }
}

pub fn initialize(db: &Connection) -> Result<()> {
    crate::draft::initialize(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS observed_enemy_heroes (
        match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE, hero TEXT NOT NULL,
        side INTEGER NOT NULL DEFAULT 0, facts TEXT NOT NULL DEFAULT '{}',
        PRIMARY KEY(match_id,hero)
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS observed_enemy_cursor (
        match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE, packet_id INTEGER NOT NULL, game_clock INTEGER
    );")?;
    Ok(())
}

/// Update the derived index in the transaction that records this packet. Older
/// recordings (including packets appended by an older binary) are indexed once,
/// only when this match resumes. No historical packets are read on normal ticks.
pub fn record(tx: &Transaction<'_>, match_id: i64, packet_id: i64, packet: &Value) -> Result<()> {
    crate::draft::record(tx, match_id, packet)?;
    let cursor: i64 = tx
        .prepare_cached("SELECT packet_id FROM observed_enemy_cursor WHERE match_id=?")?
        .query_row([match_id], |row| row.get(0))
        .optional()?
        .unwrap_or(0);
    let mut roster = Observations::new();
    if cursor.saturating_add(1) < packet_id {
        let mut backlog = tx.prepare_cached(
            "SELECT id,raw_json FROM gsi_packets
            WHERE match_id=?1 AND id>?2 AND id<?3 ORDER BY id",
        )?;
        let mut rows = backlog.query(params![match_id, cursor, packet_id])?;
        while let Some(row) = rows.next()? {
            let raw = row.get_ref(1)?.as_str()?;
            if let Ok(old) = serde_json::from_str(raw) {
                read_packet(&mut roster, &old, row.get(0)?);
            }
        }
    }
    read_packet(&mut roster, packet, packet_id);
    save_roster(tx, match_id, packet_id, game_clock(packet), roster)
}

/// Reconstruct only facts the recorder had by the chosen packet and game clock.
/// Used exclusively on an isolated in-memory database for explicit simulations.
pub fn seed_prefix(
    archive: &Connection,
    scratch: &Connection,
    match_id: i64,
    packet_id: i64,
    clock: Option<f64>,
) -> Result<()> {
    let mut stmt = archive.prepare(
        "SELECT id,raw_json FROM gsi_packets WHERE match_id=?1
        AND id<=?2 AND (?3 IS NULL OR game_clock IS NULL OR game_clock<=?3) ORDER BY id",
    )?;
    let mut rows = stmt.query(params![match_id, packet_id, clock])?;
    let mut roster = Observations::new();
    while let Some(row) = rows.next()? {
        let packet: Value = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        read_packet(&mut roster, &packet, row.get(0)?);
        crate::draft::record(scratch, match_id, &packet)?;
    }
    save_roster(
        scratch,
        match_id,
        packet_id,
        clock.map(|c| c.floor() as i64),
        roster,
    )
}

fn save_roster(
    tx: &Connection,
    match_id: i64,
    packet_id: i64,
    clock: Option<i64>,
    roster: Observations,
) -> Result<()> {
    let mut save = tx.prepare_cached("INSERT INTO observed_enemy_heroes(match_id,hero,side,facts)
        VALUES(?1,?2,?3,json_patch('{}',?4))
        ON CONFLICT(match_id,hero) DO UPDATE SET side=excluded.side,
        facts=CASE WHEN side=excluded.side THEN json_patch(facts,?4) ELSE excluded.facts END
        WHERE excluded.side>side OR (excluded.side=side AND ?4<>'{}' AND json_patch(facts,?4)<>facts)")?;
    for (name, (side, fields)) in roster {
        save.execute(params![
            match_id,
            name,
            side as i64,
            serde_json::to_string(&fields)?
        ])?;
    }
    tx.prepare_cached(
        "INSERT INTO observed_enemy_cursor(match_id,packet_id,game_clock) VALUES(?,?,?)
        ON CONFLICT(match_id) DO UPDATE SET packet_id=excluded.packet_id,game_clock=excluded.game_clock",
    )?
    .execute(params![match_id, packet_id, clock])?;
    Ok(())
}

pub fn evidence(db: &Connection, match_id: i64) -> Result<Evidence> {
    let mut stmt = db.prepare_cached(
        "SELECT hero, side, facts, game_clock, packet_id FROM observed_enemy_heroes
        LEFT JOIN observed_enemy_cursor USING(match_id) WHERE match_id=? AND side IN (0,1)",
    )?;
    let mut rows = stmt.query([match_id])?;
    let mut evidence = Evidence::default();
    while let Some(row) = rows.next()? {
        let fields: Fields = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
        let clock: Option<i64> = row.get(3)?;
        let packet_id: Option<i64> = row.get(4)?;
        let unit = UnitEvidence {
            kills: fields.kills.and_then(|k| k.recent(clock, packet_id)),
            deaths: fields.deaths.and_then(|d| d.recent(clock, packet_id)),
            items: fields
                .slots
                .into_values()
                .flatten()
                .filter_map(|slot| slot.recent(clock, packet_id))
                .collect(),
        };
        let team = if row.get::<_, i64>(1)? == Side::Ally as i64 {
            &mut evidence.allies
        } else {
            &mut evidence.enemies
        };
        team.insert(row.get(0)?, unit);
    }
    crate::draft::enrich_evidence(db, match_id, &mut evidence)?;
    Ok(evidence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;
    use tempfile::tempdir;

    fn base(id: u64) -> Value {
        json!({"map":{"matchid":id.to_string(),"name":"start","clock_time":100,"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"},
            "player":{"steamid":"12345","team_name":"radiant","activity":"playing","kills":14,"deaths":2},
            "hero":{"name":"npc_dota_hero_sniper"},"items":{"slot0":{"name":"item_gem"}}})
    }

    #[test]
    fn identifies_only_the_other_teams_reported_units_and_completed_draft_slots() -> Result<()> {
        let dir = tempdir()?;
        let mut store = Store::open(&dir.path().join("db"))?;
        let mut p = base(400);
        p["draft"] = json!({"team2":{"pick0_class":"npc_dota_hero_axe"},
            "team3":{"ban0_class":"npc_dota_hero_slark","pick0_class":"npc_dota_hero_lion","pick0_id":26,
                     "pick1_id":44,"pick2_class":"npc_dota_hero_tidehunter","pick2_id":0,
                     "pick3_class":"npc_dota_hero_tinker","pick3_id":44,"hover":"npc_dota_hero_sven"}});
        p["minimap"] = json!({
            "1":{"team":3,"image":"minimap_enemyicon","unitname":"npc_dota_hero_drow_ranger"},
            "2":{"team":2,"image":"minimap_enemyicon","unitname":"npc_dota_hero_rubick"},
            "3":{"image":"minimap_enemyicon","unitname":"npc_dota_hero_crystal_maiden"},
            "4":{"team":3,"image":"minimap_courier","unitname":"npc_dota_hero_juggernaut"},
            "5":{"team":3,"image":"minimap_enemyicon","unitname":"npc_dota_hero_base"},
            "6":{"team":3,"image":"minimap_enemyicon","unitname":"npc_dota_hero_sniper"},
            "7":{"team":3,"image":"minimap_enemyicon","unitname":"npc_dota_hero_drow_ranger_illusion"}
        });
        let seen = visible(&p);
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["drow_ranger"]);
        let id = store.append(&p, 1)?;
        let roster = evidence(store.connection(), id)?;
        assert_eq!(
            roster
                .enemies
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["drow_ranger", "lion", "phantom_assassin"]
        );
        assert_eq!(
            roster.allies.keys().map(String::as_str).collect::<Vec<_>>(),
            ["axe"]
        );
        assert!(
            roster
                .enemies
                .values()
                .all(|e| e == &UnitEvidence::default())
        );
        p["player"]["team_name"] = json!("unknown");
        let mut obs = Observations::new();
        read_packet(&mut obs, &p, 1);
        assert!(obs.is_empty());
        Ok(())
    }

    #[test]
    fn joins_only_matching_team_and_player_keys_and_preserves_last_reported_slots() -> Result<()> {
        let dir = tempdir()?;
        let mut store = Store::open(&dir.path().join("db"))?;
        let mut p = base(401);
        p["player"]["team_name"] = json!("dire");
        p["hero"]["team2"] = json!({"player0":{"name":"npc_dota_hero_phantom_assassin"},
            "player1":{"name":"npc_dota_hero_axe"}});
        p["hero"]["team3"] = json!({"player6":{"name":"npc_dota_hero_lion"}});
        p["player"]["team2"] = json!({"player0":{"team_name":"radiant","kills":9,"deaths":1},
            "player1":{"team_name":"dire","kills":15}, "player2":{"kills":80}});
        p["player"]["team3"] = json!({"player6":{"kills":3,"deaths":4}});
        p["items"]["team2"] = json!({"player0":{"slot0":{"name":"item_bfury"},
            "slot1":{"name":"item_black_king_bar"},"slot6":{"name":"item_gem"}}, "player2":{"slot0":{"name":"item_rapier"}}});
        p["items"]["team3"] = json!({"player6":{"slot0":{"name":"item_heavens_halberd"}}});
        let id = store.append(&p, 1)?;
        let mut roster = evidence(store.connection(), id)?;
        assert!(!roster.enemies.contains_key("axe"));
        assert_eq!(
            roster.allies["lion"].items,
            BTreeSet::from(["heavens_halberd".into()])
        );
        assert_eq!(
            roster.enemies["phantom_assassin"],
            UnitEvidence {
                kills: Some(9),
                deaths: Some(1),
                items: BTreeSet::from(["bfury".into(), "black_king_bar".into()])
            }
        );
        p["items"]["team2"]["player0"] = json!({"slot0":{"name":"empty"}});
        p["player"]["team2"]["player0"] = json!({"kills":10});
        store.append(&p, 2)?;
        let mut fog = json!({"map":{"matchid":"401","name":"start","clock_time":200},"player":{"steamid":"12345","team_name":"dire"}});
        fog["events"] = json!({"event0":{"event_type":"generic_event","game_time":200,
            "data":"{\"type\":\"CHAT_MESSAGE_HERO_KILL\",\"playerid_1\":6,\"playerid_2\":0}"}});
        store.append(&fog, 3)?;
        roster = evidence(store.connection(), id)?;
        assert_eq!(
            roster.enemies["phantom_assassin"],
            UnitEvidence {
                kills: Some(10),
                deaths: Some(1),
                items: BTreeSet::from(["black_king_bar".into()])
            }
        );
        // Seeing a hero or an unlinked global kill event cannot keep old scores
        // or a teammate's last reported counter-item fresh indefinitely.
        fog["map"]["clock_time"] = json!(401);
        fog["minimap"] = json!({"1":{"team":2,"image":"minimap_enemyicon","unitname":"npc_dota_hero_phantom_assassin"}});
        store.append(&fog, 4)?;
        let stale = evidence(store.connection(), id)?;
        assert_eq!(stale.enemies["phantom_assassin"], UnitEvidence::default());
        assert!(stale.allies["lion"].items.is_empty());
        Ok(())
    }

    #[test]
    fn recovers_old_packets_once_on_resume_and_never_reuses_other_match_evidence() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("db");
        let mut store = Store::open(&path)?;
        let mut a = base(700);
        a["minimap"] =
            json!({"unit":{"team":3,"image":"minimap_enemyicon","unitname":"npc_dota_hero_axe"}});
        let first = store.append(&a, 1)?;
        let second = store.append(&base(701), 2)?;
        // Simulate a legacy database recording before the derived index existed.
        store
            .connection()
            .execute_batch("DROP TABLE observed_enemy_cursor; DROP TABLE observed_enemy_heroes;")?;
        drop(store);
        let mut store = Store::open(&path)?;
        assert_eq!(store.append(&base(700), 3)?, first);
        assert!(
            evidence(store.connection(), first)?
                .enemies
                .contains_key("axe")
        );
        assert!(evidence(store.connection(), second)?.enemies.is_empty());
        let mut ally = base(700);
        ally["minimap"] =
            json!({"unit":{"team":2,"image":"minimap_herocircle","unitname":"npc_dota_hero_axe"}});
        store.append(&ally, 4)?;
        store.append(&a, 5)?;
        drop(store);
        let store = Store::open(&path)?;
        let facts = evidence(store.connection(), first)?;
        assert!(facts.enemies.is_empty());
        assert!(facts.allies.contains_key("axe"));
        Ok(())
    }
}
