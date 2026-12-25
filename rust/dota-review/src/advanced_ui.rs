use super::*;
use crate::advanced_stats::{ProgressPlayer, TimedIcon};
fn portrait(
    ui: &mut Ui,
    s: &OfflineStats,
    i: usize,
    icons: &mut dyn Icons,
    size: egui::Vec2,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = &s.players[i];
    if let Some(h) = p.hero.as_deref() {
        if let Some(t) = icons.get(ui.ctx(), "heroes", h) {
            crate::icons::paint_fitted(ui.painter(), r, &t, Color32::WHITE);
        } else {
            ui.painter().rect_filled(r, 2., team_color(i));
        }
        response.on_hover_text(human_name(h))
    } else {
        response
    }
}
fn select_hero(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons, id: &str) -> usize {
    let id = ui.id().with(id);
    let mut slot = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(9);
    ui.horizontal(|ui| {
        for i in 0..10 {
            let r = portrait(ui, s, i, icons, vec2(38., 26.));
            if i == slot {
                ui.painter().rect_stroke(
                    r.rect,
                    2.,
                    Stroke::new(1.5_f32, theme::GOLD),
                    egui::StrokeKind::Inside,
                );
            }
            if r.clicked() {
                slot = i;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, slot));
    slot
}
fn option(v: Option<u64>) -> String {
    v.map(number_text).unwrap_or_else(|| "–".into())
}
fn lane_name(i: usize) -> &'static str {
    ["Top", "Mid", "Bottom", "Other"][i.min(3)]
}
fn lane_slot(s: &OfflineStats, i: usize) -> Option<usize> {
    let values = s.advanced.lane_seconds[i];
    let (j, n) = values.iter().take(3).enumerate().max_by_key(|(_, n)| *n)?;
    (*n >= 30 && *n > values[3] / 2).then_some(j)
}
fn paint_item(
    ui: &Ui,
    painter: &egui::Painter,
    r: egui::Rect,
    name: &str,
    icons: &mut dyn Icons,
    ability: bool,
) {
    let key = name.trim_start_matches("item_");
    if let Some(t) = icons.get(ui.ctx(), if ability { "abilities" } else { "items" }, key) {
        crate::icons::paint_fitted(painter, r, &t, Color32::WHITE);
    } else {
        painter.rect_filled(r, 2., theme::INK);
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "?",
            egui::FontId::proportional(11.),
            theme::PAPER,
        );
    }
}
fn item(ui: &mut Ui, e: &TimedIcon, icons: &mut dyn Icons, ability: bool) {
    let (r, response) = ui.allocate_exact_size(
        vec2(if ability { 24. } else { 29. }, 21.),
        egui::Sense::hover(),
    );
    paint_item(ui, ui.painter(), r, &e.name, icons, ability);
    response.on_hover_text(format!(
        "{} · {}{}",
        human_name(&e.name),
        crate::clock_label(e.clock),
        e.level.map(|l| format!(" · Lv {l}")).unwrap_or_default()
    ));
}
fn timeline_popup(
    r: &egui::Response,
    entries: &[&TimedIcon],
    icons: &mut dyn Icons,
    ability: bool,
) {
    egui::Popup::from_toggle_button_response(r)
        .width(310.)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(280.)
                .show(ui, |ui| {
                    for e in entries {
                        ui.horizontal(|ui| {
                            item(ui, e, icons, ability);
                            ui.monospace(crate::clock_label(e.clock));
                            ui.label(human_name(&e.name));
                        });
                    }
                });
        });
}
fn is_consumable(name: &str) -> bool {
    matches!(
        name,
        "item_tango"
            | "item_flask"
            | "item_clarity"
            | "item_faerie_fire"
            | "item_tpscroll"
            | "item_smoke_of_deceit"
            | "item_ward_observer"
            | "item_ward_sentry"
    )
}
pub(super) fn purchases(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons, ability: bool) {
    let rows = if ability {
        &s.advanced.upgrades
    } else {
        &s.advanced.purchases
    };
    let last = s.last_clock.unwrap_or(600.).max(60.);
    let id = ui.id().with(("consumables", ability));
    let mut consumables = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if !ability {
        ui.horizontal(|ui| {
            ui.checkbox(&mut consumables, tr(ui, "Show consumables"));
            ui.weak("Click grouped purchases for exact times");
        });
    }
    ui.data_mut(|d| d.insert_temp(id, consumables));
    let width = ui.available_width().max(1.);
    let label_w = (width * 0.15).clamp(72., 145.);
    let row_h = if ability { 29. } else { 25. };
    let header = if ability { 0. } else { 18. };
    let start = rows
        .iter()
        .flatten()
        .map(|e| e.clock)
        .fold(0., f64::min)
        .min(-1.);
    let span = (last - start).max(1.);
    let (all, _) = ui.allocate_exact_size(vec2(width, header + 10. * row_h), egui::Sense::hover());
    let p = ui.painter_at(all);
    let time_rect = egui::Rect::from_min_max(
        pos2(all.left() + label_w, all.top() + header),
        all.max - vec2(4., 0.),
    );
    let x =
        |t: f64| time_rect.left() + time_rect.width() * ((t - start) / span).clamp(0., 1.) as f32;
    if !ability {
        for k in 0..=4 {
            let t = if k == 0 { 0. } else { last * k as f64 / 4. };
            let xx = x(t);
            p.line_segment(
                [pos2(xx, time_rect.top()), pos2(xx, time_rect.bottom())],
                Stroke::new(0.65_f32, theme::EDGE.gamma_multiply(0.5)),
            );
            p.text(
                pos2(xx, all.top() + 3.),
                if k == 4 {
                    Align2::RIGHT_TOP
                } else {
                    Align2::CENTER_TOP
                },
                crate::clock_label(t),
                egui::FontId::monospace(9.5),
                theme::PAPER,
            );
        }
    }
    for i in 0..10 {
        let top = time_rect.top() + i as f32 * row_h;
        let row = egui::Rect::from_min_size(pos2(all.left(), top), vec2(width, row_h));
        if i % 2 == 0 {
            p.rect_filled(row, 0., theme::SURFACE.gamma_multiply(0.30));
        }
        if i == 5 {
            p.line_segment(
                [row.left_top(), row.right_top()],
                Stroke::new(1.0_f32, theme::EDGE),
            );
        }
        let hero = s.players[i]
            .hero
            .as_deref()
            .map(human_name)
            .unwrap_or_else(|| format!("#{}", i + 1));
        let hr = egui::Rect::from_min_size(row.min + vec2(3., 3.), vec2(29., 19.));
        if let Some(t) = s.players[i]
            .hero
            .as_deref()
            .and_then(|h| icons.get(ui.ctx(), "heroes", h))
        {
            crate::icons::paint_fitted(&p, hr, &t, Color32::WHITE);
        }
        let label = egui::Rect::from_min_max(
            row.min + vec2(36., 0.),
            pos2(time_rect.left() - 3., row.bottom()),
        );
        p.with_clip_rect(label).text(
            label.left_center(),
            Align2::LEFT_CENTER,
            &hero,
            egui::FontId::proportional(11.),
            team_color(i),
        );
        ui.interact(
            egui::Rect::from_min_max(row.min, label.max),
            ui.id().with(("timeline-hero", i)),
            egui::Sense::hover(),
        )
        .on_hover_text(&hero);
        let mut events: Vec<_> = rows[i]
            .iter()
            .filter(|e| ability || consumables || !is_consumable(&e.name))
            .collect();
        events.sort_by(|a, b| a.clock.total_cmp(&b.clock));
        if ability {
            let tile_w = 34.;
            let capacity = (time_rect.width() / tile_w).floor().max(1.) as usize;
            let shown = events.len().min(
                capacity
                    .saturating_sub(usize::from(events.len() > capacity))
                    .max(1),
            );
            for (j, e) in events.iter().take(shown).enumerate() {
                let r = egui::Rect::from_min_size(
                    pos2(time_rect.left() + j as f32 * tile_w + 1., top + 1.),
                    vec2(tile_w - 2., 27.),
                );
                let art =
                    egui::Rect::from_center_size(pos2(r.center().x, r.top() + 9.), vec2(22., 17.));
                paint_item(ui, &p, art, &e.name, icons, true);
                p.text(
                    pos2(r.center().x, r.bottom() - 1.),
                    Align2::CENTER_BOTTOM,
                    crate::clock_label(e.clock),
                    egui::FontId::monospace(9.2),
                    theme::PAPER,
                );
                ui.interact(
                    r,
                    ui.id().with(("upgrade-tile", i, j)),
                    egui::Sense::hover(),
                )
                .on_hover_text(format!(
                    "{} · {} · Lv {}",
                    human_name(&e.name),
                    crate::clock_label(e.clock),
                    e.level.unwrap_or(0)
                ));
            }
            if shown < events.len() {
                let r = egui::Rect::from_min_size(
                    pos2(time_rect.left() + shown as f32 * tile_w, top + 2.),
                    vec2(30., 25.),
                );
                let response =
                    ui.interact(r, ui.id().with(("upgrade-more", i)), egui::Sense::click());
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    format!("+{}", events.len() - shown),
                    egui::FontId::monospace(10.),
                    theme::GOLD,
                );
                timeline_popup(&response, &events[shown..], icons, true);
            }
            continue;
        }
        p.line_segment(
            [
                pos2(time_rect.left(), row.center().y),
                pos2(time_rect.right(), row.center().y),
            ],
            Stroke::new(0.7_f32, theme::EDGE.gamma_multiply(0.5)),
        );
        let tile_w = 31.;
        let mut clusters: Vec<Vec<&TimedIcon>> = vec![];
        for e in events {
            if clusters
                .last()
                .and_then(|c| c.first())
                .is_some_and(|first| x(e.clock) - x(first.clock) < tile_w)
            {
                clusters.last_mut().unwrap().push(e);
            } else {
                clusters.push(vec![e]);
            }
        }
        for (j, group) in clusters.iter().enumerate() {
            let first = group[0];
            let e = group
                .iter()
                .rev()
                .find(|e| !e.name.contains("recipe") && !is_consumable(&e.name))
                .copied()
                .unwrap_or(first);
            let xx = x(first.clock).clamp(
                time_rect.left() + 14.,
                (time_rect.right() - 14.).max(time_rect.left() + 14.),
            );
            let r = egui::Rect::from_center_size(pos2(xx, row.center().y), vec2(28., 21.));
            p.rect_filled(r, 2., theme::INK);
            paint_item(ui, &p, r, &e.name, icons, false);
            if group.len() > 1 {
                let badge =
                    egui::Rect::from_min_size(r.right_top() - vec2(13., 0.), vec2(14., 10.));
                p.rect_filled(badge, 2., Color32::from_black_alpha(225));
                p.text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    format!("+{}", group.len() - 1),
                    egui::FontId::monospace(8.),
                    theme::PAPER,
                );
            }
            let response = ui.interact(
                r,
                ui.id().with(("purchase-group", i, j)),
                egui::Sense::click(),
            );
            let response = response.on_hover_text(
                group
                    .iter()
                    .take(20)
                    .map(|e| format!("{}  {}", crate::clock_label(e.clock), human_name(&e.name)))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            if group.len() > 1 {
                timeline_popup(&response, group, icons, false);
            }
        }
    }
}
pub(super) fn laning(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) -> Option<f64> {
    section(
        ui,
        "Laning",
        "Opening lanes use the first ten minutes. Later checkpoints keep those lane assignments for comparison.",
    );
    if s.advanced.progress.is_empty() {
        ui.weak("Replay needs a fresh parse");
        return None;
    }
    let id = ui.id().with("lane-minute");
    let last = s
        .last_clock
        .or_else(|| s.advanced.progress.last().map(|p| p.clock))
        .unwrap_or(600.)
        .max(0.);
    let mut at = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(last.min(600.));
    at = at.min(last);
    ui.horizontal_wrapped(|ui| {
        ui.weak("Opening lanes:");
        for m in [2, 4, 6, 8, 10, 15, 20, 25, 30, 40, 50, 60] {
            let t = m as f64 * 60.;
            if t > last {
                break;
            }
            if m == 15 {
                ui.separator();
                ui.weak("Later:");
            }
            ui.selectable_value(&mut at, t, format!("{m}m"));
        }
        ui.selectable_value(&mut at, last, format!("End {}", crate::clock_label(last)));
    });
    ui.data_mut(|d| d.insert_temp(id, at));
    let sample = s.advanced.at(at)?;
    if s.advanced.lane_known {
        ui.columns(3, |cols| {
            for (lane, ui) in cols.iter_mut().enumerate() {
                stats_surface().inner_margin(5.).show(ui, |ui| {
                    ui.label(RichText::new(tr(ui, lane_name(lane))).strong());
                    let sums: [u64; 2] = std::array::from_fn(|team| {
                        (team * 5..team * 5 + 5)
                            .filter(|i| lane_slot(s, *i) == Some(lane))
                            .filter_map(|i| sample.players[i].net)
                            .sum()
                    });
                    ui.horizontal(|ui| {
                        for (team, color) in [(0, RADIANT), (1, DIRE)] {
                            for i in
                                (team * 5..team * 5 + 5).filter(|i| lane_slot(s, *i) == Some(lane))
                            {
                                portrait(ui, s, i, icons, vec2(28., 19.));
                            }
                            ui.colored_label(color, number_text(sums[team]));
                        }
                    });
                    let delta = sums[0] as i64 - sums[1] as i64;
                    ui.colored_label(
                        if delta >= 0 { RADIANT } else { DIRE },
                        format!(
                            "{} {}",
                            if delta >= 0 { "Radiant" } else { "Dire" },
                            number_text(delta.unsigned_abs())
                        ),
                    );
                });
            }
        });
    }
    stats_surface().inner_margin(5.).show(ui, |ui| {
        let v = |p: &ProgressPlayer, col| match col {
            2 => p.level,
            3 => p.net,
            4 => p.xp,
            5 => p.lh,
            6 => p.dn,
            _ => p.k,
        };
        data_table(
            ui,
            "laning-table",
            &[
                "Hero",
                "Lane",
                "Level",
                "Net worth",
                "Total XP",
                "Last hits",
                "Denies",
                "K/D/A",
            ],
            &[1.8, 0.9, 0.7, 1., 1., 0.9, 0.7, 1.],
            680.,
            10,
            TableSort::new(3, true),
            |i, c| match c {
                0 => hero_sort(s, i),
                1 => sort_text(lane_slot(s, i).map(lane_name)),
                _ => sort_number(v(&sample.players[i], c).map(|n| n as f64)),
            },
            |ui, i, c| {
                let p = &sample.players[i];
                match c {
                    0 => hero_cell(ui, i, &s.players[i], icons),
                    1 => {
                        let lane = lane_slot(s, i).map(lane_name).unwrap_or("–");
                        let response = ui.label(lane);
                        if s.advanced.lane_known {
                            response.on_hover_text(
                                s.advanced.lane_seconds[i]
                                    .iter()
                                    .enumerate()
                                    .map(|(i, n)| {
                                        format!(
                                            "{}: {}",
                                            lane_name(i),
                                            crate::clock_label(*n as f64)
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            );
                        }
                    }
                    7 => {
                        ui.label(format!("{}/{}/{}", option(p.k), option(p.d), option(p.a)));
                    }
                    _ => {
                        ui.monospace(option(v(p, c)));
                    }
                }
            },
        );
    });
    None
}
fn matrix(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons, damage: bool) {
    outline_panel().show(ui, |ui| {
        ui.label(
            RichText::new(if damage {
                "Damage exchanged"
            } else {
                "Kills exchanged"
            })
            .strong()
            .size(13.),
        );
        ui.horizontal(|ui| {
            ui.colored_label(RADIANT, "Row → column");
            ui.colored_label(DIRE, "Column → row");
        });
        let width = ui.available_width();
        let label = 32.;
        let w = ((width - label - 18.) / 5.).clamp(43., if damage { 92. } else { 65. });
        let height = 25.;
        let (rect, _) =
            ui.allocate_exact_size(vec2(label + 5. * w, 6. * height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        for d in 5..10 {
            let x = rect.left() + label + (d - 5) as f32 * w;
            let r = egui::Rect::from_center_size(
                pos2(x + w / 2., rect.top() + height / 2.),
                vec2(33., 21.),
            );
            if let Some(tex) = s.players[d]
                .hero
                .as_deref()
                .and_then(|h| icons.get(ui.ctx(), "heroes", h))
            {
                crate::icons::paint_fitted(&painter, r, &tex, Color32::WHITE);
            }
            painter.rect_stroke(r, 2., Stroke::new(1_f32, DIRE), egui::StrokeKind::Inside);
            ui.interact(
                r,
                ui.id().with(("matchup-col", damage, d)),
                egui::Sense::hover(),
            )
            .on_hover_text(
                s.players[d]
                    .hero
                    .as_deref()
                    .map(human_name)
                    .unwrap_or_default(),
            );
        }
        for r in 0..5 {
            let top = rect.top() + (r + 1) as f32 * height;
            let portrait = egui::Rect::from_center_size(
                pos2(rect.left() + label / 2., top + height / 2.),
                vec2(29., 20.),
            );
            if let Some(tex) = s.players[r]
                .hero
                .as_deref()
                .and_then(|h| icons.get(ui.ctx(), "heroes", h))
            {
                crate::icons::paint_fitted(&painter, portrait, &tex, Color32::WHITE);
            }
            painter.rect_stroke(
                portrait,
                2.,
                Stroke::new(1_f32, RADIANT),
                egui::StrokeKind::Inside,
            );
            ui.interact(
                portrait,
                ui.id().with(("matchup-row", damage, r)),
                egui::Sense::hover(),
            )
            .on_hover_text(
                s.players[r]
                    .hero
                    .as_deref()
                    .map(human_name)
                    .unwrap_or_default(),
            );
            for d in 5..10 {
                let a = if damage {
                    s.advanced.damage[r][d]
                } else {
                    s.advanced.kills[r][d] as u64
                };
                let b = if damage {
                    s.advanced.damage[d][r]
                } else {
                    s.advanced.kills[d][r] as u64
                };
                let cell = egui::Rect::from_min_size(
                    pos2(rect.left() + label + (d - 5) as f32 * w, top),
                    vec2(w, height),
                )
                .shrink(1.);
                let resp = ui.interact(
                    cell,
                    ui.id().with(("matchup-cell", damage, r, d)),
                    egui::Sense::hover(),
                );
                if resp.hovered() {
                    painter.rect_filled(cell, 3., theme::SURFACE);
                } else {
                    painter.rect_stroke(
                        cell,
                        2.,
                        Stroke::new(0.6_f32, theme::EDGE.gamma_multiply(0.4)),
                        egui::StrokeKind::Inside,
                    );
                }
                let font = egui::FontId::monospace(if damage { 10. } else { 12. });
                let aa = number_text(a);
                let bb = number_text(b);
                painter.text(
                    cell.center() - vec2(3., 0.),
                    Align2::RIGHT_CENTER,
                    aa,
                    font.clone(),
                    RADIANT,
                );
                painter.text(
                    cell.center() + vec2(3., 0.),
                    Align2::LEFT_CENTER,
                    bb,
                    font,
                    DIRE,
                );
                let row = s.players[r]
                    .hero
                    .as_deref()
                    .map(human_name)
                    .unwrap_or_default();
                let col = s.players[d]
                    .hero
                    .as_deref()
                    .map(human_name)
                    .unwrap_or_default();
                resp.on_hover_text(format!(
                    "{row} → {col}: {} {}\n{col} → {row}: {} {}",
                    number_text(a),
                    if damage { "damage" } else { "kills" },
                    number_text(b),
                    if damage { "damage" } else { "kills" }
                ));
            }
        }
    });
}
pub(super) fn matchups(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    if s.advanced.progress.is_empty() {
        ui.weak("Replay needs a fresh parse");
        return;
    }
    if ui.available_width() >= 780. {
        ui.columns(2, |cols| {
            matrix(&mut cols[0], s, icons, false);
            matrix(&mut cols[1], s, icons, true);
        });
    } else {
        let damage = submode(ui, "matchup-kind", &["Kills", "Damage"]) == 1;
        matrix(ui, s, icons, damage);
    }
}
pub(super) fn damage_sources(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    let i = select_hero(ui, s, icons, "damage-source-hero");
    let mut dealt: Vec<_> = s.advanced.damage_sources[i]
        .iter()
        .map(|(k, v)| (k.as_str(), v.total))
        .collect();
    let mut received: Vec<_> = s.advanced.received_sources[i]
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    dealt.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    received.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    let full = ui.available_width();
    let gap = 6.;
    let fraction = if full >= 800. && received.len() > dealt.len() * 2 {
        0.34
    } else if full >= 800. && dealt.len() > received.len() * 2 {
        0.66
    } else {
        0.5
    };
    let mut card = |ui: &mut Ui, left: bool, entries: &[(&str, u64)]| {
        outline_panel().show(ui, |ui| {
            let title = if left {
                "Damage dealt"
            } else {
                "Damage received"
            };
            ui.horizontal(|ui| {
                ui.strong(title);
                ui.weak(number_text(entries.iter().map(|(_, n)| *n).sum()));
            });
            let height = (page_height(ui) - 110.).max(60.);
            let max = entries.first().map(|(_, n)| *n).unwrap_or(1).max(1);
            let cols = if ui.available_width() >= 570. && entries.len() > ((height / 20.) as usize)
            {
                2
            } else {
                1
            };
            let n = entries.len().div_ceil(cols).max(1);
            egui::ScrollArea::vertical()
                .max_height(height)
                .id_salt(("damage-source-list", left))
                .show(ui, |ui| {
                    ui.columns(cols, |columns| {
                        for (column, chunk) in columns.iter_mut().zip(entries.chunks(n)) {
                            for &(name, value) in chunk {
                                let (r, response) = column.allocate_exact_size(
                                    vec2(column.available_width().max(1.), 19.),
                                    egui::Sense::hover(),
                                );
                                let painter = column.painter_at(r);
                                let art =
                                    egui::Rect::from_min_size(r.min + vec2(1., 1.), vec2(25., 17.));
                                paint_item(
                                    column,
                                    &painter,
                                    art,
                                    name,
                                    icons,
                                    !name.starts_with("item_"),
                                );
                                let label = human_name(name);
                                let v = number_text(value);
                                let font = egui::FontId::monospace(11.);
                                let nw = painter
                                    .layout_no_wrap(v.clone(), font.clone(), theme::PAPER)
                                    .size()
                                    .x
                                    + 5.;
                                let name_w = (r.width() * 0.43).clamp(35., 132.);
                                let nr = egui::Rect::from_min_size(
                                    r.min + vec2(30., 0.),
                                    vec2(name_w, 19.),
                                );
                                painter.with_clip_rect(nr).text(
                                    nr.left_center(),
                                    Align2::LEFT_CENTER,
                                    &label,
                                    egui::FontId::proportional(11.),
                                    theme::PAPER,
                                );
                                let x = r.left() + 30. + name_w + 3.;
                                let bar = egui::Rect::from_min_max(
                                    pos2(x, r.top() + 7.),
                                    pos2((r.right() - nw).max(x + 1.), r.bottom() - 6.),
                                );
                                painter.rect_filled(bar, 2., theme::EDGE.gamma_multiply(0.35));
                                painter.rect_filled(
                                    egui::Rect::from_min_size(
                                        bar.min,
                                        vec2(bar.width() * value as f32 / max as f32, bar.height()),
                                    ),
                                    2.,
                                    team_color(i),
                                );
                                painter.text(
                                    r.right_center(),
                                    Align2::RIGHT_CENTER,
                                    &v,
                                    font,
                                    theme::PAPER,
                                );
                                response.on_hover_ui(|ui| {
                                    ui.strong(format!("{label}: {v}"));
                                    if let Some(src) =
                                        s.advanced.damage_sources[i].get(name).filter(|_| left)
                                    {
                                        for (t, n) in
                                            src.targets.iter().enumerate().filter(|(_, n)| **n > 0)
                                        {
                                            ui.horizontal(|ui| {
                                                portrait(ui, s, t, icons, vec2(28., 20.));
                                                ui.label(
                                                    s.players[t]
                                                        .hero
                                                        .as_deref()
                                                        .map(human_name)
                                                        .unwrap_or_default(),
                                                );
                                                ui.monospace(number_text(*n));
                                            });
                                        }
                                    }
                                });
                            }
                        }
                    })
                });
        });
    };
    if full >= 620. {
        ui.horizontal_top(|ui| {
            let a = (full - gap) * fraction;
            ui.allocate_ui_with_layout(
                vec2(a, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(a);
                    card(ui, true, &dealt);
                },
            );
            let b = (full - a - gap - ui.spacing().item_spacing.x).max(100.);
            ui.allocate_ui_with_layout(
                vec2(b, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(b);
                    card(ui, false, &received);
                },
            );
        });
    } else {
        let m = submode(ui, "damage-direction", &["Dealt", "Received"]);
        card(ui, m == 0, if m == 0 { &dealt } else { &received });
    }
}
pub(super) fn deaths(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    let a = &s.advanced;
    stats_surface().inner_margin(5.).show(ui, |ui| {
        data_table(
            ui,
            "death-overview",
            &[
                "Hero",
                "Deaths",
                "Time dead",
                "Streak",
                "Multi-kill",
                "Biggest hit",
                "Killed by",
            ],
            &[1.6, 0.6, 0.8, 0.75, 0.75, 1.1, 2.4],
            700.,
            10,
            TableSort::new(1, true),
            |i, c| match c {
                0 => hero_sort(s, i),
                1 => sort_number(s.players[i].deaths.map(|v| v as f64)),
                2 => sort_number(Some(a.dead_seconds[i] as f64)),
                3 => sort_number(Some(a.streak[i] as f64)),
                4 => sort_number(Some(a.multi[i] as f64)),
                5 => sort_number(a.biggest_hit[i].as_ref().map(|h| h.value as f64)),
                _ => sort_number(Some(
                    a.deaths.iter().filter(|d| d.victim as usize == i).count() as f64,
                )),
            },
            |ui, i, c| match c {
                0 => hero_cell(ui, i, &s.players[i], icons),
                1 => {
                    ui.monospace(option(s.players[i].deaths));
                }
                2 => {
                    ui.monospace(crate::clock_label(a.dead_seconds[i] as f64));
                }
                3 => {
                    ui.monospace(a.streak[i].to_string());
                }
                4 => {
                    ui.monospace(a.multi[i].to_string());
                }
                5 => {
                    if let Some(h) = &a.biggest_hit[i] {
                        portrait(ui, s, h.target as usize, icons, vec2(29., 20.));
                        ui.monospace(number_text(h.value)).on_hover_text(format!(
                            "{} at {}",
                            human_name(&h.name),
                            crate::clock_label(h.clock)
                        ));
                    }
                }
                _ => {
                    let events: Vec<_> =
                        a.deaths.iter().filter(|d| d.victim as usize == i).collect();
                    let cap = ((ui.available_width() - 30.) / 32.).max(1.) as usize;
                    for d in events.iter().take(cap) {
                        if let Some(k) = d.killer {
                            portrait(ui, s, k as usize, icons, vec2(28., 20.))
                                .on_hover_text(crate::clock_label(d.clock));
                        } else {
                            ui.small("☠").on_hover_text(crate::clock_label(d.clock));
                        }
                    }
                    if events.len() > cap {
                        ui.small(format!("+{}", events.len() - cap))
                            .on_hover_ui(|ui| {
                                for d in &events {
                                    ui.horizontal(|ui| {
                                        if let Some(k) = d.killer {
                                            portrait(ui, s, k as usize, icons, vec2(29., 20.));
                                        } else {
                                            ui.small("?");
                                        }
                                        ui.monospace(crate::clock_label(d.clock));
                                        ui.label(
                                            d.killer
                                                .and_then(|k| s.players[k as usize].hero.as_deref())
                                                .map(human_name)
                                                .unwrap_or_else(|| "Other".into()),
                                        );
                                    });
                                }
                            });
                    }
                }
            },
        );
    });
}
pub(super) fn farm(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    let mode = submode(ui, "farm-type", &["Last hits by time", "Unit kills"]);
    let last = s.last_clock.unwrap_or(600.);
    if mode == 0 {
        let mut times: Vec<f64> = (1..=5)
            .map(|i| i as f64 * 300.)
            .filter(|t| *t <= last)
            .collect();
        if times.is_empty() {
            times.push(last);
        }
        let labels: Vec<_> = times.iter().map(|t| crate::clock_label(*t)).collect();
        let mut heads = vec!["Hero"];
        heads.extend(labels.iter().map(String::as_str));
        let weights = vec![1.; heads.len()];
        stats_surface().inner_margin(5.).show(ui, |ui| {
            data_table(
                ui,
                "farm-time",
                &heads,
                &weights,
                550.,
                10,
                TableSort::new(heads.len() - 1, true),
                |i, c| {
                    if c == 0 {
                        hero_sort(s, i)
                    } else {
                        sort_number(
                            s.advanced
                                .at(times[c - 1])
                                .and_then(|p| p.players[i].lh)
                                .map(|v| v as f64),
                        )
                    }
                },
                |ui, i, c| {
                    if c == 0 {
                        hero_cell(ui, i, &s.players[i], icons)
                    } else {
                        let n = s.advanced.at(times[c - 1]).and_then(|p| p.players[i].lh);
                        let prev = if c == 1 {
                            Some(0)
                        } else {
                            s.advanced.at(times[c - 2]).and_then(|p| p.players[i].lh)
                        };
                        ui.monospace(option(n)).on_hover_text(format!(
                            "+{}",
                            option(n.zip(prev).map(|(n, p)| n.saturating_sub(p)))
                        ));
                    }
                },
            );
        });
    } else {
        let kinds = [
            "Lane creeps",
            "Neutral creeps",
            "Towers",
            "Couriers",
            "Roshan",
            "Wards",
            "Other units",
        ];
        let mut headers = vec!["Hero"];
        headers.extend(kinds);
        stats_surface().inner_margin(5.).show(ui, |ui| {
            data_table(
                ui,
                "unit-kill-grid",
                &headers,
                &[1.7, 1., 1., 0.8, 0.8, 0.8, 0.8, 1.],
                680.,
                10,
                TableSort::new(1, true),
                |i, c| {
                    if c == 0 {
                        hero_sort(s, i)
                    } else {
                        sort_number(Some(
                            *s.advanced.unit_kills[i].get(kinds[c - 1]).unwrap_or(&0) as f64,
                        ))
                    }
                },
                |ui, i, c| {
                    if c == 0 {
                        hero_cell(ui, i, &s.players[i], icons)
                    } else {
                        ui.monospace(
                            s.advanced.unit_kills[i]
                                .get(kinds[c - 1])
                                .copied()
                                .unwrap_or(0)
                                .to_string(),
                        );
                    }
                },
            )
        });
    }
}
pub(super) fn income(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    let xp = submode(ui, "income-kind", &["Gold sources", "XP sources"]) == 1;
    let mut data = if xp {
        s.advanced.experience.clone()
    } else {
        s.advanced.income.clone()
    };
    for i in 0..10 {
        let total = if xp {
            s.players[i].total_xp
        } else {
            s.players[i].total_gold
        };
        if let Some(total) = total {
            let observed = count_sum(&data[i]);
            if total > observed {
                data[i].insert("Unallocated".into(), total - observed);
            }
        }
    }
    let data = &data;
    let mut categories: BTreeMap<&str, u64> = BTreeMap::new();
    for row in data {
        for (k, v) in row {
            *categories.entry(k).or_default() += v;
        }
    }
    let mut categories: Vec<_> = categories.into_iter().collect();
    categories.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    if categories.is_empty() {
        ui.weak("No income events in this replay");
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (i, (k, _)) in categories.iter().enumerate() {
            ui.colored_label(COLORS[i % 10], *k);
        }
    });
    let max = data.iter().map(count_sum).max().unwrap_or(1).max(1);
    stats_surface().inner_margin(5.).show(ui, |ui| {
        for i in 0..10 {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(155., 24.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| hero_cell(ui, i, &s.players[i], icons),
                );
                let (r, res) = ui.allocate_exact_size(
                    vec2((ui.available_width() - 70.).max(60.), 17.),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(r, 3., theme::INK);
                let mut x = r.left();
                let mut text = String::new();
                for (j, (k, _)) in categories.iter().enumerate() {
                    let n = data[i].get(*k).copied().unwrap_or(0);
                    let w = r.width() * n as f32 / max as f32;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height())),
                        0.,
                        COLORS[j % 10],
                    );
                    x += w;
                    if n > 0 {
                        text.push_str(&format!(
                            "{} {k}: {}\n",
                            crate::phosphor::glyph(if xp { "lightning" } else { "coins" }),
                            number_text(n)
                        ));
                    }
                }
                res.on_hover_text(text);
                ui.monospace(number_text(count_sum(&data[i])));
            });
        }
    });
}
pub(super) fn objective_damage(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    let kinds = [
        "Top towers",
        "Mid towers",
        "Bottom towers",
        "Base",
        "Other buildings",
        "Total",
    ];
    let cat = |name: &str| {
        if name.contains("tower") && name.contains("top") {
            0
        } else if name.contains("tower") && name.contains("mid") {
            1
        } else if name.contains("tower") && (name.contains("bot") || name.contains("bottom")) {
            2
        } else if name.contains("tower")
            || name.contains("rax")
            || name.contains("barracks")
            || name.contains("fort")
            || name.contains("ancient")
        {
            3
        } else {
            4
        }
    };
    let groups: [[u64; 6]; 10] = std::array::from_fn(|i| {
        let mut a = [0; 6];
        for (n, v) in &s.advanced.objective_damage[i] {
            a[cat(n)] += *v;
            a[5] += *v;
        }
        a
    });
    let max: [u64; 6] =
        std::array::from_fn(|j| groups.iter().map(|v| v[j]).max().unwrap_or(1).max(1));
    let mut heads = vec!["Hero"];
    heads.extend(kinds);
    outline_panel().show(ui, |ui| {
        data_table(
            ui,
            "objective-all",
            &heads,
            &[1.6, 1., 1., 1., 1., 1., 1.],
            630.,
            10,
            TableSort::new(6, true),
            |i, c| {
                if c == 0 {
                    hero_sort(s, i)
                } else {
                    sort_number(Some(groups[i][c - 1] as f64))
                }
            },
            |ui, i, c| {
                if c == 0 {
                    hero_cell(ui, i, &s.players[i], icons)
                } else {
                    let j = c - 1;
                    let v = groups[i][j];
                    let (r, response) = ui.allocate_exact_size(
                        vec2(ui.available_width().max(1.), 19.),
                        egui::Sense::hover(),
                    );
                    let p = ui.painter_at(r);
                    let bar = egui::Rect::from_min_size(
                        r.min + vec2(1., 8.),
                        vec2((r.width() - 6.) * (v as f32 / max[j] as f32), 5.),
                    );
                    p.rect_filled(bar, 2., team_color(i).gamma_multiply(0.55));
                    p.text(
                        r.right_center() - vec2(1., 0.),
                        Align2::RIGHT_CENTER,
                        number_text(v),
                        egui::FontId::monospace(11.),
                        theme::PAPER,
                    );
                    response.on_hover_text(
                        s.advanced.objective_damage[i]
                            .iter()
                            .filter(|(n, _)| j == 5 || cat(n) == j)
                            .map(|(n, v)| format!("{}: {}", human_name(n), number_text(*v)))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                }
            },
        );
    });
}
pub(super) fn teamfights(
    ui: &mut Ui,
    s: &OfflineStats,
    icons: &mut dyn Icons,
    background: Option<&crate::review_map::MapBackground>,
) -> Option<f64> {
    section(
        ui,
        "Teamfights",
        "Nearby clusters of at least two deaths; fight events are bounded by this interval.",
    );
    let fights = &s.advanced.fights;
    if fights.is_empty() {
        ui.weak("No multi-hero fight clusters in replay");
        return None;
    }
    let id = ui.id().with("fight-index");
    let mut i = ui
        .data(|d| d.get_temp::<usize>(id))
        .unwrap_or(0)
        .min(fights.len() - 1);
    let mut seek = None;
    egui::ScrollArea::horizontal()
        .id_salt("fight-picker")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (j, f) in fights.iter().enumerate() {
                    let radiant = f.deaths[5..].iter().sum::<u32>();
                    let dire = f.deaths[..5].iter().sum::<u32>();
                    let (r, response) =
                        ui.allocate_exact_size(vec2(69., 35.), egui::Sense::click());
                    let p = ui.painter_at(r);
                    p.rect_stroke(
                        r,
                        4.,
                        Stroke::new(
                            if i == j { 1.5_f32 } else { 0.7_f32 },
                            if i == j { theme::GOLD } else { theme::EDGE },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        pos2(r.center().x, r.top() + 3.),
                        Align2::CENTER_TOP,
                        format!(
                            "{} {}",
                            crate::phosphor::glyph("timer"),
                            crate::clock_label(f.start)
                        ),
                        egui::FontId::proportional(11.),
                        theme::PAPER,
                    );
                    p.text(
                        pos2(r.center().x - 4., r.bottom() - 4.),
                        Align2::RIGHT_BOTTOM,
                        radiant.to_string(),
                        egui::FontId::monospace(12.),
                        RADIANT,
                    );
                    p.text(
                        pos2(r.center().x + 4., r.bottom() - 4.),
                        Align2::LEFT_BOTTOM,
                        dire.to_string(),
                        egui::FontId::monospace(12.),
                        DIRE,
                    );
                    p.text(
                        pos2(r.center().x, r.bottom() - 4.),
                        Align2::CENTER_BOTTOM,
                        ":",
                        egui::FontId::monospace(11.),
                        theme::PAPER,
                    );
                    let response = response.on_hover_text(format!(
                        "{} – {} · Radiant {radiant} kills / Dire {dire} kills",
                        crate::clock_label(f.start),
                        crate::clock_label(f.end)
                    ));
                    if response.clicked() {
                        i = j;
                        seek = Some(f.start);
                    }
                }
            })
        });
    ui.data_mut(|d| d.insert_temp(id, i));
    let f = &fights[i];
    ui.horizontal(|ui| {
        ui.label(format!(
            "{} – {}",
            crate::clock_label(f.start),
            crate::clock_label(f.end)
        ));
        let dead = [
            f.deaths[..5].iter().sum::<u32>(),
            f.deaths[5..].iter().sum::<u32>(),
        ];
        ui.colored_label(RADIANT, format!("Radiant {} kills", dead[1]));
        ui.colored_label(DIRE, format!("Dire {} kills", dead[0]));
    });
    let table = |ui: &mut Ui, icons: &mut dyn Icons| {
        stats_surface().inner_margin(5.).show(ui, |ui| {
            data_table(
                ui,
                "fight-stats",
                &[
                    "Hero",
                    "Deaths",
                    "Damage",
                    "Healing",
                    "Net change",
                    "XP change",
                    "Ability casts",
                    "Items",
                ],
                &[1.7, 0.65, 0.9, 0.85, 1., 0.9, 2.4, 2.4],
                790.,
                10,
                TableSort::new(2, true),
                |i, c| match c {
                    0 => hero_sort(s, i),
                    1 => sort_number(Some(f.deaths[i] as f64)),
                    2 => sort_number(Some(f.damage[i] as f64)),
                    3 => sort_number(Some(f.healing[i] as f64)),
                    4 => sort_number(f.gold[i].map(|v| v as f64)),
                    5 => sort_number(f.xp[i].map(|v| v as f64)),
                    6 => sort_number(Some(count_sum(&f.casts[i]) as f64)),
                    _ => sort_number(Some(count_sum(&f.items[i]) as f64)),
                },
                |ui, i, c| match c {
                    0 => hero_cell(ui, i, &s.players[i], icons),
                    1 => {
                        ui.monospace(f.deaths[i].to_string());
                    }
                    2 => {
                        ui.monospace(number_text(f.damage[i]));
                    }
                    3 => {
                        ui.monospace(number_text(f.healing[i]));
                    }
                    4 => {
                        ui.monospace(
                            f.gold[i]
                                .map(|n| format!("{n:+}"))
                                .unwrap_or_else(|| "–".into()),
                        );
                    }
                    5 => {
                        ui.monospace(
                            f.xp[i]
                                .map(|n| format!("{n:+}"))
                                .unwrap_or_else(|| "–".into()),
                        );
                    }
                    6 => counter_tiles(ui, &f.casts[i], 0, CastKind::Abilities, true, icons),
                    _ => counter_tiles(ui, &f.items[i], 0, CastKind::Items, true, icons),
                },
            );
        });
    };
    if ui.available_width() >= 1060. && f.positions.iter().any(Option::is_some) {
        let side = (page_height(ui) - 110.).clamp(145., 230.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(side, side + 20.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(RichText::new("Fight positions").strong());
                    let (r, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
                    let painter = ui.painter_at(r);
                    painter.rect_filled(r, 3., theme::INK);
                    let bounds = background
                        .map(|b| (b.min_x, b.max_x, b.min_y, b.max_y))
                        .unwrap_or((-10000., 10000., -10000., 10000.));
                    if let Some(bg) = background {
                        painter.image(
                            bg.texture,
                            r,
                            egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                            Color32::WHITE.gamma_multiply(0.75),
                        );
                    }
                    for i in 0..10 {
                        if let Some([x, y]) = f.positions[i] {
                            let p = pos2(
                                r.left()
                                    + r.width() * ((x - bounds.0) / (bounds.1 - bounds.0)) as f32,
                                r.bottom()
                                    - r.height() * ((y - bounds.2) / (bounds.3 - bounds.2)) as f32,
                            );
                            if !r.contains(p) {
                                continue;
                            }
                            let marker = egui::Rect::from_center_size(p, vec2(20., 20.));
                            painter.circle_filled(p, 12., team_color(i));
                            if let Some(t) = s.players[i]
                                .hero
                                .as_deref()
                                .and_then(|h| icons.get(ui.ctx(), "heroes", h))
                            {
                                crate::icons::paint_fitted(&painter, marker, &t, Color32::WHITE);
                            }
                            if f.deaths[i] > 0 {
                                painter.circle_stroke(p, 13., Stroke::new(2.0_f32, DIRE));
                            }
                            ui.interact(
                                marker,
                                ui.id().with(("fight-marker", i)),
                                egui::Sense::hover(),
                            )
                            .on_hover_text(format!(
                                "{} · {}",
                                s.players[i]
                                    .hero
                                    .as_deref()
                                    .map(human_name)
                                    .unwrap_or_default(),
                                if f.deaths[i] > 0 {
                                    "Death location"
                                } else {
                                    "Fight start"
                                }
                            ));
                        }
                    }
                    if background.is_none() {
                        ui.small("Coordinates only");
                    }
                },
            );
            ui.vertical(|ui| table(ui, icons));
        });
    } else {
        table(ui, icons);
    }
    seek
}

