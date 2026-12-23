//! Deterministic fixtures used only when the editor's Sample switch is enabled.
use super::{
    overlay_contract::SignalRef,
    overlay_document::{Node, Window},
    *,
};
use crate::model::{
    BuildIntent, BuildPurpose, NetworkGame, OverlayPlan, PartyPeer, PurchaseOption,
};
use serde_json::json;

/// Preview inputs are ephemeral; neither these states nor their fixtures become block settings.
pub(super) fn modes(plugin: &str) -> &'static [(&'static str, &'static str)] {
    if plugin == "roshan" {
        &[
            ("game_clock", "Game clock estimate"),
            ("upper_pit", "Upper pit"),
            ("lower_pit", "Lower pit"),
            ("moving_upper", "Moving to upper pit"),
            ("moving_lower", "Moving to lower pit"),
            ("roshan_dead", "Roshan defeated"),
            ("respawn_possible", "May have respawned"),
            ("stale", "Stale data"),
            ("offline", "No data"),
        ]
    } else if matches!(plugin, "players" | "combat_combo") {
        &[
            ("default", "Live example"),
            ("ready", "Spells ready"),
            ("cooldown", "Waiting for cooldowns"),
            ("mana", "Not enough mana"),
            ("dead", "Hero is dead"),
            ("updating", "Updating recommendations"),
            ("error", "AI block temporarily paused. Refresh to retry."),
            ("offline", "No data"),
        ]
    } else if plugin == "recommendations" {
        &[
            ("default", "Live example"),
            ("updating", "Updating recommendations"),
            ("offline", "No data"),
        ]
    } else {
        &[
            ("default", "Live example"),
            ("dead", "Hero is dead"),
            ("offline", "No data"),
        ]
    }
}

pub(super) fn scenario(mode: &str) -> UiSnapshot {
    let mut snapshot = snapshot();
    if mode == "offline" {
        snapshot.live = None;
        snapshot.health.last_received = None;
        snapshot.overlay_plan = None;
        snapshot.teammates.clear();
        snapshot.party.contacts.clear();
        return snapshot;
    }
    if let Some(raw) = snapshot.live.as_mut() {
        if mode == "game_clock" {
            raw.as_object_mut().unwrap().remove("dk2b_roshan");
            raw["map"]["clock_time"] = 157.into();
        }
        if [
            "upper_pit",
            "lower_pit",
            "moving_upper",
            "moving_lower",
            "roshan_dead",
        ]
        .contains(&mode)
        {
            raw["dk2b_roshan"]["location"] =
                if mode == "roshan_dead" { "dead" } else { mode }.into();
        }
        if mode == "roshan_dead" {
            raw["map"]["roshan_state"] = "respawn_base".into();
            raw["map"]["roshan_state_end_seconds"] = 274.into();
        }
        if mode == "respawn_possible" {
            raw.as_object_mut().unwrap().remove("dk2b_roshan");
            raw["map"]["roshan_state"] = "respawn_variable".into();
            raw["map"]["roshan_state_end_seconds"] = 80.into();
        }
        if mode == "stale" {
            raw["dk2b_roshan"]["observed_at_ms"] = 0.into();
        }
        if mode == "dead" {
            raw["hero"]["alive"] = false.into();
            raw["hero"]["health"] = 0.into();
            raw["hero"]["respawn_seconds"] = 32.into();
        }
        if ["ready", "cooldown", "mana"].contains(&mode) {
            raw["hero"]["mana"] = if mode == "mana" { 25 } else { 1200 }.into();
            raw["hero"]["max_mana"] = 1200.into();
            for ability in raw["abilities"].as_object_mut().unwrap().values_mut() {
                ability["cooldown"] = if mode == "cooldown" { 18 } else { 0 }.into();
                ability["can_cast"] = (mode == "ready").into();
            }
        }
    }
    if let Some(plan) = snapshot.overlay_plan.as_mut() {
        plan.generating = mode == "updating";
        if mode == "error" {
            plan.task_errors
                .insert("combat_combo".into(), "Preview: invalid response".into());
        }
    }
    snapshot
}

