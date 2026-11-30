use super::*;
use anyhow::Result;
use rusqlite::{Connection, params};

fn sample(clock: f64, cooldown: i64) -> Value {
    json!({
        "auth":{"token":"local-only"},"provider":{"appid":570},
        "map":{"matchid":"123","clock_time":clock},"player":{"steamid":"300","team_name":"radiant","gold":800},
        "hero":{"name":"npc_dota_hero_enigma","mana":420,"alive":true,"custom_text":"private"},
        "minimap":{"hero":{"name":"npc_dota_hero_enigma","xpos":10,"ypos":12},
                   "enemy":{"name":"npc_dota_hero_sniper","xpos":95,"ypos":71}},
        "abilities":{"ability5":{"name":"enigma_black_hole","level":2,"ultimate":true,
                                "cooldown":cooldown,"can_cast":cooldown == 0}},
        "items":{"slot0":{"name":"item_blink","cooldown":0},"slot1":{"name":"empty"}}
    })
}

fn peer(clock: f64, cd: i64) -> TeamMember {
    TeamMember {
        proximity_trend: None,
        endpoint_id: "peer-a".into(),
        nickname: "Purple".into(),
        stale: false,
        frame: TeamFrame::from_gsi(&sample(clock, cd)).unwrap(),
    }
}

#[test]
fn swapped_spells_leave_the_remote_bar_and_can_return_to_the_same_slot() {
    let mut raw = sample(100., 65);
    raw["abilities"]["ability0"] = json!({"name":"enigma_malefice","level":0});
    raw["abilities"]["ability6"] = json!({"name":"special_bonus_unique_enigma"});
    let visible = TeamFrame::from_gsi(&raw).unwrap();
    assert!(visible.valid());
    assert!(visible.state["abilities"].get("ability0").is_some());
    assert!(visible.state["abilities"].get("ability6").is_none());
    raw["abilities"]["ability5"]["hidden"] = json!(true);
    let swapped = TeamFrame::from_gsi(&raw).unwrap();
    let change = TeamDelta::between(&visible, &swapped).unwrap();
    assert_eq!(change.patch["abilities"], json!({"ability5": null}));
    assert_eq!(change.apply(&visible), Some(swapped.clone()));
    assert_eq!(
        TeamDelta::between(&swapped, &visible)
            .unwrap()
            .apply(&swapped),
        Some(visible.clone())
    );

    // Legacy peers could include a talent. Preserve their frame for validating
    // later deltas; the renderer filters the slot when it reads the frame.
    let mut legacy = visible;
    legacy.state["abilities"]["ability6"] = raw["abilities"]["ability6"].clone();
    assert!(legacy.valid());
    raw.as_object_mut().unwrap().remove("abilities");
    let absent = TeamFrame::from_gsi(&raw).unwrap();
    assert!(absent.valid() && absent.state.get("abilities").is_none());
}

#[test]
fn readiness_delta_can_remove_an_obsolete_combo_and_regen_rate() {
    let mut base = peer(120.0, 160).frame;
    base.set_readiness(
        &["enigma_black_hole".into()],
        &crate::overlay_metrics::PlayerMetrics {
            mana_regen: Some(3.5),
            mana_regen_estimated: true,
            ..Default::default()
        },
    );
    let mut next = base.clone();
    next.set_readiness(&[], &Default::default());
    let delta = TeamDelta::between(&base, &next).unwrap();
    assert!(base.valid() && next.valid());
    assert_eq!(delta.apply(&base), Some(next));
}

