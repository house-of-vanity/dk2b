use super::{Decoded, Entry, Icons};
use crate::{
    chat_text::ChatText,
    model::{OverlayPlan, UiSnapshot},
};
use eframe::egui::{self, Color32, epaint::Shape};
use serde_json::json;
use std::{collections::HashMap, sync::mpsc, time::Instant};

#[test]
fn hud_and_combo_use_grayscale_blue_and_original_art_as_cast_state_changes() {
    const SPELL: &str = "sniper_assassinate";
    let rgba = image::RgbaImage::from_raw(2, 1, vec![180, 80, 20, 255, 20, 220, 200, 140]).unwrap();
    let decoded = Decoded::from_rgba(&rgba, true);
    for (source, gray) in decoded
        .color
        .pixels
        .iter()
        .zip(&decoded.grayscale.as_ref().unwrap().pixels)
    {
        assert_eq!(
            (gray.r(), gray.g(), gray.a()),
            (gray.b(), gray.b(), source.a())
        );
        assert_ne!(source.r(), source.g());
    }
    let key = format!("abilities/{SPELL}");
    let (results, rx) = mpsc::sync_channel(1);
    let mut icons = Icons {
        entries: HashMap::from([(
            key.clone(),
            Entry {
                texture: None,
                grayscale: None,
                requested: Instant::now(),
            },
        )]),
        requests: mpsc::sync_channel(1).0,
        results: rx,
    };
    results.send((key.clone(), Some(decoded))).unwrap();
    let knowledge = ChatText::new(Default::default());
    let ctx = egui::Context::default();
    let mut snapshot = UiSnapshot {
        protocol_version: 4,
        live_match_id: Some(7),
        overlay_ai_enabled: true,
        live: Some(json!({
            "hero": {"name": "npc_dota_hero_sniper", "alive": true, "mana": 50},
            "abilities": {"ability0": {"name": SPELL, "level":0, "cooldown":0, "passive":false, "ultimate":true, "mana_cost":100, "can_cast":false}}
        })),
        overlay_plan: Some(OverlayPlan {
            hero: "sniper".into(),
            combo: vec![SPELL.into()],
            ..Default::default()
        }),
        ..Default::default()
    };
    for (level, mp, cast) in [(0, 50, false), (1, 50, false), (1, 200, true)] {
        let raw = snapshot.live.as_mut().unwrap();
        raw["abilities"]["ability0"]["level"] = json!(level);
        raw["abilities"]["ability0"]["can_cast"] = json!(cast);
        raw["hero"]["mana"] = json!(mp);
        for overlay in [false, true] {
            let frame = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if overlay {
                        crate::overlay_dashboard::show(
                            ui,
                            Some(&snapshot),
                            &mut icons,
                            &knowledge,
                            false,
                        );
                    } else {
                        crate::hud::render(
                            ui,
                            snapshot.live.as_ref(),
                            None,
                            &mut icons,
                            1.0,
                            false,
                            &knowledge,
                        );
                    }
                });
            });
            let entry = &icons.entries[&key];
            let original = entry.texture.as_ref().unwrap().id();
            let gray = entry.grayscale.as_ref().unwrap().id();
            assert_ne!(original, gray);
            let meshes = frame
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Mesh(mesh) if mesh.texture_id == original || mesh.texture_id == gray => {
                        Some(mesh)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                meshes.len(),
                1,
                "Unexpected spell layers, level={level}, mana={mp}, overlay={overlay}"
            );
            let mesh = meshes[0];
            assert_eq!(mesh.texture_id, if cast { original } else { gray });
            let tint = mesh.vertices[0].color;
            assert!(mesh.vertices.iter().all(|v| v.color == tint));
            if cast {
                assert_eq!(tint, Color32::WHITE);
            } else if level == 0 {
                assert_eq!(tint.r(), tint.g());
                assert_eq!(tint.g(), tint.b());
            } else {
                assert!(tint.b() > tint.g() && tint.g() > tint.r());
            }
        }
    }
}
