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
fn scale_preserves_logical_geometry_and_transforms_only_overlay_layer() {
    for compact in [false, true] {
        let (mut app, _commands, _directory) = archived_app();
        app.interactive = true;
        app.prefs.compact = compact;
        let ctx = egui::Context::default();
        let size = egui::vec2(600., 800.);
        let base = overlay_layout(&ctx, &mut app, size, vec![]);

        for percent in [90, 101, 125, 150] {
            app.prefs.scale_percent[compact as usize] = percent;
            let scaled = overlay_layout(&ctx, &mut app, size, vec![]);
            assert!((scaled.height - base.height).abs() < 0.1);
            let transform = ctx
                .layer_transform_to_global(egui::LayerId::new(
                    egui::Order::Middle,
                    egui::Id::new("overlay_canvas"),
                ))
                .unwrap();
            assert!((transform.scaling - percent as f32 / 100.).abs() < 0.001);
            let bg = ctx.layer_transform_to_global(egui::LayerId::background());
            assert!(bg.is_none_or(|t| t == egui::emath::TSTransform::IDENTITY));
        }
    }
}

#[test]
fn existing_preferences_default_to_full_size() {
    let old: OverlayPrefs =
        serde_json::from_value(json!({"position":[41,95],"opacity":0.52})).unwrap();
    assert!(!old.compact);
    assert_eq!(old.position, [41., 95.]);
    assert_eq!(old.opacity, 0.52);
}
