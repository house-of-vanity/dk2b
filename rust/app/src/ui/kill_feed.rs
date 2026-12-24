use super::clock_label;
use crate::chat_text::ChatText;
use crate::i18n::{lang, tr};
use crate::icons::Icons;
use crate::model::{HeroKill, MatchDetail};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};

const HEIGHT: f32 = 22.;
const ROW_HEIGHT: f32 = 25.;
const PORTRAIT: egui::Vec2 = vec2(27., 17.);
const GAP: f32 = 4.;
const ARROW: f32 = 13.;

struct Participant<'a> {
    hero: Option<&'a str>,
    name: String,
    fallback: String,
}

fn participant<'a>(
    ui: &Ui,
    slot: Option<u8>,
    heroes: &'a [Option<String>; 10],
    catalog: &ChatText,
) -> Participant<'a> {
    let slot = slot.filter(|s| usize::from(*s) < heroes.len());
    let hero = slot
        .and_then(|s| heroes.get(usize::from(s))?.as_deref())
        .map(|key| key.trim_start_matches("npc_dota_hero_"));
    let name = match (hero, slot) {
        (Some(hero), _) => crate::history_row::hero_name(hero, catalog, lang(ui)),
        (_, Some(slot)) => format!(
            "{} {}",
            if slot < 5 { "Radiant" } else { "Dire" },
            slot % 5 + 1
        ),
        _ => tr(ui, "Unknown player").to_owned(),
    };
    let fallback = if hero.is_some() {
        let words: Vec<_> = name.split_whitespace().collect();
        if words.len() > 1 {
            words
                .into_iter()
                .filter_map(|s| s.chars().next())
                .take(3)
                .collect::<String>()
                .to_uppercase()
        } else {
            name.chars().take(3).collect::<String>().to_uppercase()
        }
    } else if let Some(slot) = slot {
        format!("{}{}", if slot < 5 { "R" } else { "D" }, slot % 5 + 1)
    } else {
        "?".into()
    };
    Participant {
        hero,
        name,
        fallback,
    }
}

/// A single-line, clipped label with an ellipsis rather than a wrapping
/// widget that can grow an inline replay strip or push a second player out.
fn label(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32, center: bool) {
    if rect.width() <= 0. || rect.height() <= 0. {
        return;
    }
    let painter = ui.painter_at(rect);
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, rect.width());
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = painter.layout_job(job);
    let x = if center {
        rect.center().x - galley.size().x / 2.
    } else {
        rect.left()
    };
    painter.galley(
        pos2(x, rect.center().y - galley.size().y / 2.),
        galley,
        color,
    );
}

fn portrait(
    ui: &Ui,
    rect: Rect,
    participant: &Participant<'_>,
    texture: Option<&egui::TextureHandle>,
) {
    ui.painter()
        .rect_filled(rect, 2., ui.visuals().faint_bg_color);
    if let Some(texture) = texture {
        ui.painter_at(rect).image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        label(
            ui,
            rect,
            &participant.fallback,
            FontId::proportional(10.),
            ui.visuals().weak_text_color(),
            true,
        );
    }
}

fn player(ui: &Ui, rect: Rect, participant: &Participant<'_>, names: bool, icons: &mut Icons) {
    let texture = participant
        .hero
        .and_then(|hero| icons.get(ui.ctx(), "heroes", hero));
    let color = ui.visuals().text_color();
    // Fit equal-width player cells. Never sacrifice the victim to a long
    // killer name. Without art, the journal uses the entire cell for text.
    if names {
        let mut name_rect = rect;
        if let Some(texture) = &texture
            && rect.width() >= PORTRAIT.x + GAP + 36.
        {
            let art = Rect::from_center_size(
                pos2(rect.left() + PORTRAIT.x / 2., rect.center().y),
                PORTRAIT,
            );
            portrait(ui, art, participant, Some(texture));
            name_rect.min.x = art.right() + GAP;
        }
        label(
            ui,
            name_rect,
            &participant.name,
            FontId::proportional(12.),
            color,
            false,
        );
    } else {
        let art = Rect::from_center_size(
            rect.center(),
            vec2(PORTRAIT.x.min(rect.width()), PORTRAIT.y),
        );
        portrait(ui, art, participant, texture.as_ref());
    }
}