pub(super) fn snapshot() -> UiSnapshot {
    let purchases = |items: &[(&str, u64)]| {
        items
            .iter()
            .map(|(item, cost)| PurchaseOption {
                item: (*item).into(),
                cost: *cost,
                reason: "Example: improve positioning and survive the next fight.".into(),
                reason_ru: "Пример: занять позицию и пережить следующий бой.".into(),
                reasons: BTreeMap::from([
                    (
                        "en".into(),
                        "Preview recommendation for the current situation.".into(),
                    ),
                    (
                        "ru".into(),
                        "Пример рекомендации для текущей ситуации.".into(),
                    ),
                    ("ja".into(), "現在の状況に合わせたプレビュー候補。".into()),
                ]),
            })
            .collect::<Vec<_>>()
    };
    let current = purchases(&[
        ("magic_wand", 460),
        ("force_staff", 2200),
        ("hurricane_pike", 4550),
        ("blink", 2250),
    ]);
    let intents = BuildPurpose::ALL
        .iter()
        .map(|purpose| {
            let items = match purpose {
                BuildPurpose::Survive | BuildPurpose::PhysicalDefense => purchases(&[
                    ("black_king_bar", 4050),
                    ("ghost", 1500),
                    ("force_staff", 2200),
                    ("aeon_disk", 3000),
                ]),
                BuildPurpose::AttackDamage | BuildPurpose::SpellDamage => purchases(&[
                    ("aghanims_scepter", 4200),
                    ("kaya", 2050),
                    ("blink", 2250),
                    ("refresher", 5000),
                ]),
                BuildPurpose::SaveAllies => purchases(&[
                    ("glimmer_cape", 2150),
                    ("force_staff", 2200),
                    ("lotus_orb", 3850),
                    ("guardian_greaves", 5050),
                ]),
                _ => current.clone(),
            };
            BuildIntent {
                id: purpose.key().into(),
                purpose: Some(*purpose),
                label: purpose.label(Language::English).into(),
                label_ru: purpose.label(Language::Russian).into(),
                purchases: items,
            }
        })
        .collect();
    let mut raw = json!({"map":{"clock_time":1000,"paused":false,"matchid":"1","game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS","daytime":true},
        "hero":{"name":"npc_dota_hero_enigma","level":14,"alive":true,"health":1120,"max_health":1400,"mana":576,"max_mana":700,"mana_regen":3.2},
        "player":{"kills":2,"deaths":0,"assists":1,"gold":340,"gpm":228,"xpm":377,"team_name":"radiant","player_slot":0},"abilities":{
        "ability0":{"name":"enigma_malefice","level":4,"can_cast":true,"cooldown":0,"max_cooldown":14,"mana_cost":110},
        "ability1":{"name":"enigma_demonic_conversion","level":4,"can_cast":false,"cooldown":12,"max_cooldown":35,"mana_cost":150},
        "ability2":{"name":"enigma_midnight_pulse","level":2,"can_cast":true,"cooldown":0,"max_cooldown":35,"mana_cost":110},
        "ability3":{"name":"enigma_black_hole","level":2,"can_cast":false,"cooldown":65,"max_cooldown":160,"mana_cost":400,"ultimate":true}},
        "items":{"teleport0":{"name":"item_tpscroll","cooldown":18,"max_cooldown":80,"can_cast":false},"neutral0":{"name":"item_trusty_shovel","cooldown":0,"can_cast":true}},
        "dk2b_roshan":{"location":"upper_pit","observed_at_ms":crate::model::now_ms()}});
    for (slot, item) in [
        "magic_wand",
        "power_treads",
        "blink",
        "black_king_bar",
        "force_staff",
        "ward_observer",
    ]
    .iter()
    .enumerate()
    {
        raw["items"][format!("slot{slot}")] =
            json!({"name":format!("item_{item}"),"cooldown":0,"can_cast":true});
    }
    for (slot, hero) in [
        "enigma",
        "crystal_maiden",
        "axe",
        "sniper",
        "witch_doctor",
        "pudge",
        "lina",
        "juggernaut",
        "lich",
        "windrunner",
    ]
    .iter()
    .enumerate()
    {
        raw["dk2b_draft"][slot.to_string()] = json!({"hero":hero});
    }
    let mut result = UiSnapshot {
        live_match_id: Some(1),
        health: crate::model::Health {
            last_received: Some(crate::model::now_ms()),
            ..Default::default()
        },
        live: Some(raw),
        metrics: crate::overlay_metrics::PlayerMetrics {
            gpm: Some(228.),
            xpm: Some(377.),
            mana_regen: Some(3.2),
            ..Default::default()
        },
        overlay_plan: Some(OverlayPlan {
            hero: "enigma".into(),
            recommendations_started: true,
            purchases: current,
            intents,
            selected_intent: "self".into(),
            combo: vec![
                "enigma_malefice".into(),
                "enigma_midnight_pulse".into(),
                "enigma_black_hole".into(),
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    result.farm.gpm = Some(228.);
    result.farm.cs_per_min = Some(5.4);
    result.party.endpoint_id = "preview-local".into();
    result.party.nickname = "Player".into();
    for (nickname, hero, ability, hp, mana) in [
        (
            "Mira",
            "crystal_maiden",
            "crystal_maiden_freezing_field",
            780,
            420,
        ),
        ("Artem", "axe", "axe_berserkers_call", 1480, 260),
    ] {
        let peer = crate::team_state::TeamMember {
            endpoint_id: format!("preview-{hero}"),
            nickname: nickname.into(),
            stale: false,
            proximity_trend: None,
            frame: crate::team_state::TeamFrame {
                dota_match_id: "1".into(),
                account_id: hero.into(),
                team: "radiant".into(),
                clock: 1000.,
                state: json!({"map":{"clock_time":1000},"hero":{"name":format!("npc_dota_hero_{hero}"),"level":12,"alive":true,"health":hp,"max_health":hp+300,"mana":mana,"max_mana":mana+200,"mana_regen":2.5},"player":{"kills":3,"deaths":2,"assists":8},"abilities":{"ability0":{"name":ability,"level":2,"cooldown":0,"can_cast":true,"mana_cost":100}},"items":{"teleport0":{"name":"item_tpscroll","cooldown":0,"can_cast":true}}}),
            },
        };
        result.party.sync_ms.insert(peer.endpoint_id.clone(), if nickname == "Mira" {28} else {54});
        result.party.contacts.push(PartyPeer {
            endpoint_id: peer.endpoint_id.clone(),
            nickname: nickname.into(),
            online: true,
            game: Some(NetworkGame::from_frame(&peer.frame)),
            ..Default::default()
        });
        result.teammates.push(peer);
    }
    result
}

pub(super) fn prepare(window: &Window) -> Window {
    let mut window = window.clone();
    fn fill(nodes: &mut [Node]) {
        for node in nodes {
            if node.plugin == "signal" && !node.inputs.contains_key("value") {
                node.inputs.insert(
                    "value".into(),
                    SignalRef::Game {
                        port: "gold".into(),
                    },
                );
            }
            fill(&mut node.children);
        }
    }
    for nodes in window.scenes.values_mut() {
        fill(nodes);
    }
    window
}
