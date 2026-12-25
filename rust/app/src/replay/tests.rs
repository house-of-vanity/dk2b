use super::*;
use crate::store::Store;
use serde_json::json;

fn packet(clock: i64) -> Value {
    json!({"map":{"matchid":"123","clock_time":clock,"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"},
        "hero":{"name":"npc_dota_hero_sniper","level":7,"mana":100+clock,"max_mana":500,"alive":true},
        "player":{"steamid":"100","team_name":"radiant","gpm":300+clock,"last_hits":clock,"xpm":400},
        "abilities":{"ability0":{"name":"sniper_shrapnel","level":2}}})
}

#[test]
fn actual_revisions_follow_visibility_and_simulation_excludes_later_information() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(&dir.path().join("archive.db"))?;
    let mut first = packet(0);
    first["draft"] = json!({"team3":{"pick0_class":"npc_dota_hero_lion"}});
    let id = store.append(&first, 1000)?;
    let blank = store.detail_at(id, None)?;
    let cursor = ReviewCursor {
        packet_id: blank.packet_id,
        requested_clock: Some(0.),
    };
    assert!(blank.replay.recorded.is_none());
    let mut next = packet(20);
    next["draft"] = json!({"team3":{"pick1_class":"npc_dota_hero_riki"}});
    store.append(&next, 21000)?;
    let shown = OverlayPlan {
        hero: "sniper".into(),
        combo: vec!["sniper_shrapnel".into()],
        ..Default::default()
    };
    record_visible(store.connection(), id, Some(&shown))?;
    record_visible(store.connection(), id, Some(&shown))?;
    assert_eq!(
        store
            .connection()
            .query_row("SELECT count(*) FROM recorded_overlay_plans", [], |r| r
                .get::<_, i64>(0))?,
        1
    );
    assert_eq!(
        store.detail_at(id, Some(20.))?.replay.recorded,
        Some(shown.clone())
    );
    assert!(store.detail_at(id, Some(19.))?.replay.recorded.is_none());

    let config = AiConfig {
        enabled: true,
        ..Default::default()
    };
    let request = uuid::Uuid::new_v4().to_string();
    let sim = Simulation::prepare(
        store.connection(),
        id,
        cursor,
        dir.path(),
        &config,
        &request,
    )?
    .unwrap();
    assert!(
        Simulation::prepare(
            store.connection(),
            id,
            cursor,
            dir.path(),
            &config,
            &request
        )?
        .is_none()
    );
    assert!(run_status(store.connection(), &request)?.unwrap().pending);
    {
        let scratch = sim.scratch.lock().unwrap();
        let roster = crate::observed_enemies::evidence(&scratch.0, id)?;
        assert!(roster.enemies.contains_key("lion"));
        assert!(!roster.enemies.contains_key("riki"));
    }
    let alternate = OverlayPlan {
        hero: "sniper".into(),
        selected_intent: "farm".into(),
        ..Default::default()
    };
    sim.finish(store.connection(), Ok(alternate.clone()))?;
    assert_eq!(
        store.detail_at(id, Some(0.))?.replay.simulated,
        Some(alternate)
    );
    assert!(store.detail_at(id, Some(0.))?.replay.recorded.is_none());
    let repeated = Simulation::prepare(
        store.connection(),
        id,
        cursor,
        dir.path(),
        &config,
        &uuid::Uuid::new_v4().to_string(),
    )?
    .unwrap();
    assert!(
        repeated
            .scratch
            .lock()
            .unwrap()
            .1
            .plan
            .as_ref()
            .unwrap()
            .selected_intent
            == "self",
        "A previous simulation was treated as an observed player choice"
    );
    assert_eq!(store.detail_at(id, Some(20.))?.replay.recorded, Some(shown));
    assert!(store.detail_at(id, Some(20.))?.replay.simulated.is_none());
    assert_eq!(
        store
            .connection()
            .query_row("SELECT COUNT(*) FROM overlay_plans", [], |r| r
                .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn history_rebuilds_metrics_from_recorded_window_and_recovers_interrupted_manual_run() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("archive.db");
    let mut store = Store::open(&path)?;
    let id = store.append(&packet(0), 1)?;
    for clock in [10, 20, 30, 60] {
        store.append(&packet(clock), 1 + clock * 1000)?;
    }
    let earlier = store.detail_at(id, Some(30.))?;
    assert_eq!(earlier.replay.metrics.xpm, Some(400.));
    assert_eq!(earlier.replay.farm.cs_per_min, Some(60.));
    assert_eq!(earlier.replay.farm.gpm, Some(330.));
    let cursor = ReviewCursor {
        packet_id: earlier.packet_id,
        requested_clock: Some(30.),
    };
    let key = uuid::Uuid::new_v4().to_string();
    let config = AiConfig {
        enabled: true,
        ..Default::default()
    };
    let run =
        Simulation::prepare(store.connection(), id, cursor, dir.path(), &config, &key)?.unwrap();
    drop((store, run));
    let reopened = Store::open(&path)?;
    let saved = run_status(reopened.connection(), &key)?.unwrap();
    assert!(!saved.pending);
    assert!(saved.error.unwrap().contains("stopped"));
    assert_eq!(saved.cursor, cursor);
    Ok(())
}

#[test]
fn archive_replays_resource_spending_within_a_single_tick_like_live() -> Result<()> {
    let mut store = Store::open(Path::new(":memory:"))?;
    let mut live = PlayerTracker::default();
    let mut id = 0;
    let mut expected = PlayerMetrics::default();
    for (clock, mana) in [(0, 100), (3, 103), (6, 106), (9, 70), (9, 109), (12, 112)] {
        let mut raw = packet(clock);
        raw["hero"]["mana"] = json!(mana);
        id = store.append(&raw, 1000 + clock * 1000)?;
        expected = live.observe(id, &raw);
    }
    assert!(expected.mana_regen.is_none());
    assert_eq!(store.detail_at(id, Some(12.))?.replay.metrics, expected);
    Ok(())
}

#[test]
fn out_of_order_model_completions_do_not_replace_a_newer_simulation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(&dir.path().join("archive.db"))?;
    let mut capture = packet(12);
    // Purchases can be explored even when the captured game phase has ended
    // and no ability data was available in this fragment.
    capture["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
    capture.as_object_mut().unwrap().remove("abilities");
    let id = store.append(&capture, 123)?;
    let cursor = ReviewCursor {
        packet_id: store.detail_at(id, None)?.packet_id,
        requested_clock: None,
    };
    let config = AiConfig {
        enabled: true,
        ..Default::default()
    };
    let first = Simulation::prepare(
        store.connection(),
        id,
        cursor,
        dir.path(),
        &config,
        &uuid::Uuid::new_v4().to_string(),
    )?
    .unwrap();
    let second = Simulation::prepare(
        store.connection(),
        id,
        cursor,
        dir.path(),
        &config,
        &uuid::Uuid::new_v4().to_string(),
    )?
    .unwrap();
    let newer = OverlayPlan {
        hero: "sniper".into(),
        selected_intent: "control".into(),
        ..Default::default()
    };
    second.finish(store.connection(), Ok(newer.clone()))?;
    first.finish(
        store.connection(),
        Err(anyhow::anyhow!("Older run timed out")),
    )?;
    assert_eq!(store.detail_at(id, None)?.replay.simulated, Some(newer));
    assert!(store.detail_at(id, None)?.replay.recorded.is_none());
    Ok(())
}

#[test]
fn recommendation_history_preserves_actual_application_clock_without_duplicate_generating_states()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(&dir.path().join("archive.db"))?;
    let id = store.append(&packet(10), 1000)?;
    let mut plan = OverlayPlan {
        hero: "sniper".into(),
        selected_intent: "farm".into(),
        purchases: vec![crate::model::PurchaseOption {
            item: "boots".into(),
            reason: "Mobility".into(),
            cost: 500,
            ..Default::default()
        }],
        ..Default::default()
    };
    record_visible(store.connection(), id, Some(&plan))?;
    store.append(&packet(15), 2000)?;
    plan.generating = true;
    record_visible(store.connection(), id, Some(&plan))?;
    let first = store.recommendations(id)?;
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].clock, Some(10.));
    store.append(&packet(25), 3000)?;
    plan.generating = false;
    plan.purchases[0].item = "blink".into();
    record_visible(store.connection(), id, Some(&plan))?;
    let history = store.recommendations(id)?;
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.entries[1].clock, Some(25.));
    assert_eq!(history.entries[1].purchases[0].item, "blink");
    assert_eq!(
        store.detail_at(id, Some(10.))?.recommendation_history,
        history
    );
    store.append(&packet(40), 4000)?;
    record_visible(store.connection(), id, None)?;
    assert!(
        store
            .recommendations(id)?
            .entries
            .last()
            .unwrap()
            .purchases
            .is_empty()
    );
    assert_eq!(store.recommendations(id)?.entries.len(), 3);
    Ok(())
}
