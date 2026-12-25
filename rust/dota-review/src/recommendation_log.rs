//! Time-stamped actual item recommendations. Never synthesizes missing history.
use super::{GREEN, MUTED, clock_label, desktop, lang, tr};
use crate::{
    icons::Catalog, icons::Icons, phosphor::glyph, recommendations::BuildPurpose,
    recommendations::RecommendationHistory,
};
use egui::{self, Color32, RichText, Ui};

pub fn show(
    ui: &mut Ui,
    history: &RecommendationHistory,
    cursor: Option<f64>,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) -> Option<f64> {
    let width = ui.available_width();
    let height = ui.available_height().max(85.);
    desktop::surface()
        .show(ui, |ui| {
            ui.set_width((width - 14.).max(40.));
            ui.horizontal(|ui| {
                ui.colored_label(GREEN, glyph("clock-counter-clockwise"));
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(ui, "AI recommendation history"))
                            .size(12.)
                            .strong(),
                    )
                    .truncate(),
                )
                .on_hover_text(tr(ui, "AI recommendation history"));
            });
            ui.separator();
            list(ui, history, cursor, (height - 44.).max(36.), icons, catalog)
        })
        .inner
}

pub fn compact(
    ui: &mut Ui,
    history: &RecommendationHistory,
    cursor: Option<f64>,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) -> Option<f64> {
    let button = ui.add_sized(
        [ui.available_width(), 22.],
        egui::Button::new(format!(
            "{}  {}  ({})",
            glyph("clock-counter-clockwise"),
            tr(ui, "AI recommendation history"),
            history.entries.len()
        ))
        .frame(false),
    );
    egui::Popup::from_toggle_button_response(&button)
        .width(260.)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(260.);
            ui.strong(tr(ui, "AI recommendation history"));
            ui.separator();
            let height = (ui.ctx().content_rect().height() * 0.65).clamp(100., 410.);
            let clock = list(ui, history, cursor, height, icons, catalog);
            if clock.is_some() {
                ui.close();
            }
            clock
        })
        .and_then(|result| result.inner)
}

