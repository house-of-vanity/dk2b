use super::*;
use crate::model::{BuildIntent, BuildPurpose, OverlayPlan, PurchaseOption};

#[test]
fn existing_compact_hud_fits_inventory_gap_and_keeps_counters_readable() {
    use super::super::{overlay_document::Node, overlay_editor::sample_snapshot};
    for language in [Language::Russian, Language::English] {
        let (mut app, _, _dir) = archived_app();
        let mut profile = app.prefs.layouts.active_profile().clone();
        profile.id = "compact-hud".into();
        profile.windows[0].scenes.get_mut("match").unwrap()[2]
            .children
            .insert(2, Node::new("boss", "roshan", json!({"appearance":"wide"})));
        app.prefs.layouts.active = profile.id.clone();
        app.prefs.layouts.profiles.push(profile);
        let key = "compact-hud/main/recommendations";
        app.prefs.block_state.insert(key.into(), true);
        app.prefs.install_compact_views();
        app.prefs.layouts.validate().unwrap();
        assert!(app.prefs.block_state[key]);
        assert_eq!(app.prefs.overlay_width(4), 224.);
        assert_eq!(app.prefs.overlay_width(6), 224.);
        let ctx = egui::Context::default();
        install_font(&ctx);
        app.apply_language(&ctx, language);
        app.prefs.scale_percent = [100, 100];
        let mut snapshot = sample_snapshot();
        snapshot.teammates.clear();
        snapshot.overlay_plan.as_mut().unwrap().purchases =
            ["wraith_band", "tango", "boots_of_speed", "iron_branch"]
                .map(|item| PurchaseOption {
                    item: item.into(),
                    cost: 505,
                    ..Default::default()
                })
                .into();
        app.snapshot = Some(std::sync::Arc::new(snapshot));
        for width in [180., 224., 360.] {
            app.prefs.layouts.profiles[1].windows[0].width = Some(width);
            let size = egui::vec2(width, 250.);
            let mut last_height = None;
            for count in 4..=6 {
                let snap = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
                let raw = snap.live.as_mut().unwrap();
                for i in 4..6 {
                    if i < count {
                        raw["abilities"][format!("ability{i}")] = json!({"name":format!("enigma_extra_{i}"),"level":1,"can_cast":true,"cooldown":0});
                    } else {
                        raw["abilities"]
                            .as_object_mut()
                            .unwrap()
                            .remove(&format!("ability{i}"));
                    }
                }
                let gold = if count == 6 { 99999 } else { 228 };
                snap.metrics.gpm = Some(gold as f64);
                app.overlay_spell_slots = count;
                let layout = overlay_layout(&ctx, &mut app, size, vec![]);
                let gpm = visible(&layout.labels, &format!("GPM {gold}"), size);
                let xpm = visible(&layout.labels, "XPM 377", size);
                assert!(gpm.rect.right() < xpm.rect.left());
                if width == 224. {
                    let left = visible(&layout.labels, "Boots Of Speed", size);
                    let right = visible(&layout.labels, "Iron Branch", size);
                    assert!((89. ..=96.).contains(&(right.rect.left() - left.rect.left())));
                    assert!(left.rect.right() < right.rect.left() - 20.);
                }
                if width >= 224. {
                    assert!(xpm.rect.height() >= 11.);
                    assert!(layout.height < 121., "solo height {}", layout.height);
                    assert_eq!(*last_height.get_or_insert(layout.height), layout.height);
                }
                for purpose in BuildPurpose::SHOP_FOCUSES {
                    visible(&layout.labels, crate::phosphor::glyph(purpose.icon()), size);
                }
            }
        }
    }
}

