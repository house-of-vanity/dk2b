#[cfg(test)]
use super::timeline_analytics::Analytics;
#[cfg(test)]
use crate::model::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind};
pub(super) use dota_review::timeline::*;
#[cfg(test)]
use eframe::egui::{self, Rect, pos2, vec2};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TavernInterval;

    #[test]
    fn clicking_skull_pins_full_card_and_allows_spell_help() {
        use crate::store::death_analytics::{DeathMoment, DeathSpell, DeathSpellStatus};
        let ctx = egui::Context::default();
        let event = LocalCombatEvent {
            clock: 20.,
            kind: LocalCombatKind::Death,
            other_slot: None,
        };
        let deaths = [DeathMoment {
            clock: 20.,
            observed_clock: Some(20.),
            gold: Some(200),
            spells: vec![DeathSpell {
                name: "axe_berserkers_call".into(),
                level: Some(2),
                status: DeathSpellStatus::Cooldown,
                cooldown_remaining: Some(9.),
                cooldown_total: Some(12.),
                ..Default::default()
            }],
            ..Default::default()
        }];
        let dir = tempfile::tempdir().unwrap();
        let chat = crate::chat_text::ChatText::new(dir.path().into());
        let mut icons = crate::icons::Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let rect = Rect::from_min_size(pos2(100., 50.), vec2(30., 17.));
        let p = rect.center();
        let mut draw = |events: Vec<egui::Event>| {
            let mut seek = None;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut analytics = Analytics {
                            items: &[],
                            deaths: &deaths,
                            icons: &mut icons,
                            chat: &chat,
                            local_hero: Some("axe"),
                        };
                        seek = marker(
                            ui,
                            rect,
                            std::slice::from_ref(&event),
                            0,
                            &Default::default(),
                            Some(&mut analytics),
                        );
                    });
                    chat.show_active_card(ctx, &mut icons);
                },
            );
            (seek, out)
        };
        fn has(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.job.text.contains(text),
                egui::Shape::Vec(v) => v.iter().any(|s| has(s, text)),
                _ => false,
            }
        }
        let _ = draw(vec![]);
        let click = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        draw(vec![egui::Event::PointerMoved(p), click(true)]);
        assert_eq!(draw(vec![click(false)]).0, Some(20.));
        draw(vec![]);
        let key = egui::Id::new(("death-spell-test", "axe_berserkers_call"));
        let spell = ctx.data(|d| d.get_temp::<Rect>(key)).unwrap();
        draw(vec![egui::Event::PointerMoved(spell.center())]);
        let (_, out) = draw(vec![]);
        assert!(
            out.shapes
                .iter()
                .any(|s| has(&s.shape, "Spell status at death"))
        );
        assert!(
            out.shapes.iter().any(|s| has(&s.shape, "Cooldown: 9")),
            "Pinned spell help did not appear"
        );
    }

    #[test]
    fn local_combat_icons_keep_killer_left_and_victim_right() {
        let mut heroes: [Option<String>; 10] = Default::default();
        heroes[7] = Some("axe".into());
        let mut event = LocalCombatEvent {
            clock: 10.,
            kind: LocalCombatKind::Kill,
            other_slot: Some(7),
        };
        assert_eq!(
            combat_pair(&event, Some("npc_dota_hero_sniper"), &heroes),
            [Some("sniper"), Some("axe")]
        );
        event.kind = LocalCombatKind::Death;
        assert_eq!(
            combat_pair(&event, Some("sniper"), &heroes),
            [Some("axe"), Some("sniper")]
        );
        event.other_slot = None;
        assert_eq!(
            combat_pair(&event, Some("sniper"), &heroes),
            [None, Some("sniper")]
        );
    }

    #[test]
    fn paints_only_observed_tavern_intervals_and_keeps_short_spans_visible() {
        let ctx = egui::Context::default();
        let history = ArchiveTimeline {
            notes: vec![],
            events: vec![],
            tavern: vec![
                TavernInterval {
                    start: -4.,
                    end: -2.,
                },
                TavernInterval {
                    start: 20.,
                    end: 30.,
                },
                TavernInterval {
                    start: 45.,
                    end: 45.,
                },
                TavernInterval {
                    start: 100.,
                    end: 100.,
                },
            ],
        };
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(350.);
                rail(
                    ui,
                    [0., 100.],
                    0.,
                    &history,
                    &Default::default(),
                    ui.id(),
                    None,
                );
            });
        });
        let red: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == TAVERN => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(red.len(), 3);
        assert!(red[0].width() > 10. && red[1].width() >= 1.0 && red[2].width() >= 1.0);
        assert!(red[0].right() < red[1].left() && red[1].right() < red[2].left());
    }
}