pub(super) fn advancement(ui: &mut Ui, s: &OfflineStats) -> Option<f64> {
    let mode = submode(
        ui,
        "progress-metric",
        &["Level & farm", "Damage & healing", "Gold & experience"],
    );
    let mut seek = None;
    half_panels(ui, |ui, left| {
        let (title, metric) = match (mode, left) {
            (0, true) => ("Level", 0),
            (0, false) => ("Last hits", 1),
            (1, true) => ("Hero damage", 2),
            (1, false) => ("Hero healing", 3),
            (_, true) => ("Total gold", 4),
            (_, false) => ("Total XP", 5),
        };
        let v = |p: &ProgressPlayer| match metric {
            0 => p.level,
            1 => p.lh,
            2 => Some(p.damage),
            3 => Some(p.healing),
            4 => p.gold,
            _ => p.xp,
        };
        ui.label(RichText::new(tr(ui, title)).strong());
        let data = &s.advanced.progress;
        let Some((start, end)) = data
            .first()
            .zip(data.last())
            .map(|(a, b)| (a.clock, b.clock))
            .filter(|(a, b)| b > a)
        else {
            return;
        };
        let max = data
            .iter()
            .flat_map(|p| p.players.iter().filter_map(v))
            .max()
            .unwrap_or(1)
            .max(1);
        let (r, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width().max(120.),
                (ui.available_height() - 18.)
                    .min(page_height(ui) - 145.)
                    .clamp(42., 380.),
            ),
            egui::Sense::click(),
        );
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 4., theme::INK);
        let plot = egui::Rect::from_min_max(r.min + vec2(38., 8.), r.max - vec2(20., 25.));
        let x = |t: f64| plot.left() + plot.width() * ((t - start) / (end - start)) as f32;
        let y = |v: u64| plot.bottom() - plot.height() * v as f32 / max as f32;
        for k in 0..=4 {
            let n = max * k / 4;
            let yy = y(n);
            painter.line_segment(
                [pos2(plot.left(), yy), pos2(plot.right(), yy)],
                Stroke::new(0.7_f32, theme::EDGE),
            );
            painter.text(
                pos2(plot.left() - 4., yy),
                Align2::RIGHT_CENTER,
                number_text(n),
                egui::FontId::proportional(10.),
                theme::PAPER,
            );
            let t = start + (end - start) * k as f64 / 4.;
            painter.text(
                pos2(x(t), plot.bottom() + 3.),
                Align2::CENTER_TOP,
                crate::clock_label(t),
                egui::FontId::proportional(10.),
                theme::PAPER,
            );
        }
        for i in 0..10 {
            let pts: Vec<_> = data
                .iter()
                .filter_map(|p| v(&p.players[i]).map(|n| pos2(x(p.clock), y(n))))
                .collect();
            if pts.len() > 1 {
                painter.add(egui::Shape::line(pts, Stroke::new(1.4_f32, COLORS[i])));
            }
        }
        if let Some(cursor) = response.hover_pos().filter(|p| plot.contains(*p)) {
            let clock =
                start + (end - start) * (cursor.x - plot.left()) as f64 / plot.width() as f64;
            let at = data
                .partition_point(|p| p.clock < clock)
                .min(data.len() - 1);
            let point = &data[at];
            painter.line_segment(
                [
                    pos2(x(point.clock), plot.top()),
                    pos2(x(point.clock), plot.bottom()),
                ],
                Stroke::new(1.0_f32, theme::GOLD),
            );
            let mut text = crate::clock_label(point.clock);
            for i in 0..10 {
                if let Some(n) = v(&point.players[i]) {
                    text.push_str(&format!(
                        "\n{}: {}",
                        s.players[i]
                            .hero
                            .as_deref()
                            .map(human_name)
                            .unwrap_or_default(),
                        number_text(n)
                    ));
                }
            }
            let galley =
                painter.layout_no_wrap(text, egui::FontId::proportional(11.), theme::PAPER);
            let size = galley.size() + vec2(14., 10.);
            let mut at = cursor + vec2(13., 10.);
            if at.x + size.x > r.right() {
                at.x = cursor.x - size.x - 13.;
            }
            if at.y + size.y > r.bottom() {
                at.y = cursor.y - size.y - 10.;
            }
            at.x = at.x.clamp(r.left(), (r.right() - size.x).max(r.left()));
            at.y = at.y.clamp(r.top(), (r.bottom() - size.y).max(r.top()));
            painter.rect_filled(
                egui::Rect::from_min_size(at, size),
                4.,
                Color32::from_rgb(35, 29, 27),
            );
            painter.galley(at + vec2(7., 5.), galley, theme::PAPER);
            if response.clicked() {
                seek = Some(point.clock);
            }
        }
    });
    seek
}
