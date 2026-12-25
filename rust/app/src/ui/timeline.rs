use super::{
    GREEN, MUTED, clock_label,
    timeline_analytics::{self, Analytics},
};
use crate::i18n::{Language, lang, tr};
use crate::model::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind};
use crate::phosphor::glyph;
use eframe::egui::{self, Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui, pos2, vec2};

const DEATH: Color32 = Color32::from_rgb(255, 139, 143);
const TAVERN: Color32 = Color32::from_rgb(193, 65, 77);
const MARK_HEIGHT: f32 = 17.0;
const MARK_WIDTH: f32 = 30.0;

pub(super) fn rail(
    ui: &mut Ui,
    [first, last]: [f64; 2],
    mut clock: f64,
    history: &ArchiveTimeline,
    heroes: &[Option<String>; 10],
    label: Id,
    mut analytics: Option<Analytics<'_>>,
) -> (Option<f64>, bool) {
    let from = history.events.partition_point(|e| e.clock < first);
    // A snapshot stamped 273 can already contain a kill timed 273.266.
    // The final integer game-clock tick includes that fraction of a second.
    let to = history
        .events
        .partition_point(|e| e.clock <= last || (last.fract() == 0.0 && e.clock.floor() == last));
    let events = &history.events[from..to];
    let markers_h = if events.is_empty() { 0.0 } else { MARK_HEIGHT };
    let items_h = if analytics
        .as_ref()
        .is_some_and(|a| timeline_analytics::any_items(a.items, first, last))
    {
        timeline_analytics::ITEM_HEIGHT
    } else {
        0.
    };
    let height = ui
        .text_style_height(&egui::TextStyle::Body)
        .max(ui.spacing().interact_size.y);
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height + markers_h + items_h),
        Sense::hover(),
    );
    let body = egui::TextStyle::Body.resolve(ui.style());
    let start = ui
        .painter()
        .layout_no_wrap(clock_label(first), body.clone(), MUTED);
    let end = ui.painter().layout_no_wrap(clock_label(last), body, MUTED);
    let gap = ui.spacing().item_spacing.x;
    let mut rect = Rect::from_min_max(pos2(row.left(), row.top() + markers_h + items_h), row.max);
    if row.width() >= start.size().x + end.size().x + 2.0 * gap + 45.0 {
        rect.min.x += start.size().x + gap;
        rect.max.x -= end.size().x + gap;
        ui.painter().galley(
            pos2(row.left(), rect.center().y - start.size().y / 2.0),
            start,
            MUTED,
        );
        ui.painter().galley(
            pos2(
                row.right() - end.size().x,
                rect.center().y - end.size().y / 2.0,
            ),
            end,
            MUTED,
        );
    }
    let x = |t: f64| {
        if first == last {
            rect.center().x
        } else {
            rect.left() + (((t - first) / (last - first)) as f32).clamp(0.0, 1.0) * rect.width()
        }
    };
    let mut slider_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("clock_track")
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    slider_ui.spacing_mut().slider_width = rect.width();
    // A zero-width native handle makes the full rail the input range. The
    // cursor is painted last so the tavern fill never paints over it.
    let slider = slider_ui
        .add_enabled(
            first < last,
            egui::Slider::new(&mut clock, first..=last)
                .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.0 })
                .smart_aim(false)
                .clamping(egui::SliderClamping::Edits)
                .step_by(1.0)
                .show_value(false)
                .trailing_fill(true),
        )
        .labelled_by(label);
    // On a long match a single screen pixel can span several snapshots.
    // The visible ends of the track must still select the first and last one.
    let thumb_width = 5.0;
    let edge = slider.interact_pointer_pos().and_then(|pos| {
        if pos.x <= rect.left() + thumb_width / 2.0 {
            Some(first)
        } else if pos.x >= rect.right() - thumb_width / 2.0 {
            Some(last)
        } else {
            None
        }
    });
    let mut seek = edge.or_else(|| slider.changed().then_some(clock));
    if items_h > 0.
        && let Some(analytics) = analytics.as_mut()
        && let Some(chosen) = timeline_analytics::items(
            ui,
            Rect::from_min_max(
                pos2(rect.left(), row.top()),
                pos2(rect.right(), row.top() + items_h),
            ),
            [first, last],
            &x,
            analytics,
        )
    {
        seek = Some(chosen);
    }
    let hover = slider.hover_pos();
    let mut dead_hint = None;
    let rail_h = ui.spacing().slider_rail_height;
    for interval in &history.tavern {
        if interval.end < first || interval.start > last {
            continue;
        }
        let width = 1.5_f32.min(rect.width());
        let left = x(interval.start).min(rect.right() - width);
        let right = x(interval.end).max(left + width);
        let band = Rect::from_min_max(
            pos2(left, rect.center().y - rail_h / 2.0),
            pos2(right, rect.center().y + rail_h / 2.0),
        );
        ui.painter().rect_filled(band, 2.0, TAVERN);
        if hover.is_some_and(|p| (left..=right).contains(&p.x)) {
            dead_hint = Some(interval);
        }
    }
    if let Some(interval) = dead_hint {
        slider.clone().on_hover_text(format!(
            "{}  {} – {}",
            tr(ui, "In the tavern"),
            clock_label(interval.start),
            clock_label(interval.end)
        ));
    }
    let mut index = 0;
    while index < events.len() {
        // Anchor to the first marker, not a time bucket boundary. Nearby
        // markers share a button but every individual time retains its tick.
        let half = (MARK_WIDTH / 2.0).min(rect.width() / 2.0);
        let center = |t| {
            if rect.width() > MARK_WIDTH {
                x(t).clamp(rect.left() + half, rect.right() - half)
            } else {
                rect.center().x
            }
        };
        let anchor_x = center(events[index].clock);
        let start = index;
        while index < events.len() && center(events[index].clock) - anchor_x < MARK_WIDTH {
            let tick_x = x(events[index].clock);
            let (_, color) = symbol(&events[index].kind);
            ui.painter().vline(
                tick_x,
                rect.top()..=rect.center().y - rail_h / 2.0,
                egui::Stroke::new(1.0_f32, color),
            );
            index += 1;
        }
        let area = Rect::from_center_size(
            pos2(anchor_x, row.top() + items_h + MARK_HEIGHT / 2.0),
            vec2(2.0 * half, MARK_HEIGHT),
        );
        if let Some(chosen) = marker(
            ui,
            area,
            &events[start..index],
            start + from,
            heroes,
            analytics.as_mut(),
        ) {
            seek = Some(chosen.clamp(first, last));
        }
    }
    for note in &history.notes {
        let Some(clock) = note.clock.filter(|t| *t >= first && *t <= last) else {
            continue;
        };
        let mark = Rect::from_center_size(pos2(x(clock), rect.center().y), vec2(12., height));
        let response = ui.interact(mark, ui.id().with(("dev_note", &note.id)), Sense::click());
        ui.painter().text(
            mark.center(),
            Align2::CENTER_CENTER,
            "β",
            FontId::proportional(12.),
            Color32::from_rgb(255, 195, 95),
        );
        let response = response.on_hover_text(format!(
            "{} · {}\n{}",
            tr(ui, "Developer note"),
            clock_label(clock),
            note.comment
        ));
        if response.clicked() {
            seek = Some(clock);
        }
    }
    let thumb = Rect::from_center_size(
        pos2(x(seek.unwrap_or(clock)), rect.center().y),
        vec2(thumb_width, height.min(16.0)),
    );
    ui.painter().rect(
        thumb,
        2,
        Color32::from_rgb(205, 223, 229),
        egui::Stroke::new(
            1.0_f32,
            if slider.has_focus() {
                GREEN
            } else {
                Color32::from_gray(60)
            },
        ),
        egui::StrokeKind::Inside,
    );
    (seek, slider.dragged())
}