#[test]
fn free_canvas_is_retained_and_the_new_profile_remembers_the_shop() {
    use super::super::overlay_document::Node;
    let (mut app, _, _dir) = archived_app();
    let scene = app.prefs.layouts.profiles[0].windows[0]
        .scenes
        .get_mut("match")
        .unwrap();
    let mut canvas = Node::new("root", "canvas", json!({"height":162.6875}));
    canvas.children = std::mem::take(scene);
    canvas.children[2].plugin = "canvas".into();
    canvas.children.push(Node::new("boss", "roshan", json!({})));
    scene.push(canvas);
    app.prefs.shop_expanded = true;
    app.prefs
        .block_state
        .insert("default/main/recommendations".into(), true);
    let old = app.prefs.layouts.active_profile().clone();
    app.prefs.install_compact_views();
    assert_eq!(app.prefs.layouts.profiles[0], old);
    assert_eq!(app.prefs.layouts.active, "compact-hud");
    let key = "compact-hud/main/recommendations";
    assert!(!app.prefs.block_state[key]);
    app.interactive = true;
    let ctx = egui::Context::default();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live_match_id = Some(MATCH);
    snapshot.live = Some(
        json!({"map":{"clock_time":130},"hero":{"name":"npc_dota_hero_axe","health":500,"mana":150}}),
    );
    let first = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]);
    assert!(first.height < 80., "solo height {}", first.height);
    let button = visible(&first.labels, "Recommendations", OVERLAY_SIZE)
        .rect
        .center();
    overlay_gesture(&ctx, &mut app, egui::PointerButton::Primary, button, button);
    assert!(app.prefs.block_state[key]);
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).live_match_id = Some(MATCH + 1);
    let mut expanded = first.height;
    for _ in 0..15 {
        expanded = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]).height;
    }
    assert!(
        expanded > first.height + 35.,
        "{} -> {}",
        first.height,
        expanded
    );
    app.persist_prefs(true);
    let mut saved: OverlayPrefs =
        serde_json::from_slice(&std::fs::read(&app.prefs_path).unwrap()).unwrap();
    saved.install_compact_views();
    assert!(saved.block_state[key]);
    assert_eq!(saved.layouts.profiles.len(), 2);
}

#[test]
fn pause_grid_and_menu_switch_without_overflow_or_item_suggestions() {
    for language in [Language::Russian, Language::English] {
        for width in [180., 280., 500.] {
            let (mut app, _, _dir) = archived_app();
            let ctx = egui::Context::default();
            app.apply_language(&ctx, language);
            app.prefs.layouts.profiles[0].windows[0].width = Some(width);
            let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
            snapshot.party.endpoint_id = "local".into();
            snapshot.party.nickname = "Self".into();
            snapshot.party.members.push(crate::model::PartyPeer {
                nickname: "Peer".into(),
                endpoint_id: "remote".into(),
                online: true,
                ..Default::default()
            });
            snapshot.party.sync_ms.insert("remote".into(), 54);
            let size = egui::vec2(width + 10., 350.);
            let menu = overlay_layout(&ctx, &mut app, size, vec![]);
            assert!(menu.height < 80., "menu height {}", menu.height);
            for name in ["Peer", "Self", "54"] {
                visible(&menu.labels, name, size);
            }
            app.pause_review = pause_review::PauseReview::sample();
            let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
            snapshot.live_match_id = Some(MATCH);
            snapshot.live = Some(
                json!({"map":{"paused":true,"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"}}),
            );
            let paused = overlay_layout(&ctx, &mut app, size, vec![]);
            for name in ["GPM", "XPM", "≈8.5", "50%", "87 / 12"] {
                let label = visible(&paused.labels, name, size);
                assert!(
                    label.clip.expand(1.).contains_rect(label.rect),
                    "{name} clipped at {width}"
                );
            }
            assert!(paused.height <= if width >= 280. { 141. } else { 220. });
            assert!(!paused.labels.iter().any(|l| l.text == "Recommendations"));
        }
    }
}

