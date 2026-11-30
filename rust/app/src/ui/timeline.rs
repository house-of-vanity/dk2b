use super::{GREEN, MUTED, clock_label};
use crate::i18n::{Language, lang, tr};
use crate::model::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind};
use crate::phosphor::glyph;
use crate::{
    chat_text::ChatText,
    icons::Icons,
    model::{HeroKill, MatchDetail},
};
use eframe::egui::{self, Align2, Color32, FontId, Id, Rect, Sense, Ui, pos2, vec2};

const DEATH: Color32 = Color32::from_rgb(255, 139, 143);
const TAVERN: Color32 = Color32::from_rgb(193, 65, 77);
const MARK_HEIGHT: f32 = 17.0;
const MARK_WIDTH: f32 = 30.0;

fn participants(
    ui: &mut Ui,
    event: &HeroKill,
    heroes: &[Option<String>; 10],
    icons: &mut Icons,
    catalog: &ChatText,
) {
    let names = ui.available_width() >= 230.;
    for (index, slot) in [event.killer, event.victim].into_iter().enumerate() {
        if index == 1 {
            ui.weak("→");
        }
        let hero = slot.and_then(|s| heroes.get(usize::from(s))?.as_deref());
        let name = match (hero, slot) {
            (Some(hero), _) => crate::history_row::hero_name(hero, catalog, lang(ui)),
            (_, Some(slot)) => format!(
                "{} {}",
                if slot < 5 { "Radiant" } else { "Dire" },
                slot % 5 + 1
            ),
            _ => tr(ui, "Unknown player").to_owned(),
        };
        let texture = hero.and_then(|key| icons.get(ui.ctx(), "heroes", key));
        if let Some(texture) = &texture {
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(vec2(29., 17.))
                    .corner_radius(2),
            )
            .on_hover_text(&name);
        }
        if names || texture.is_none() {
            ui.add(egui::Label::new(egui::RichText::new(&name).small()).truncate());
        }
    }
}

pub(super) fn kill_feed(
    ui: &mut Ui,
    detail: &MatchDetail,
    cursor: Option<f64>,
    icons: &mut Icons,
    catalog: &ChatText,
) -> Option<f64> {
    let feed = &detail.combat;
    if feed.kills.is_empty() {
        return None;
    }
    let mut seek = None;
    ui.push_id(("kill_feed", detail.summary.id), |ui| {
        ui.horizontal(|ui| {
            let button = ui.button(format!("{}  {} ▾", tr(ui, "Kill feed"), feed.kills.len()));
            let clock = cursor.or(detail.clock);
            if let Some(event) = feed.kills.iter().find(|e| {
                clock.is_none_or(|t| e.clock <= t || (t.fract() == 0. && e.clock.floor() == t))
            }) {
                ui.weak(clock_label(event.clock));
                participants(ui, event, &feed.heroes, icons, catalog);
            }
            egui::Popup::from_toggle_button_response(&button)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .width(365.)
                .show(|ui| {
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for event in &feed.kills {
                                ui.horizontal(|ui| {
                                    if ui
                                        .small_button(clock_label(event.clock))
                                        .on_hover_text(tr(ui, "Choose a moment"))
                                        .clicked()
                                    {
                                        seek = Some(event.clock);
                                        ui.close();
                                    }
                                    participants(ui, event, &feed.heroes, icons, catalog);
                                });
                            }
                        });
                });
        });
    });
    seek
}

pub(super) fn rail(
    ui: &mut Ui,
    [first, last]: [f64; 2],
    mut clock: f64,
    history: &ArchiveTimeline,
    heroes: &[Option<String>; 10],
    label: Id,
) -> (Option<f64>, bool) {
    let from = history.events.partition_point(|e| e.clock < first);
    // A snapshot stamped 273 can already contain a kill timed 273.266.
    // The final integer game-clock tick includes that fraction of a second.
    let to = history
        .events
        .partition_point(|e| e.clock <= last || (last.fract() == 0.0 && e.clock.floor() == last));
    let events = &history.events[from..to];
    let markers_h = if events.is_empty() { 0.0 } else { MARK_HEIGHT };
    let height = ui
        .text_style_height(&egui::TextStyle::Body)
        .max(ui.spacing().interact_size.y);
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height + markers_h),
        Sense::hover(),
    );
    let body = egui::TextStyle::Body.resolve(ui.style());
    let start = ui
        .painter()
        .layout_no_wrap(clock_label(first), body.clone(), MUTED);
    let end = ui.painter().layout_no_wrap(clock_label(last), body, MUTED);
    let gap = ui.spacing().item_spacing.x;
    let mut rect = Rect::from_min_max(pos2(row.left(), row.top() + markers_h), row.max);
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
                .step_by(1.0)
                .show_value(false)
                .trailing_fill(true),
        )
        .labelled_by(label);
    let mut seek = slider.changed().then_some(clock);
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
            pos2(anchor_x, row.top() + MARK_HEIGHT / 2.0),
            vec2(2.0 * half, MARK_HEIGHT),
        );
        if let Some(chosen) = marker(ui, area, &events[start..index], start + from, heroes) {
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
        vec2(5.0, height.min(16.0)),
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

fn marker(
    ui: &mut Ui,
    rect: Rect,
    events: &[LocalCombatEvent],
    index: usize,
    heroes: &[Option<String>; 10],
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
    if events.len() == 1 {
        return response
            .on_hover_text(title)
            .clicked()
            .then_some(events[0].clock);
    }
    let mut seek = None;
    egui::Popup::menu(&response).show(|ui| {
        egui::ScrollArea::vertical()
            .max_height(190.0)
            .show(ui, |ui| {
                for event in events {
                    let (icon, color) = symbol(&event.kind);
                    if ui
                        .button(
                            egui::RichText::new(format!(
                                "{icon}  {}",
                                description(event, language, heroes)
                            ))
                            .color(color),
                        )
                        .clicked()
                    {
                        seek = Some(event.clock);
                        ui.close();
                    }
                }
            });
    });
    response.on_hover_text(format!("{title} · {}", language.text("Choose a moment")));
    seek
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TavernInterval;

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
                rail(ui, [0., 100.], 0., &history, &Default::default(), ui.id());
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