fn symbol(kind: &LocalCombatKind) -> (&'static str, Color32) {
    match kind {
        LocalCombatKind::Kill => (glyph("sword"), GREEN),
        LocalCombatKind::Death => (glyph("skull"), DEATH),
    }
}

fn description(
    event: &LocalCombatEvent,
    language: Language,
    heroes: &[Option<String>; 10],
) -> String {
    if let Some(hero) = event
        .other_slot
        .and_then(|slot| heroes.get(usize::try_from(slot).ok()?)?.as_deref())
    {
        let key = match event.kind {
            LocalCombatKind::Kill => "Killed {0}",
            LocalCombatKind::Death => "Killed by {0}",
        };
        return format!(
            "{}  {}",
            clock_label(event.clock),
            language.format(key, &[crate::entities::hero_title(hero)])
        );
    }
    let text = match (&event.kind, event.other_slot) {
        (LocalCombatKind::Kill, Some(slot)) => {
            format!("{} {slot}", language.text("Killed player in slot"))
        }
        (LocalCombatKind::Death, Some(slot)) => {
            format!("{} {slot}", language.text("Killed by player in slot"))
        }
        (LocalCombatKind::Kill, None) => language.text("Kill").into(),
        (LocalCombatKind::Death, None) => language.text("Death").into(),
    };
    format!("{}  {text}", clock_label(event.clock))
}

