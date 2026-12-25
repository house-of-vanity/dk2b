use crate::icons::Icons;
use egui::{Color32, Sense, Ui};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisionActions {
    pub players: BTreeMap<u8, ActionPlayer>,
    pub wards: Vec<Ward>,
    pub duration: f64,
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionPlayer {
    pub hero: Option<String>,
    pub team: Option<u8>,
    pub orders: BTreeMap<i32, u64>,
    pub bins: BTreeMap<i32, u64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ward {
    pub sentry: bool,
    pub team: u8,
    pub owner: Option<u8>,
    pub x: f64,
    pub y: f64,
    pub placed: f64,
    pub removed: Option<f64>,
    #[serde(default)]
    pub killer: Option<String>,
}
impl Ward {
    pub fn active_at(&self, clock: f64) -> bool {
        clock.is_finite()
            && clock >= self.placed
            && self.removed.is_none_or(|removed| clock < removed)
    }
}
fn color(team: u8) -> Color32 {
    if team == 2 {
        Color32::from_rgb(104, 214, 157)
    } else {
        Color32::from_rgb(228, 121, 118)
    }
}
fn player_name(v: &VisionActions, id: Option<u8>) -> String {
    id.and_then(|id| v.players.get(&id))
        .and_then(|p| p.hero.as_ref())
        .map(|s| s.replace('_', " "))
        .unwrap_or_else(|| "Unknown".into())
}
pub fn show(ui: &mut Ui, data: &VisionActions, icons: &mut dyn Icons) -> Option<f64> {
    show_with_map(ui, data, icons, None)
}
pub fn show_with_map(
    ui: &mut Ui,
    data: &VisionActions,
    icons: &mut dyn Icons,
    background: Option<&crate::review_map::MapBackground>,
) -> Option<f64> {
    let mut seek = None;
    let _ = background;
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("vision-page-height"), ui.available_height()));
    crate::offline_stats::bounded_page(ui, "vision-actions-page", |ui| {
        let mode_id = ui.id().with("vision-actions-mode");
        let mut mode = ui.data(|d| d.get_temp::<usize>(mode_id)).unwrap_or(0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut mode, 0, "Ward log");
            ui.selectable_value(&mut mode, 1, "Actions");
        });
        ui.data_mut(|d| d.insert_temp(mode_id, mode));
        if mode == 0 {
            ui.horizontal(|ui| {
                ui.colored_label(
                    color(2),
                    format!(
                        "Radiant: {}",
                        data.wards.iter().filter(|w| w.team == 2).count()
                    ),
                );
                ui.colored_label(
                    color(3),
                    format!(
                        "Dire: {}",
                        data.wards.iter().filter(|w| w.team == 3).count()
                    ),
                );
                ui.label(format!(
                    "{} Observer · {} Sentry",
                    data.wards.iter().filter(|w| !w.sentry).count(),
                    data.wards.iter().filter(|w| w.sentry).count()
                ));
            });
            let filter_id = ui.id().with("ward-filter");
            let mut filter = ui.data(|d| d.get_temp::<u8>(filter_id)).unwrap_or(0);
            let sort_id = ui.id().with("ward-sort");
            let mut sort = ui
                .data(|d| d.get_temp::<(usize, bool)>(sort_id))
                .unwrap_or((0, true));
            ui.horizontal(|ui| {
                for (v, label) in [(0, "Both teams"), (2, "Radiant"), (3, "Dire")] {
                    ui.selectable_value(&mut filter, v, label);
                }
            });
            ui.data_mut(|d| d.insert_temp(filter_id, filter));
            let mut wards: Vec<_> = data
                .wards
                .iter()
                .filter(|w| filter == 0 || filter == w.team)
                .collect();
            wards.sort_by(|a, b| {
                let c = match sort.0 {
                    1 => a.sentry.cmp(&b.sentry),
                    2 => player_name(data, a.owner).cmp(&player_name(data, b.owner)),
                    3 => a
                        .removed
                        .unwrap_or(data.duration)
                        .total_cmp(&b.removed.unwrap_or(data.duration)),
                    4 => (a.removed.unwrap_or(data.duration) - a.placed)
                        .total_cmp(&(b.removed.unwrap_or(data.duration) - b.placed)),
                    5 => a.killer.cmp(&b.killer),
                    _ => a.placed.total_cmp(&b.placed),
                };
                if sort.1 { c } else { c.reverse() }
            });
            if wards.is_empty() {
                ui.weak("No ward entities available in this replay.");
                return;
            }
            let width = ui.available_width();
            let widths = [
                70.,
                85.,
                (width * 0.25).max(125.),
                75.,
                82.,
                (width * 0.19).max(100.),
            ];
            ui.horizontal(|ui| {
                for (i, label) in ["Placed", "Type", "Owner", "Ended", "Lifetime", "Killed by"]
                    .into_iter()
                    .enumerate()
                {
                    if ui
                        .add_sized(
                            [widths[i], 23.],
                            egui::Button::new(format!(
                                "{label}{}",
                                if sort.0 == i {
                                    if sort.1 { " ↑" } else { " ↓" }
                                } else {
                                    ""
                                }
                            ))
                            .frame(false),
                        )
                        .clicked()
                    {
                        sort = (i, sort.0 != i || !sort.1);
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(sort_id, sort));
            let body_height = (ui
                .ctx()
                .data(|d| d.get_temp::<f32>(egui::Id::new("vision-page-height")))
                .unwrap_or(400.)
                - 105.)
                .max(90.);
            egui::ScrollArea::vertical()
                .id_salt("ward-log-only")
                .max_height(body_height)
                .auto_shrink([false, false])
                .show_rows(ui, 25., wards.len(), |ui, range| {
                    for j in range {
                        let w = wards[j];
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[0], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if crate::offline_stats::time_link(ui, w.placed).clicked() {
                                        seek = Some(w.placed);
                                    }
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[1], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let key = if w.sentry {
                                        "ward_sentry"
                                    } else {
                                        "ward_observer"
                                    };
                                    if let Some(t) = icons.get(ui.ctx(), "items", key) {
                                        ui.add(
                                            egui::Image::new(&t)
                                                .fit_to_exact_size(egui::vec2(28., 19.)),
                                        )
                                        .on_hover_text(
                                            if w.sentry { "Sentry" } else { "Observer" },
                                        );
                                    } else {
                                        ui.colored_label(
                                            color(w.team),
                                            if w.sentry { "Sentry" } else { "Observer" },
                                        );
                                    }
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[2], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let name = player_name(data, w.owner);
                                    if let Some(h) = w
                                        .owner
                                        .and_then(|id| data.players.get(&id))
                                        .and_then(|p| p.hero.as_deref())
                                    {
                                        if let Some(tex) = icons.get(ui.ctx(), "heroes", h) {
                                            ui.add(
                                                egui::Image::new(&tex)
                                                    .fit_to_exact_size(egui::vec2(31., 20.)),
                                            );
                                        }
                                    }
                                    ui.colored_label(color(w.team), crate::hero_title(&name));
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[3], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.monospace(crate::clock_label(
                                        w.removed.unwrap_or(data.duration),
                                    ));
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[4], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.monospace(crate::clock_label(
                                        (w.removed.unwrap_or(data.duration) - w.placed).max(0.),
                                    ))
                                    .on_hover_text(format!("x {:.0}, y {:.0}", w.x, w.y));
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(widths[5], 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if let Some(k) = &w.killer {
                                        if let Some(t) = icons.get(ui.ctx(), "heroes", k) {
                                            ui.add(
                                                egui::Image::new(&t)
                                                    .fit_to_exact_size(egui::vec2(28., 19.)),
                                            );
                                        }
                                        ui.label(crate::hero_title(k));
                                    } else {
                                        ui.weak("–");
                                    }
                                },
                            );
                        });
                    }
                });
            return;
        }
        ui.heading("Actions");
        if data.players.values().all(|p| p.orders.is_empty()) {
            ui.weak("Player unit orders not available in this replay.");
            return;
        }
        ui.weak("Recorded unit orders per minute; not mouse clicks or keyboard inputs.");
        let id = ui.id().with("action_sort");
        let mut sort = ui
            .data_mut(|d| d.get_temp::<(usize, bool)>(id))
            .unwrap_or((1, false));
        let counts = |p: &ActionPlayer| {
            let get = |keys: &[i32]| {
                keys.iter()
                    .map(|k| p.orders.get(k).copied().unwrap_or(0))
                    .sum::<u64>()
            };
            let total = p.orders.values().sum::<u64>();
            let movement = get(&[1, 2, 28, 29, 39]);
            let attacks = get(&[3, 4]);
            let casts = get(&[5, 6, 7, 8, 9, 20, 26, 40]);
            [
                0,
                total,
                movement,
                attacks,
                casts,
                total.saturating_sub(movement + attacks + casts),
            ]
        };
        let mut rows: Vec<_> = data
            .players
            .iter()
            .filter(|(_, p)| !p.orders.is_empty())
            .collect();
        rows.sort_by(|(aid, a), (bid, b)| {
            let cmp = if sort.0 == 0 {
                a.hero.cmp(&b.hero)
            } else {
                counts(a)[sort.0].cmp(&counts(b)[sort.0])
            };
            (if sort.1 { cmp } else { cmp.reverse() }).then_with(|| aid.cmp(bid))
        });
        let wide = ui.available_width() >= 560.;
        egui::Grid::new(id.with("table"))
            .striped(true)
            .num_columns(if wide { 7 } else { 3 })
            .show(ui, |ui| {
                for (i, heading) in ["Hero", "Orders/min", "Move", "Attack", "Cast", "Other"]
                    .into_iter()
                    .enumerate()
                    .take(if wide { 6 } else { 2 })
                {
                    let label = if sort.0 == i {
                        format!("{heading} {}", if sort.1 { "↑" } else { "↓" })
                    } else {
                        heading.to_owned()
                    };
                    if ui.small_button(label).clicked() {
                        sort = if sort.0 == i {
                            (i, !sort.1)
                        } else {
                            (i, i == 0)
                        };
                        ui.data_mut(|d| d.insert_temp(id, sort));
                        ui.ctx().request_repaint();
                    }
                }
                ui.weak("Activity");
                ui.end_row();
                for (pid, p) in rows {
                    let c = counts(p);
                    ui.horizontal(|ui| {
                        if let Some(hero) = p.hero.as_deref() {
                            if let Some(tex) = icons.get(ui.ctx(), "heroes", hero) {
                                ui.add(
                                    egui::Image::new(&tex).fit_to_exact_size(egui::vec2(34., 20.)),
                                )
                                .on_hover_text(crate::hero_title(hero));
                            }
                        }
                        ui.label(
                            egui::RichText::new(player_name(data, Some(*pid)))
                                .color(color(p.team.unwrap_or(0))),
                        );
                    });
                    ui.label(format!(
                        "{:.1}",
                        c[1] as f64 / (data.duration / 60.).max(1.)
                    ))
                    .on_hover_text(format!("{} unit orders", c[1]));
                    if wide {
                        for v in c.iter().skip(2) {
                            ui.monospace(v.to_string());
                        }
                    }
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(
                            if wide {
                                ui.available_width().clamp(75., 300.)
                            } else {
                                75.
                            },
                            22.,
                        ),
                        Sense::click(),
                    );
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 3., Color32::from_gray(35));
                    let end = (data.duration / 60.).ceil().max(1.) as i32;
                    let max = p.bins.values().copied().max().unwrap_or(1).max(1);
                    for (minute, n) in p.bins.iter().filter(|(m, _)| **m >= 0 && **m < end) {
                        let width = rect.width() / end as f32;
                        let height = rect.height() * (*n as f32 / max as f32);
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(
                                    rect.left() + width * (*minute as f32),
                                    rect.bottom() - height,
                                ),
                                egui::vec2(width.max(1.) - 0.5, height),
                            ),
                            0.,
                            color(p.team.unwrap_or(0)),
                        );
                    }
                    if let Some(mouse) = response.hover_pos() {
                        let minute = (((mouse.x - rect.left()) / rect.width()) * end as f32)
                            .floor()
                            .clamp(0., (end - 1) as f32)
                            as i32;
                        if response.clicked() {
                            seek = Some(minute as f64 * 60.);
                        }
                        response.on_hover_text(format!(
                            "{} · {} orders",
                            crate::clock_label(minute as f64 * 60.),
                            p.bins.get(&minute).unwrap_or(&0)
                        ));
                    }
                    ui.end_row();
                }
            });
    });
    seek
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ward_visible_only_at_recorded_lifetime() {
        let w = Ward {
            sentry: false,
            team: 2,
            owner: Some(1),
            x: 100.,
            y: 200.,
            placed: -25.,
            removed: Some(80.),
            killer: None,
        };
        assert!(!w.active_at(-26.));
        assert!(w.active_at(-25.));
        assert!(w.active_at(79.99));
        assert!(!w.active_at(80.));
        assert!(!w.active_at(f64::NAN));
        let open = Ward { removed: None, ..w };
        assert!(open.active_at(500.));
        let payload = VisionActions {
            wards: vec![open],
            ..Default::default()
        };
        assert_eq!(
            serde_json::from_str::<VisionActions>(&serde_json::to_string(&payload).unwrap())
                .unwrap(),
            payload
        );
    }
}
