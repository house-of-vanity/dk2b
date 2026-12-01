use super::clock_label;
use crate::chat_text::ChatText;
use crate::i18n::{lang, tr};
use crate::icons::Icons;
use crate::model::{HeroKill, MatchDetail};
use eframe::egui::{self, Ui, vec2};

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
    let mut seek = None;
    ui.push_id(("kill_feed", detail.summary.id), |ui| {
        ui.horizontal(|ui| {
            let button = ui.button(format!(
                "{}  {}  {}",
                crate::phosphor::glyph("sword"),
                tr(ui, "Kill feed"),
                feed.kills.len()
            ));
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
            let selected = chosen
                .and_then(|choice| {
                    feed.kills.iter().position(|e| {
                        e.clock == choice.clock
                            && e.killer == choice.killer
                            && e.victim == choice.victim
                    })
                })
                .or_else(|| {
                    feed.kills.iter().position(|e| {
                        clock.is_none_or(|t| {
                            e.clock <= t || (t.fract() == 0. && e.clock.floor() == t)
                        })
                    })
                });
            if let Some(index) = selected {
                let event = &feed.kills[index];
                ui.weak(clock_label(event.clock));
                participants(ui, event, &feed.heroes, icons, catalog);
            }
            egui::Popup::from_toggle_button_response(&button)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .width(365.)
                .show(|ui| {
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for (index, event) in feed.kills.iter().enumerate() {
                                let active = Some(index) == selected;
                                let time = clock_label(event.clock);
                                let width = ui.available_width();
                                let (_, rect) = ui.allocate_space(vec2(width, 22.));
                                let background = ui.painter().add(egui::Shape::Noop);
                                let mut content = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(rect.shrink2(vec2(5., 0.)))
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                content.style_mut().interaction.selectable_labels = false;
                                let color = if active {
                                    ui.visuals().selection.stroke.color
                                } else {
                                    ui.visuals().text_color()
                                };
                                content.add_sized(
                                    vec2(45., 20.),
                                    egui::Label::new(
                                        egui::RichText::new(&time).monospace().color(color),
                                    ),
                                );
                                participants(&mut content, event, &feed.heroes, icons, catalog);
                                let row =
                                    ui.interact(rect, choice_id.with(index), egui::Sense::click());
                                row.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::SelectableLabel,
                                        true,
                                        active,
                                        &time,
                                    )
                                });
                                if active || row.hovered() || row.has_focus() {
                                    let fill =
                                        ui.style().interact_selectable(&row, active).weak_bg_fill;
                                    ui.painter()
                                        .set(background, egui::Shape::rect_filled(rect, 3., fill));
                                }
                                if row.clicked() {
                                    ui.data_mut(|d| d.insert_temp(choice_id, event.clone()));
                                    seek = Some(event.clock);
                                }
                            }
                        });
                });
        });
    });
    seek
}