#[test]
fn switch_sizes_refresh_and_stable_numeric_layout() {
    for language in crate::i18n::LOCALES.iter().map(|locale| locale.language()) {
        let (mut app, commands, _directory) = archived_app();
        app.interactive = true;
        let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
        snapshot.live_match_id = Some(MATCH);
        snapshot.metrics.gpm = Some(382.);
        snapshot.metrics.xpm = Some(667.);
        snapshot.overlay_plan = Some(OverlayPlan {
            hero: "sniper".into(),
            purchases: ["blink", "power_treads", "black_king_bar"]
                .into_iter()
                .map(|item| PurchaseOption {
                    item: item.into(),
                    ..Default::default()
                })
                .collect(),
            intents: [BuildPurpose::Farm, BuildPurpose::Survive]
                .into_iter()
                .map(|purpose| BuildIntent {
                    id: purpose.key().into(),
                    purpose: Some(purpose),
                    ..Default::default()
                })
                .collect(),
            selected_intent: "farm".into(),
            ..Default::default()
        });
        let ctx = egui::Context::default();
        install_font(&ctx);
        app.apply_language(&ctx, language);
        let full = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]);
        app.prefs.compact = true;
        let size = egui::vec2(244., 260.);
        let mini = overlay_layout(&ctx, &mut app, size, vec![]);
        assert!(mini.height < full.height);
        let snap = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        snap.metrics.gpm = Some(99999.);
        snap.overlay_plan.as_mut().unwrap().generating = true;
        let changed = overlay_layout(&ctx, &mut app, size, vec![]);
        assert_eq!(mini.height, changed.height);
        assert!(commands.try_recv().is_err());
        app.prefs.scale_percent = [125, 110];
        app.persist_prefs(false);
        app.persist_prefs(true);
        let saved: OverlayPrefs =
            serde_json::from_slice(&std::fs::read(&app.prefs_path).unwrap()).unwrap();
        assert_eq!(saved.scale_percent, [125, 110]);
        assert!(saved.compact);
    }
}

#[test]
fn zoom_rasterizes_at_monitor_density_and_keeps_logical_hit_targets() {
    for compact in [false, true] {
        let (mut app, _commands, _directory) = archived_app();
        app.interactive = true;
        app.prefs.compact = compact;
        let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        snapshot.live_match_id = Some(MATCH);
        snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
        app.overlay_spell_slots = 6;
        let ctx = egui::Context::default();
        install_font(&ctx);
        let size = egui::vec2(600., 800.);
        let base = overlay_layout(&ctx, &mut app, size, vec![]);

        for percent in [60, 100, 125, 150, 250] {
            app.prefs.scale_percent[compact as usize] = percent;
            let scaled = overlay_layout(&ctx, &mut app, size, vec![]);
            assert!(
                (scaled.height - base.height).abs() <= 2.,
                "{compact} {percent}%: {} vs {}",
                scaled.height,
                base.height
            );
            let overlay = egui::ViewportId::from_hash_of("doka_overlay");
            let zoom = app.prefs.scale();
            for dpi in [1., 1.25, 2.] {
                let at = egui::pos2(62., 35.);
                let mut input = egui::RawInput {
                    viewport_id: overlay,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size * zoom)),
                    events: vec![egui::Event::PointerMoved(at * zoom)],
                    ..Default::default()
                };
                input
                    .viewports
                    .entry(overlay)
                    .or_default()
                    .native_pixels_per_point = Some(dpi);
                let output = ctx.run(input, |ctx| {
                    assert!(ctx.pointer_hover_pos().unwrap().distance(at) < 0.01);
                    assert!((ctx.content_rect().size() - size).length() < 0.01);
                    app.overlay_panel(ctx);
                });
                assert_eq!(output.pixels_per_point, dpi * zoom);
                let stats = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.job.text.starts_with("GPM ") => Some(t),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(stats.galley.pixels_per_point, dpi * zoom);
            }
        }
        let _ = ctx.run(Default::default(), |ctx| {
            assert_eq!(ctx.pixels_per_point(), 1.)
        });
    }
}

#[test]
fn existing_preferences_default_to_full_size() {
    let old: OverlayPrefs =
        serde_json::from_value(json!({"position":[41,95],"opacity":0.52})).unwrap();
    assert!(!old.compact);
    assert_eq!(old.position, [41., 95.]);
    assert_eq!(old.opacity, 0.52);
    assert_eq!(old.scale_percent, [150, 150]);
    let saved: OverlayPrefs = serde_json::from_value(json!({"scale_percent":[95,125]})).unwrap();
    assert_eq!(saved.scale_percent, [95, 125]);
}