fn players(
    ui: &Ui,
    rect: Rect,
    killer: &Participant<'_>,
    victim: &Participant<'_>,
    names: bool,
    icons: &mut Icons,
) {
    let cell = ((rect.width() - ARROW - GAP * 2.) * 0.5).max(0.);
    if cell < 10. {
        return;
    }
    let left = Rect::from_min_size(rect.min, vec2(cell, rect.height()));
    let right = Rect::from_min_size(
        pos2(rect.right() - cell, rect.top()),
        vec2(cell, rect.height()),
    );
    player(ui, left, killer, names, icons);
    ui.painter_at(rect).text(
        rect.center(),
        Align2::CENTER_CENTER,
        "\u{2192}",
        FontId::proportional(12.),
        ui.visuals().weak_text_color(),
    );
    player(ui, right, victim, names, icons);
}

fn selected_event(
    kills: &[HeroKill],
    clock: Option<f64>,
    chosen: Option<&HeroKill>,
) -> Option<usize> {
    chosen
        .filter(|choice| Some(choice.clock) == clock)
        .and_then(|choice| {
            kills.iter().position(|e| {
                e.clock == choice.clock && e.killer == choice.killer && e.victim == choice.victim
            })
        })
        .or_else(|| {
            kills.iter().position(|e| {
                clock.is_none_or(|t| e.clock <= t || (t.fract() == 0. && e.clock.floor() == t))
            })
        })
}