fn combat_pair<'a>(
    event: &LocalCombatEvent,
    local: Option<&'a str>,
    heroes: &'a [Option<String>; 10],
) -> [Option<&'a str>; 2] {
    let trim = |h: &'a str| h.trim_start_matches("npc_dota_hero_");
    let local = local.filter(|h| !h.is_empty()).map(trim);
    let other = event
        .other_slot
        .and_then(|slot| heroes.get(usize::try_from(slot).ok()?)?.as_deref())
        .map(trim);
    match event.kind {
        LocalCombatKind::Kill => [local, other],
        LocalCombatKind::Death => [other, local],
    }
}

/// Compact local combat row: time, killer portrait, directional arrow, victim.
/// Missing hero identities remain visibly unknown rather than invented.
fn combat_row(
    ui: &mut Ui,
    event: &LocalCombatEvent,
    heroes: &[Option<String>; 10],
    mut analytics: Option<&mut Analytics<'_>>,
    clickable: bool,
) -> egui::Response {
    let local = analytics.as_ref().and_then(|a| a.local_hero);
    let pair = combat_pair(event, local, heroes);
    let (r, response) = ui.allocate_exact_size(
        vec2(143., 25.),
        if clickable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter_at(r);
    let (_, color) = symbol(&event.kind);
    if response.hovered() {
        p.rect_filled(r, 3., ui.visuals().widgets.hovered.bg_fill);
    }
    p.text(
        r.left_center() + vec2(3., 0.),
        Align2::LEFT_CENTER,
        clock_label(event.clock),
        FontId::monospace(11.),
        color,
    );
    let local_index = if matches!(event.kind, LocalCombatKind::Kill) {
        0
    } else {
        1
    };
    for (i, key) in pair.into_iter().enumerate() {
        let art = Rect::from_center_size(
            pos2(r.left() + 63. + 52. * i as f32, r.center().y),
            vec2(34., 21.),
        );
        let texture =
            key.and_then(|key| analytics.as_deref_mut()?.icons.get(ui.ctx(), "heroes", key));
        if let Some(texture) = texture.as_ref() {
            crate::icons::paint_fitted(&p, art, texture, Color32::WHITE);
        } else {
            p.rect_filled(art, 3., ui.visuals().faint_bg_color);
            let fallback = key
                .map(|name| {
                    name.split('_')
                        .filter_map(|w| w.chars().next())
                        .take(3)
                        .collect::<String>()
                        .to_uppercase()
                })
                .unwrap_or_else(|| {
                    if i == local_index {
                        crate::phosphor::glyph("users").into()
                    } else {
                        event
                            .other_slot
                            .map(|slot| {
                                format!("{}{}", if slot < 5 { "R" } else { "D" }, slot % 5 + 1)
                            })
                            .unwrap_or_else(|| "?".into())
                    }
                });
            p.text(
                art.center(),
                Align2::CENTER_CENTER,
                fallback,
                FontId::proportional(11.),
                ui.visuals().weak_text_color(),
            );
        }
        if i == local_index {
            p.rect_stroke(
                art,
                2.,
                Stroke::new(1.0_f32, color),
                egui::StrokeKind::Inside,
            );
        }
    }
    p.text(
        pos2(r.left() + 89., r.center().y),
        Align2::CENTER_CENTER,
        "→",
        FontId::proportional(14.),
        color,
    );
    let title = description(event, lang(ui), heroes);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &title)
    });
    response
}