fn list(
    ui: &mut Ui,
    history: &RecommendationHistory,
    cursor: Option<f64>,
    max_height: f32,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) -> Option<f64> {
    if history.entries.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(tr(ui, "No recorded recommendations yet."))
                    .small()
                    .color(MUTED),
            )
            .wrap(),
        );
        return None;
    }
    let active = history
        .entries
        .iter()
        .rev()
        .find(|r| r.clock.is_some_and(|t| cursor.is_none_or(|now| t <= now)))
        .map(|r| r.id);
    let l = lang(ui);
    let mut selected = None;
    // The overview is painted in a scaled child layer. egui's built-in wheel
    // hit test can miss that layer, even though its buttons respond. Route the
    // wheel using the actual transformed viewport and consume it only here.
    let max_height =
        max_height.min((ui.clip_rect().bottom() - ui.next_widget_position().y).max(20.));
    let local = egui::Rect::from_min_size(
        ui.next_widget_position(),
        egui::vec2(ui.available_width(), max_height),
    )
    .intersect(ui.clip_rect());
    let transform = ui
        .ctx()
        .layer_transform_to_global(ui.layer_id())
        .unwrap_or_default();
    let screen = transform * local;
    let scroll_key = ui.id().with("recommendation-wheel-state");
    let (offset, max_offset) = ui
        .data(|d| d.get_temp::<(f32, f32)>(scroll_key))
        .unwrap_or_default();
    let can_wheel = ui.is_enabled()
        && (ui.layer_id().order == egui::Order::Foreground || !egui::Popup::is_any_open(ui.ctx()))
        && ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| screen.contains(p));
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("recommendation-log-scroll")
        .max_height(max_height)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .scroll_source(egui::scroll_area::ScrollSource {
            mouse_wheel: false,
            drag: false,
            ..Default::default()
        });
    if can_wheel && max_offset > 0. {
        let delta = ui.ctx().input_mut(|i| {
            let delta = i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.;
            delta
        });
        if delta != 0. {
            scroll = scroll.vertical_scroll_offset(
                (offset - delta / transform.scaling.max(0.01)).clamp(0., max_offset),
            );
            ui.ctx().request_repaint();
        }
    }
    let output = scroll.show(ui, |ui| {
        for entry in history.entries.iter().rev() {
            ui.push_id(entry.id, |ui| {
                let current = Some(entry.id) == active;
                let future = entry.clock.zip(cursor).is_some_and(|(t, now)| t > now);
                let tint = if current {
                    GREEN
                } else if future {
                    MUTED
                } else {
                    Color32::from_rgb(235, 193, 118)
                };
                egui::Frame::new()
                    .fill(if current {
                        Color32::from_rgb(42, 58, 50)
                    } else {
                        Color32::from_black_alpha(20)
                    })
                    .corner_radius(3.)
                    .inner_margin(4)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let stamp = entry.clock.map(clock_label).unwrap_or_else(|| "—".into());
                            if ui
                                .add_enabled(
                                    entry.clock.is_some(),
                                    egui::Button::new(RichText::new(stamp).monospace().color(tint))
                                        .frame(false),
                                )
                                .on_hover_text(tr(ui, "Jump to recommendation"))
                                .clicked()
                            {
                                selected = entry.clock;
                            }
                            if let Some(purpose) =
                                BuildPurpose::ALL.iter().find(|p| p.key() == entry.intent)
                            {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(purpose.label(l)).small().color(tint),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                        if entry.purchases.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr(ui, "No current item suggestions."))
                                        .small()
                                        .color(MUTED),
                                )
                                .wrap(),
                            );
                        }
                        for (i, pick) in entry.purchases.iter().enumerate() {
                            ui.push_id(i, |ui| {
                                let name = catalog
                                    .definition("items", &pick.item)
                                    .and_then(|v| v["dname"].as_str().map(str::to_owned))
                                    .unwrap_or_else(|| {
                                        pick.item.trim_start_matches("item_").replace('_', " ")
                                    });
                                ui.horizontal(|ui| {
                                    let (art, _) = ui.allocate_exact_size(
                                        egui::vec2(27., 20.),
                                        egui::Sense::hover(),
                                    );
                                    if let Some(texture) = icons.get(ui.ctx(), "items", &pick.item)
                                    {
                                        crate::icons::paint_fitted(
                                            ui.painter(),
                                            art,
                                            &texture,
                                            Color32::WHITE,
                                        );
                                    } else {
                                        ui.painter().text(
                                            art.center(),
                                            egui::Align2::CENTER_CENTER,
                                            glyph("coins"),
                                            egui::FontId::proportional(14.),
                                            MUTED,
                                        );
                                    }
                                    let response = ui.add(
                                        egui::Label::new(
                                            RichText::new(name.clone())
                                                .size(12.)
                                                .color(if future { MUTED } else { Color32::WHITE }),
                                        )
                                        .truncate(),
                                    );
                                    let reason = pick.reason_for(l);
                                    response.on_hover_ui(|ui| {
                                        ui.strong(&name);
                                        ui.label(format!("{} {}", glyph("coins"), pick.cost));
                                        ui.label(reason);
                                    });
                                })
                                .response
                                .on_hover_ui(|ui| {
                                    ui.strong(&name);
                                    ui.label(format!("{} {}", glyph("coins"), pick.cost));
                                    ui.label(pick.reason_for(l));
                                });
                            });
                        }
                    });
            });
        }
        if history.omitted > 0 {
            ui.small(tr(ui, "Earlier recommendations omitted (display limit)"));
        }
    });
    let max_offset = (output.content_size.y - output.inner_rect.height()).max(0.);
    ui.data_mut(|d| d.insert_temp(scroll_key, (output.state.offset.y, max_offset)));
    #[cfg(any(test, debug_assertions, feature = "test-probes"))]
    ui.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("recommendation-log-scroll-test"),
            (
                transform * output.inner_rect,
                output.state.offset.y,
                max_offset,
            ),
        )
    });
    selected
}