#[test]
fn only_local_hero_facts_cross_the_wire_and_deltas_remove_missing_values() {
    let mut raw = sample(100., 0);
    let mut base = TeamFrame::from_gsi(&raw).unwrap();
    assert!(base.valid());
    assert_eq!(base.state["position"], json!({"x":10.0,"y":12.0}));
    let wire = serde_json::to_string(&base).unwrap();
    for excluded in [
        "local-only",
        "private",
        "minimap",
        "npc_dota_hero_sniper",
        "slot1",
    ] {
        assert!(!wire.contains(excluded));
    }

    raw["map"]["clock_time"] = json!(101);
    raw["abilities"]["ability5"]["cooldown"] = json!(180);
    raw["abilities"]["ability5"]["can_cast"] = json!(false);
    raw["hero"].as_object_mut().unwrap().remove("mana");
    raw["items"] = json!({});
    // The same hero appears twice on the map (e.g. an illusion). Position is unknown.
    raw["minimap"]["illusion"] = raw["minimap"]["hero"].clone();
    let mut next = TeamFrame::from_gsi(&raw).unwrap();
    next.set_build_intent("control");
    let delta = TeamDelta::between(&base, &next).unwrap();
    assert_eq!(
        delta.patch["abilities"]["ability5"],
        json!({"cooldown":180,"can_cast":false})
    );
    assert_eq!(delta.patch["items"], json!({"slot0":null}));
    assert!(delta.patch.get("player").is_none());
    assert_eq!(delta.apply(&base), Some(next.clone()));
    assert!(next.state["hero"].get("mana").is_none());
    assert!(next.state.get("position").is_none());
    let bad_delta = TeamDelta {
        clock: 0.,
        patch: json!({"auth":{"token":"x"}}),
    };
    assert!(bad_delta.apply(&base).is_none());

    base.account_id = "100".into();
    assert!(base.is_teammate(&next));
    assert!(TeamDelta::between(&base, &next).is_none());
    next.team = "dire".into();
    assert!(!base.is_teammate(&next));
    raw["map"]["matchid"] = json!("0");
    assert!(TeamFrame::from_gsi(&raw).is_none());
}

fn init(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE matches(id INTEGER PRIMARY KEY,dota_match_id TEXT,account_id TEXT);
        INSERT INTO matches VALUES (1,'123','100'),(2,'456','100');
        CREATE TABLE gsi_packets(id INTEGER PRIMARY KEY,match_id INTEGER,game_clock REAL,received_at INTEGER);
        CREATE INDEX game_cursor ON gsi_packets(match_id,game_clock,id);")?;
    initialize(db)
}

#[test]
fn archived_distance_trend_uses_only_the_seconds_before_the_cursor() -> Result<()> {
    let db = Connection::open_in_memory()?;
    init(&db)?;
    db.execute_batch("ALTER TABLE gsi_packets ADD COLUMN raw_json TEXT")?;
    for tick in 0..=12 {
        let clock = tick as f64;
        let local = json!({"map":{"clock_time":clock},"hero":{"alive":true,"xpos":0,"ypos":0}});
        db.execute(
            "INSERT INTO gsi_packets(match_id,game_clock,received_at,raw_json) VALUES(1,?1,?2,?3)",
            params![clock, tick * 1000, local.to_string()],
        )?;
        let mut other = peer(clock, 0);
        other.frame.state["position"] = json!({"x":200+(6_i64-tick).abs()*100,"y":0});
        record(&db, 1, &other, tick * 1000)?;
    }
    for (clock, expected) in [
        (12., Some(proximity::Trend::Opening)),
        (6., Some(proximity::Trend::Closing)),
        (1., None),
    ] {
        let local = json!({"map":{"clock_time":clock},"hero":{"alive":true,"xpos":0,"ypos":0}});
        let mut members = history_at(&db, 1, clock)?;
        proximity_at(&db, 1, clock, &local, &mut members)?;
        assert_eq!(members[0].proximity_trend, expected);
    }
    Ok(())
}