fn marker(
    ui: &mut Ui,
    rect: Rect,
    events: &[LocalCombatEvent],
    index: usize,
    heroes: &[Option<String>; 10],
    mut analytics: Option<&mut Analytics<'_>>,
) -> Option<f64> {
    let response = ui.interact(rect, ui.id().with(("combat_events", index)), Sense::click());
    let language = lang(ui);
    let title = if events.len() == 1 {
        description(&events[0], language, heroes)
    } else {
        format!("{} ({})", language.text("Combat events"), events.len())
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &title)
    });
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 3, ui.visuals().widgets.hovered.bg_fill);
    }
    let center = rect.center();
    let kills = events
        .iter()
        .filter(|e| matches!(e.kind, LocalCombatKind::Kill))
        .count();
    let icon = |offset, kind: &LocalCombatKind| {
        let (glyph, color) = symbol(kind);
        ui.painter().text(
            center + vec2(offset, 0.0),
            Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(14.0),
            color,
        );
    };
    if kills > 0 && kills < events.len() {
        icon(-6.0, &LocalCombatKind::Kill);
        icon(6.0, &LocalCombatKind::Death);
    } else if events.len() > 1 {
        icon(-6.0, &events[0].kind);
        ui.painter().text(
            center + vec2(6.0, 0.0),
            Align2::CENTER_CENTER,
            events.len().to_string(),
            FontId::proportional(10.0),
            MUTED,
        );
    } else {
        icon(0.0, &events[0].kind);
    }
    let has_death = events
        .iter()
        .any(|e| matches!(e.kind, LocalCombatKind::Death));
    // Keep single kills as instant seeks. Death markers open the same visual
    // card shown on hover, with real input and a scrollable body when grouped.
    if events.len() == 1 && (!has_death || analytics.is_none()) {
        let response = response.on_hover_text(title);
        return response.clicked().then_some(events[0].clock);
    }
    let mut seek = (events.len() == 1 && response.clicked()).then_some(events[0].clock);
    let shown = egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(265.)
        .gap(3.)
        .show(|ui| {
            ui.horizontal(|ui| {
                ui.strong(if events.len() == 1 {
                    language.text("Death")
                } else {
                    &title
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(glyph("x"))
                        .on_hover_text(language.text("Close"))
                        .clicked()
                    {
                        ui.close();
                    }
                });
            });
            let max_h = (ui.ctx().content_rect().height() - 90.).clamp(120., 360.);
            egui::ScrollArea::vertical()
                .id_salt(("combat_details", index))
                .max_height(max_h)
                .show(ui, |ui| {
                    for (i, event) in events.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        let row = combat_row(ui, event, heroes, analytics.as_deref_mut(), true)
                            .on_hover_text(description(event, language, heroes));
                        if row.clicked() {
                            seek = Some(event.clock);
                        }
                        if let Some(analytics) = analytics.as_deref_mut() {
                            timeline_analytics::death_details(ui, event, analytics, true);
                        }
                    }
                });
        })
        .is_some();
    if !shown {
        if let Some(analytics) = analytics {
            response.on_hover_ui(|ui| {
                ui.set_max_width(265.);
                if events.len() > 1 {
                    ui.strong(&title);
                }
                for (i, event) in events.iter().take(3).enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    combat_row(ui, event, heroes, Some(analytics), false);
                    timeline_analytics::death_details(ui, event, analytics, false);
                }
            });
        } else {
            response.on_hover_text(title);
        }
    }
    seek
}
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
