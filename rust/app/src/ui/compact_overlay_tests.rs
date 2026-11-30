use super::*;
use crate::model::{BuildIntent, BuildPurpose, OverlayPlan, PurchaseOption};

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
