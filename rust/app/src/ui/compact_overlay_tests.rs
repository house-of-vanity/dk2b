use super::*;
use crate::model::{BuildIntent, BuildPurpose, OverlayPlan, PurchaseOption};
use crate::phosphor::glyph;

#[test]
fn switch_size_and_use_four_styles_and_refresh_at_game_size() {
    for language in [Language::English, Language::Russian] {
        let (mut app, commands, _directory) = archived_app();
        app.interactive = true;
        let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
        snapshot.live_match_id = Some(MATCH);
        snapshot.metrics.gpm = Some(382.0);
        snapshot.metrics.xpm = Some(667.0);
        let styles = [
            BuildPurpose::Farm,
            BuildPurpose::AttackDamage,
            BuildPurpose::SpellDamage,
            BuildPurpose::Survive,
        ];
        snapshot.overlay_plan = Some(OverlayPlan {
            hero: "sniper".into(),
            combo: vec!["spell_0".into()],
            selected_intent: "farm".into(),
            purchases: ["blink", "power_treads", "black_king_bar"]
                .into_iter()
                .map(|item| PurchaseOption {
                    item: item.into(),
                    ..Default::default()
                })
                .collect(),
            intents: styles
                .iter()
                .map(|style| BuildIntent {
                    id: style.key().into(),
                    purpose: Some(*style),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let ctx = egui::Context::default();
        ctx.style_mut(|style| {
            style.interaction.tooltip_delay = 0.;
            style.interaction.show_tooltips_only_when_still = false;
        });
        app.apply_language(&ctx, language);
        let full = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]);
        let shrink = visible(&full.labels, glyph("arrows-in"), OVERLAY_SIZE)
            .rect
            .center();
        click_overlay_at(&ctx, &mut app, OVERLAY_SIZE, shrink);
        assert!(app.prefs.compact);
        let size = egui::vec2(app.prefs.overlay_width(), 84.0);
        let _ = overlay_layout(&ctx, &mut app, size, vec![]);
        let mini = overlay_layout(&ctx, &mut app, size, vec![]);
        visible(&mini.labels, "GPM 382", size);
        visible(&mini.labels, "XPM 667", size);
        assert!(mini.height + 2. * app.prefs.panel_margin() < size.y);
        let mini_area = (mini.height + 2. * app.prefs.panel_margin() + 1.4) * size.x;
        let full_area = (full.height + 25.4) * OVERLAY_SIZE.x;
        assert!(
            full_area / mini_area >= 5.5,
            "Expected roughly a sixfold reduction: {full_area} / {mini_area}"
        );
        let mut previous = None;
        for style in styles {
            let button = visible(&mini.labels, glyph(style.icon()), size).rect;
            assert!(previous.is_none_or(|right| right < button.left()));
            previous = Some(button.right());
            // egui suppresses tooltips for movements immediately after a click.
            for _ in 0..10 {
                overlay_layout(&ctx, &mut app, size, vec![]);
            }
            overlay_layout(
                &ctx,
                &mut app,
                size,
                vec![egui::Event::PointerMoved(button.center())],
            );
            overlay_layout(&ctx, &mut app, size, vec![]);
            let hovered = overlay_layout(&ctx, &mut app, size, vec![]);
            visible(&hovered.labels, style.label(language), size);
            assert_eq!(hovered.height, mini.height);
            click_overlay_at(&ctx, &mut app, size, button.center());
            if style != BuildPurpose::Farm {
                assert!(
                    matches!(commands.try_recv(), Ok(ClientCommand::SelectBuildIntent {match_id: MATCH, intent_id}) if intent_id == style.key())
                );
            }
        }
        let refresh = visible(&mini.labels, glyph("arrow-clockwise"), size).rect;
        assert!(previous.unwrap() < refresh.left());
        click_overlay_at(&ctx, &mut app, size, refresh.center());
        assert!(matches!(
            commands.try_recv(),
            Ok(ClientCommand::RefreshOverlayPlan { match_id: MATCH })
        ));
        app.persist_prefs();
        let saved: OverlayPrefs =
            serde_json::from_slice(&std::fs::read(&app.prefs_path).unwrap()).unwrap();
        assert!(saved.compact);
        click_overlay_at(
            &ctx,
            &mut app,
            size,
            visible(&mini.labels, glyph("arrows-out"), size)
                .rect
                .center(),
        );
        assert!(!app.prefs.compact);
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