#[test]
fn sqlite_restores_selected_moment_after_restart_and_freezes_late_reports() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("archive.db");
    {
        let db = Connection::open(&path)?;
        init(&db)?;
        for step in 0..75 {
            record(&db, 1, &peer(step as f64, 100 - step), step * 1000)?;
        }
        let count: i64 = db.query_row(
            "SELECT count(*) FROM teammate_changes WHERE checkpoint IS NULL",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 3);
        let body: String =
            db.query_row("SELECT body FROM teammate_changes WHERE id=2", [], |r| {
                r.get(0)
            })?;
        assert_eq!(
            serde_json::from_str::<Value>(&body)?,
            json!({"abilities":{"ability5":{"cooldown":99}}})
        );
        record(&db, 1, &peer(74., 26), 74_001)?;
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM teammate_changes", [], |r| r
                .get::<_, i64>(0))?,
            75
        );
        // A refresh in the same paused game second arrives after a question.
        record(&db, 1, &peer(74., 0), 74_500)?;
        assert!(record(&db, 2, &peer(74., 0), 74_500).is_err());
    }
    let db = Connection::open(path)?;
    initialize(&db)?;
    for step in [0, 1, 30, 31, 32, 33, 62, 63, 64, 65, 73] {
        assert_eq!(
            history_at(&db, 1, step as f64)?,
            vec![peer(step as f64, 100 - step)]
        );
    }
    assert!(history_at(&db, 1, -1.)?.is_empty());
    assert!(history_at(&db, 2, 74.)?.is_empty());
    assert_eq!(
        history_known_at(&db, 1, Some(74.), 74_001)?,
        vec![peer(74., 26)]
    );
    assert_eq!(history_at(&db, 1, 74.)?, vec![peer(74., 0)]);
    Ok(())
}

#[test]
fn stale_intervals_do_not_invent_observations_or_duplicate_rotated_players() -> Result<()> {
    let db = Connection::open_in_memory()?;
    init(&db)?;
    record(&db, 1, &peer(100., 0), 1_000)?;
    record_stale(&db, 1, "peer-a", 105., 6_000)?;
    let lost = history_at(&db, 1, 106.)?.remove(0);
    assert!(lost.stale);
    assert_eq!(lost.frame.clock, 100.);
    assert!(!history_at(&db, 1, 104.)?[0].stale);
    let mut resumed = peer(106., 180);
    resumed.endpoint_id = "replacement".into();
    record(&db, 1, &resumed, 7_000)?;
    assert_eq!(history_at(&db, 1, 106.)?, vec![resumed.clone()]);
    assert!(history_at(&db, 1, 141.)?[0].stale);
    // A long pause or a receiver restart can change wall time without advancing
    // the game clock. A later local GSI packet makes the observation gap visible.
    db.execute(
        "INSERT INTO gsi_packets(match_id,game_clock,received_at) VALUES(1,106,?1)",
        params![50_000],
    )?;
    assert!(history_at(&db, 1, 106.)?[0].stale);
    assert!(!history_known_at(&db, 1, Some(106.), 12_000)?[0].stale);
    Ok(())
}

#[test]
fn shutdown_at_last_game_tick_preserves_the_snapshot_visible_before_disconnect() -> Result<()> {
    let db = Connection::open_in_memory()?;
    init(&db)?;
    db.execute(
        "INSERT INTO gsi_packets(match_id,game_clock,received_at) VALUES(1,100,1000)",
        [],
    )?;
    record(&db, 1, &peer(100., 9), 1001)?;
    record_stale(&db, 1, "peer-a", 100., 1200)?;
    initialize(&db)?;
    assert_eq!(history_at(&db, 1, 100.)?, vec![peer(100., 9)]);
    assert!(history_at(&db, 1, 101.)?[0].stale);

    // The recorder saw another paused packet after the disconnect.
    db.execute(
        "INSERT INTO gsi_packets(match_id,game_clock,received_at) VALUES(1,100,1300)",
        [],
    )?;
    assert!(history_at(&db, 1, 100.)?[0].stale);
    // A fresh baseline at this same frozen clock wins over the older marker.
    record(&db, 1, &peer(100., 0), 1400)?;
    assert_eq!(history_at(&db, 1, 101.)?, vec![peer(100., 0)]);
    Ok(())
}