pub(super) fn show(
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
    ui.push_id(("kill_feed", detail.summary.id), |ui| {
        let clock = cursor.or(detail.clock);
        let choice_id = ui.id().with("chosen_kill");
        let chosen = ui.data_mut(|d| {
            let chosen = d.get_temp::<HeroKill>(choice_id);
            if chosen.as_ref().is_some_and(|e| Some(e.clock) != clock) {
                d.remove::<HeroKill>(choice_id);
                return None;
            }
            chosen
        });
        let selected = selected_event(&feed.kills, clock, chosen.as_ref());
        let event = selected.map(|index| &feed.kills[index]);
        let current = event.map(|event| {
            (
                participant(ui, event.killer, &feed.heroes, catalog),
                participant(ui, event.victim, &feed.heroes, catalog),
                clock_label(event.clock),
            )
        });

        // The whole strip opens the journal, but only a small badge, a clock,
        // and one event are painted. The full kill-feed title and labels live
        // inside the popup, keeping the top of the review quiet.
        let badge = format!("{}  {}", crate::phosphor::glyph("sword"), feed.kills.len());
        let badge_font = FontId::proportional(12.);
        let badge_w = ui
            .painter()
            .layout_no_wrap(badge.clone(), badge_font.clone(), ui.visuals().text_color())
            .size()
            .x
            + 12.;
        let time_w = current.as_ref().map_or(0., |(_, _, time)| {
            ui.painter()
                .layout_no_wrap(time.clone(), FontId::monospace(11.), Color32::WHITE)
                .size()
                .x
                + GAP
        });
        let width = ui.available_width().min(
            badge_w
                + if current.is_some() {
                    GAP * 2. + time_w + 230.
                } else {
                    0.
                },
        );
        let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
        let mut description = format!("{} ({})", tr(ui, "Kill feed"), feed.kills.len());
        if let Some((killer, victim, time)) = &current {
            description.push_str(&format!(
                "\n{time}  {} \u{2192} {}",
                killer.name, victim.name
            ));
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &description)
        });
        let state = ui.style().interact(&response);
        let badge_rect = Rect::from_min_size(
            pos2(rect.left(), rect.top() + 2.),
            vec2(badge_w.min(width), HEIGHT - 4.),
        );
        ui.painter().rect_filled(badge_rect, 4., state.weak_bg_fill);
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 4., state.bg_stroke, egui::StrokeKind::Inside);
        }
        label(
            ui,
            badge_rect.shrink2(vec2(4., 0.)),
            &badge,
            badge_font,
            state.fg_stroke.color,
            true,
        );
        if let Some((killer, victim, time)) = &current {
            let time_left = badge_rect.right() + GAP;
            if rect.right() - time_left >= time_w {
                let time_rect =
                    Rect::from_min_size(pos2(time_left, rect.top()), vec2(time_w, HEIGHT));
                label(
                    ui,
                    time_rect,
                    time,
                    FontId::monospace(11.),
                    ui.visuals().weak_text_color(),
                    false,
                );
                let player_left = time_rect.right() + GAP;
                let remaining = rect.right() - player_left;
                if remaining >= 2. * PORTRAIT.x + ARROW + 2. * GAP {
                    let names = remaining >= 178.;
                    // Two tiny portraits when short of space. Avoid expanding
                    // them to fill an otherwise empty horizontal strip.
                    let player_w = if names {
                        remaining
                    } else {
                        2. * PORTRAIT.x + ARROW + 2. * GAP
                    };
                    players(
                        ui,
                        Rect::from_min_size(pos2(player_left, rect.top()), vec2(player_w, HEIGHT)),
                        killer,
                        victim,
                        names,
                        icons,
                    );
                }
            }
        }

        let mut seek = None;
        egui::Popup::from_toggle_button_response(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .width(365_f32.min((ui.ctx().content_rect().width() - 16.).max(90.)))
            .show(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(tr(ui, "Kill feed"));
                    ui.weak(feed.kills.len().to_string());
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(240.).show_rows(
                    ui,
                    ROW_HEIGHT,
                    feed.kills.len(),
                    |ui, indices| {
                        for index in indices {
                            let event = &feed.kills[index];
                            let killer = participant(ui, event.killer, &feed.heroes, catalog);
                            let victim = participant(ui, event.victim, &feed.heroes, catalog);
                            let time = clock_label(event.clock);
                            let text = format!("{time}  {} \u{2192} {}", killer.name, victim.name);
                            let active = Some(index) == selected;
                            let (row, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), ROW_HEIGHT),
                                Sense::click(),
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    active,
                                    &text,
                                )
                            });
                            if active || response.hovered() || response.has_focus() {
                                let fill = ui
                                    .style()
                                    .interact_selectable(&response, active)
                                    .weak_bg_fill;
                                ui.painter().rect_filled(row, 3., fill);
                            }
                            let color = if active {
                                ui.visuals().selection.stroke.color
                            } else {
                                ui.visuals().weak_text_color()
                            };
                            let inside = row.shrink2(vec2(5., 0.));
                            let time_rect = Rect::from_min_size(
                                inside.min,
                                vec2(47_f32.min(inside.width() * 0.25), ROW_HEIGHT),
                            );
                            label(ui, time_rect, &time, FontId::monospace(12.), color, false);
                            let names = Rect::from_min_max(
                                pos2(time_rect.right() + GAP, inside.top()),
                                inside.max,
                            );
                            players(ui, names, &killer, &victim, true, icons);
                            if response.on_hover_text(&text).clicked() {
                                ui.data_mut(|d| d.insert_temp(choice_id, event.clone()));
                                seek = Some(event.clock);
                            }
                        }
                    },
                );
            });
        response.on_hover_text(description);
        seek
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_clock_choice_overrides_default_until_cursor_moves() {
        let kills = [
            HeroKill {
                clock: 50.,
                killer: Some(1),
                victim: Some(7),
            },
            HeroKill {
                clock: 20.,
                killer: Some(2),
                victim: Some(5),
            },
            HeroKill {
                clock: 20.,
                killer: Some(3),
                victim: Some(6),
            },
        ];
        assert_eq!(selected_event(&kills, Some(20.), None), Some(1));
        assert_eq!(selected_event(&kills, Some(20.), Some(&kills[2])), Some(2));
        assert_eq!(selected_event(&kills, Some(50.), Some(&kills[2])), Some(0));
        assert_eq!(selected_event(&kills, Some(19.5), None), None);
    }
}
