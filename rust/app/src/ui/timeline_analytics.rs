#[cfg(test)]
use super::GREEN;
#[cfg(test)]
use crate::{
    i18n::Language,
    model::{LocalCombatEvent, LocalCombatKind},
    store::{
        activity_analytics::ItemMoment,
        death_analytics::{DeathMoment, DeathSpell, DeathSpellStatus},
    },
};
pub(super) use dota_review::timeline_analytics::*;
#[cfg(test)]
use eframe::egui::{self, Color32, Rect, Sense, pos2, vec2};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouping_uses_anchor_and_keeps_every_timestamp() {
        assert_eq!(
            grouped_centers(&[10., 10., 19., 35., 60.], 24.),
            vec![0..3, 3..4, 4..5]
        );
        assert_eq!(grouped_centers(&[10., 34.], 24.), vec![0..1, 1..2]);
        assert!(grouped_centers(&[], 24.).is_empty());
    }

    #[test]
    fn readiness_bounds_are_conservative_and_unknown_is_not_guessed() {
        let l = Language::default();
        assert_eq!(
            ready_span(Some(2.9), Some(5.1), l),
            Some(format!("2\u{2013}6 {}", l.text("s")))
        );
        assert_eq!(
            ready_span(Some(4.9), None, l),
            Some(format!("\u{2265}4 {}", l.text("s")))
        );
        assert_eq!(ready_span(Some(0.), None, l), None);
        assert_eq!(ready_span(None, Some(10.), l), None);
        assert_eq!(ready_span(Some(f64::NAN), None, l), None);
    }

    #[test]
    fn visible_items_include_fractional_final_clock_not_nonfinite() {
        assert!(in_range(10.8, 1., 10.));
        assert!(!in_range(11., 1., 10.));
        assert!(!in_range(f64::NAN, 1., 10.));
    }

    #[test]
    fn skull_evidence_matches_only_near_unique_death_events() {
        let mut event = LocalCombatEvent {
            clock: 100.,
            kind: LocalCombatKind::Death,
            other_slot: None,
        };
        let moments = [
            DeathMoment {
                clock: 99.,
                ..Default::default()
            },
            DeathMoment {
                clock: 101.,
                ..Default::default()
            },
        ];
        assert!(matching_death(&event, &moments).is_none());
        event.clock = 101.2;
        assert_eq!(
            matching_death(&event, &moments).map(|d| d.clock),
            Some(101.)
        );
        event.clock = 105.;
        assert!(matching_death(&event, &moments).is_none());
        event.clock = 101.;
        event.kind = LocalCombatKind::Kill;
        assert!(matching_death(&event, &moments).is_none());
    }

    #[test]
    fn only_known_spell_states_are_displayed() {
        let l = Language::default();
        assert!(spell_state(&DeathSpell::default(), l).is_none());
        let mut spell = DeathSpell {
            status: DeathSpellStatus::Ready,
            ready_elapsed_min: Some(12.),
            ready_elapsed_max: None,
            ..Default::default()
        };
        let (ready, color) = spell_state(&spell, l).unwrap();
        assert!(ready.contains(l.text("Ready")));
        assert!(ready.contains("\u{2265}12"));
        assert_eq!(color, GREEN);
        spell.status = DeathSpellStatus::Cooldown;
        spell.cooldown_remaining = Some(3.2);
        assert!(spell_state(&spell, l).unwrap().0.is_empty());
        spell.cooldown_remaining = None;
        assert_eq!(
            spell_state(&spell, l).unwrap().0,
            l.text("Cooldown unknown")
        );
        spell.status = DeathSpellStatus::NoMana;
        assert_eq!(spell_state(&spell, l).unwrap().0, l.text("Not enough mana"));
    }

    #[test]
    fn death_spell_cooldown_uses_shared_radial_sector_and_seconds() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let chat = crate::chat_text::ChatText::new(dir.path().to_owned());
        let mut icons = crate::icons::Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let mut analytics = Analytics {
            items: &[],
            deaths: &[],
            icons: &mut icons,
            chat: &chat,
            local_hero: None,
        };
        let spell = DeathSpell {
            name: "sniper_shrapnel".into(),
            status: DeathSpellStatus::Cooldown,
            cooldown_remaining: Some(3.2),
            cooldown_total: Some(10.),
            ..Default::default()
        };
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| spell_icon(ui, &mut analytics, &spell));
        });
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Mesh(mesh) if mesh.vertices.len() > 3 && mesh.vertices[0].color == Color32::from_black_alpha(170))));
        assert!(
            output.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Text(text) if text.galley.job.text == "4")
            )
        );
    }
    #[test]
    fn clicking_a_single_item_portrait_seeks_its_observation() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let chat = crate::chat_text::ChatText::new(dir.path().to_owned());
        // No game asset server is necessary for the fallback portrait.
        let mut config = crate::config::Config::default();
        config.port = 0;
        let mut icons = crate::icons::Icons::new(config);
        let moments = [ItemMoment {
            clock: 45.,
            item: "item_blink".into(),
        }];
        let mut analytics = Analytics {
            items: &moments,
            deaths: &[],
            icons: &mut icons,
            chat: &chat,
            local_hero: None,
        };
        let mut point = egui::Pos2::ZERO;
        let mut chosen = None;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 120.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (lane, _) =
                            ui.allocate_exact_size(vec2(260., ITEM_HEIGHT), Sense::hover());
                        let x = |t| lane.left() + lane.width() * (t / 100.) as f32;
                        point = pos2(x(45.), lane.center().y - 1.5);
                        if let Some(clock) = items(ui, lane, [0., 100.], x, &mut analytics) {
                            chosen = Some(clock);
                        }
                    });
                },
            );
            point
        };
        let pointer = frame(vec![]);
        frame(vec![egui::Event::PointerMoved(pointer)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(chosen, Some(45.));
    }
}
