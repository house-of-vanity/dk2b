use super::{clock_label, review_map::MapBackground};
use crate::activity::ActivityAnalytics;
use crate::i18n::tr;
use egui::{self, Color32, Pos2, Sense, Stroke, Ui, pos2, vec2};

fn zone_label(zone: &str) -> &'static str {
    match zone {
        "top" => "Top lane",
        "mid" => "Mid lane",
        "bot" => "Bottom lane",
        "unclassified" => "Other",
        _ => "Unknown location",
    }
}

pub fn show(
    ui: &mut Ui,
    data: &ActivityAnalytics,
    cursor: Option<f64>,
    seek: bool,
    background: Option<&MapBackground>,
    icons: &mut dyn crate::icons::Icons,
    catalog: &dyn crate::icons::Catalog,
) -> Option<f64> {
    // The map owns the complete right-hand dashboard column. Keep the
    // terrain square and place its compact legend and item timings below it.
    let seek_to = map(ui, data, cursor, seek, background);
    summaries(ui, data, cursor, seek, icons, catalog).or(seek_to)
}

fn map(
    ui: &mut Ui,
    data: &ActivityAnalytics,
    cursor: Option<f64>,
    seek: bool,
    background: Option<&MapBackground>,
) -> Option<f64> {
    let mut requested = None;
    if data.route.is_empty() {
        ui.weak(tr(ui, "No observed hero positions"));
    } else {
        let size = ui.available_width().max(1.);
        let (rect, response) = ui.allocate_exact_size(
            vec2(size, size),
            if seek { Sense::click() } else { Sense::hover() },
        );
        let plot = rect.shrink(3.);
        #[cfg(debug_assertions)]
        ui.data_mut(|d| d.insert_temp(egui::Id::new("activity-map-rect"), rect));
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 5., Color32::from_rgb(20, 28, 34));
        let bounds = background
            .and_then(|bg| Bounds::new(bg.min_x, bg.max_x, bg.min_y, bg.max_y))
            .unwrap_or(Bounds {
                min_x: -10000.,
                max_x: 10000.,
                min_y: -10000.,
                max_y: 10000.,
            });
        let uv = egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        if let Some(bg) = background {
            painter.image(bg.texture, plot, uv, Color32::from_gray(218));
        } else {
            for i in 1..4 {
                let f = i as f32 / 4.;
                let x = egui::lerp(plot.x_range(), f);
                let y = egui::lerp(plot.y_range(), f);
                let grid = Stroke::new(0.5_f32, Color32::from_gray(62));
                painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
                painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
            }
        }
        let project = |x: f64, y: f64| -> Pos2 {
            let (u, v) = bounds.project(x, y);
            pos2(
                plot.left() + u as f32 * plot.width(),
                plot.top() + v as f32 * plot.height(),
            )
        };
        // Dark, soft edge shading and a subtle bronze border; the terrain
        // and its projected positions retain identical square coordinates.
        painter.rect_stroke(
            rect.shrink(0.5),
            3.,
            Stroke::new(1_f32, Color32::from_rgb(112, 82, 59)),
            egui::StrokeKind::Inside,
        );
        let painter = painter.with_clip_rect(plot);
        let active = |clock: f64| cursor.is_none_or(|t| clock <= t);
        // Shade the terrain first, not the heat; edge lanes should stay visible.
        vignette(&painter, plot);
        if let Some(texture) = heat_texture(ui, data, cursor, bounds) {
            painter.image(texture.id(), plot, uv, Color32::WHITE);
        }
        // A fading three-minute movement trail above the heat, below pins.
        // Never join across deaths, missing observations, or large position jumps.
        draw_recent_trail(&painter, data, cursor, project);
        // Skull pins stay above the heat and use the same compact circular
        // silhouette as the current-position marker. A nearby death wins
        // the hit test even when many ordinary route samples overlap it.
        let mouse = response.hover_pos();
        let hovered_death = mouse.and_then(|mouse| {
            data.route
                .iter()
                .filter(|p| p.death && active(p.clock))
                .filter(|p| project(p.x, p.y).distance(mouse) < 12.)
                .min_by(|a, b| {
                    project(a.x, a.y)
                        .distance_sq(mouse)
                        .total_cmp(&project(b.x, b.y).distance_sq(mouse))
                })
        });
        if let Some(point) = data
            .route
            .iter()
            .rev()
            .find(|p| active(p.clock))
            .filter(|p| !p.death)
        {
            let at = project(point.x, point.y);
            painter.circle_filled(at, 5.2, Color32::from_black_alpha(230));
            painter.circle_stroke(
                at,
                4.2,
                Stroke::new(1.3_f32, Color32::from_rgb(152, 238, 255)),
            );
            painter.circle_filled(at, 1.8, Color32::from_rgb(152, 238, 255));
        }
        for point in data.route.iter().filter(|p| p.death && active(p.clock)) {
            let at = project(point.x, point.y);
            let hovered = hovered_death.is_some_and(|p| std::ptr::eq(p, point));
            let radius = if hovered { 9. } else { 6.7 };
            painter.circle_filled(at, radius + 1.5, Color32::from_black_alpha(230));
            painter.circle_filled(at, radius, Color32::from_rgb(99, 34, 40));
            painter.circle_stroke(
                at,
                radius,
                Stroke::new(
                    if hovered { 1.8_f32 } else { 1.2_f32 },
                    Color32::from_rgb(252, 145, 145),
                ),
            );
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                crate::phosphor::glyph("skull"),
                egui::FontId::proportional(if hovered { 15. } else { 11.5 }),
                Color32::from_rgb(255, 244, 225),
            );
        }
        if let Some(mouse) = mouse
            && let Some(point) = hovered_death.or_else(|| {
                data.route
                    .iter()
                    .filter(|p| active(p.clock))
                    .min_by(|a, b| {
                        project(a.x, a.y)
                            .distance_sq(mouse)
                            .total_cmp(&project(b.x, b.y).distance_sq(mouse))
                    })
            })
            && project(point.x, point.y).distance(mouse) < 12.
        {
            let death = if point.death {
                tr(ui, "Observed death position")
            } else {
                tr(ui, "Observed hero position")
            };
            if seek && response.clicked() {
                requested = Some(point.clock);
            }
            let mut hint = format!(
                "{} · {}\n({:.0}, {:.0})",
                clock_label(point.clock),
                death,
                point.x,
                point.y
            );
            if background.is_some() {
                let lane =
                    crate::lanes::calibrated_lane((point.x, point.y)).unwrap_or("unclassified");
                hint.push_str("\n");
                hint.push_str(tr(ui, zone_label(lane)));
            }
            response.clone().on_hover_text(hint);
        } else if let Some(bg) = background {
            response.on_hover_text(&bg.label);
        } else {
            response.on_hover_text(tr(
                ui,
                "World-coordinate schematic (+/- 10000, not game terrain)",
            ));
        }
    }

    if !data.presence.is_empty() {
        ui.horizontal(|ui| {
            for color in [
                heat_color(0.04),
                heat_color(0.18),
                heat_color(0.45),
                heat_color(1.),
            ] {
                let (r, _) = ui.allocate_exact_size(vec2(11., 8.), Sense::hover());
                ui.painter().rect_filled(r, 2., color);
            }
            ui.small(tr(ui, "Heat intensity (relative dwell)"))
                .on_hover_text(tr(
                    ui,
                    "Heat: observed position time through selected snapshot (15 s buckets)",
                ));
        });
    }
    if data.presence_truncated {
        ui.weak(tr(ui, "Earlier heat samples omitted (sample limit)"));
    }
    requested
}

const TRAIL_SECONDS: f64 = 180.;
fn recent_paths(data: &ActivityAnalytics, cursor: Option<f64>) -> (f64, Vec<Vec<(f64, f64, f64)>>) {
    let end = cursor
        .or_else(|| data.route.last().map(|p| p.clock))
        .unwrap_or(0.);
    let start = end - TRAIL_SECONDS;
    let mut paths: Vec<Vec<(f64, f64, f64)>> = Vec::new();
    let mut current: Vec<(f64, f64, f64)> = Vec::new();
    for p in data
        .route
        .iter()
        .filter(|p| p.clock >= start && p.clock <= end)
    {
        let linked = current.last().is_some_and(|&(t, x, y)| {
            let dt = p.clock - t;
            let dist = (p.x - x).hypot(p.y - y);
            p.connected
                && p.alive
                && !p.death
                && dt >= 0.
                && dt <= 15.
                && dist <= 1800.
                && dist <= 1200. * dt.max(0.5)
        });
        if !linked && !current.is_empty() {
            paths.push(std::mem::take(&mut current));
        }
        if p.alive && !p.death && p.x.is_finite() && p.y.is_finite() {
            current.push((p.clock, p.x, p.y));
        }
    }
    if !current.is_empty() {
        paths.push(current);
    }
    (end, paths)
}
fn draw_recent_trail(
    painter: &egui::Painter,
    data: &ActivityAnalytics,
    cursor: Option<f64>,
    project: impl Fn(f64, f64) -> Pos2,
) {
    let (end, paths) = recent_paths(data, cursor);
    for path in paths {
        let points: Vec<_> = path.iter().map(|&(t, x, y)| (t, project(x, y))).collect();
        if points.len() < 2 {
            continue;
        }
        // Smooth corners by blending neighboring observed samples only.
        // The last vertex remains the actual selected-position observation.
        let smooth: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(i, &(t, p))| {
                let p = if i > 0 && i + 1 < points.len() {
                    let a = points[i - 1].1;
                    let b = points[i + 1].1;
                    pos2(
                        p.x * 0.68 + (a.x + b.x) * 0.16,
                        p.y * 0.68 + (a.y + b.y) * 0.16,
                    )
                } else {
                    p
                };
                (t, p)
            })
            .collect();
        for pair in smooth.windows(2) {
            let t = pair[1].0;
            let a = pair[0].1;
            let b = pair[1].1;
            if a.distance(b) < 0.2 {
                continue;
            }
            let age = ((end - t) / TRAIL_SECONDS).clamp(0., 1.) as f32;
            let visible = (1. - age).powf(1.45);
            if visible < 0.015 {
                continue;
            }
            painter.line_segment(
                [a, b],
                Stroke::new(
                    4.0_f32,
                    Color32::from_rgba_unmultiplied(25, 8, 27, (150. * visible) as u8),
                ),
            );
            let color = Color32::from_rgba_unmultiplied(255, 154, 208, (235. * visible) as u8);
            painter.line_segment([a, b], Stroke::new(1.15 + 1.5 * visible, color));
            painter.circle_filled(b, (1.15 + 1.5 * visible) * 0.5, color);
        }
    }
}
#[cfg(test)]
#[test]
fn three_minute_trail_excludes_future_and_jumps() {
    let data: ActivityAnalytics = serde_json::from_value(serde_json::json!({"route":[
       {"clock":10.,"x":0.,"y":0.,"alive":true,"death":false,"connected":true},
       {"clock":100.,"x":0.,"y":0.,"alive":true,"death":false,"connected":true},
       {"clock":105.,"x":100.,"y":100.,"alive":true,"death":false,"connected":true},
       {"clock":110.,"x":8000.,"y":0.,"alive":true,"death":false,"connected":true},
       {"clock":115.,"x":8100.,"y":0.,"alive":true,"death":false,"connected":true},
       {"clock":301.,"x":0.,"y":0.,"alive":true,"death":false,"connected":true}
    ]}))
    .unwrap();
    let (_, paths) = recent_paths(&data, Some(200.));
    assert_eq!(
        paths.iter().map(|p| p.len()).collect::<Vec<_>>(),
        vec![2, 2]
    );
    assert!(
        paths
            .iter()
            .flatten()
            .all(|(t, _, _)| *t <= 200. && *t >= 20.)
    );
}

fn vignette(painter: &egui::Painter, rect: egui::Rect) {
    let inner = rect.shrink(rect.width().min(rect.height()) * 0.10);
    let mut mesh = egui::Mesh::default();
    for (r, color) in [
        (rect, Color32::from_black_alpha(95)),
        (inner, Color32::TRANSPARENT),
    ] {
        for pos in [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ] {
            mesh.colored_vertex(pos, color);
        }
    }
    for i in 0..4_u32 {
        let j = (i + 1) % 4;
        mesh.add_triangle(i, j, j + 4);
        mesh.add_triangle(i, j + 4, i + 4);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn known_zones(data: &ActivityAnalytics, cursor: Option<f64>) -> Vec<(&'static str, Color32, f64)> {
    let palette = [
        ("top", Color32::from_rgb(112, 196, 252)),
        ("mid", Color32::from_rgb(188, 153, 255)),
        ("bot", Color32::from_rgb(103, 218, 161)),
        ("unclassified", Color32::from_rgb(223, 179, 99)),
    ];
    let mut ranked = palette
        .into_iter()
        .filter_map(|(key, color)| {
            let seconds = if let Some(at) = cursor.filter(|_| !data.zone_history.is_empty())
                && data.zone_history.iter().any(|slice| slice.until > at)
            {
                data.zone_history
                    .iter()
                    .filter(|z| {
                        z.zone == key && z.until <= at && z.seconds.is_finite() && z.seconds > 0.
                    })
                    .map(|z| z.seconds)
                    .sum::<f64>()
            } else {
                data.zones
                    .iter()
                    .filter(|z| z.zone == key && z.seconds.is_finite() && z.seconds > 0.)
                    .map(|z| z.seconds)
                    .sum::<f64>()
            };
            (seconds > 0.).then_some((key, color, seconds))
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    ranked
}
fn lane_icon(p: &egui::Painter, r: egui::Rect, key: &str, color: Color32) {
    p.rect_stroke(
        r,
        2.,
        Stroke::new(0.7_f32, Color32::from_gray(110)),
        egui::StrokeKind::Inside,
    );
    let r = r.shrink(2.5);
    let stroke = Stroke::new(1.7_f32, color);
    match key {
        "top" => {
            p.line_segment([r.left_bottom(), r.left_top()], stroke);
            p.line_segment([r.left_top(), r.right_top()], stroke);
        }
        "mid" => {
            p.line_segment([r.left_bottom(), r.right_top()], stroke);
        }
        "bot" => {
            p.line_segment([r.left_bottom(), r.right_bottom()], stroke);
            p.line_segment([r.right_bottom(), r.right_top()], stroke);
        }
        _ => {
            p.circle_filled(r.center(), 2.3, color);
        }
    }
}

fn summaries(
    ui: &mut Ui,
    data: &ActivityAnalytics,
    cursor: Option<f64>,
    seek: bool,
    icons: &mut dyn crate::icons::Icons,
    catalog: &dyn crate::icons::Catalog,
) -> Option<f64> {
    let mut requested = None;
    ui.label(egui::RichText::new(tr(ui, "Observed alive time by location")).strong())
        .on_hover_text(tr(
            ui,
            if cursor.is_some() && !data.zone_history.is_empty() {
                "Location time through selected snapshot (15 s buckets)"
            } else {
                "Totals across recorded match"
            },
        ));
    let zones = known_zones(data, cursor);
    let total: f64 = zones.iter().map(|(_, _, seconds)| seconds).sum();
    if total <= 0. {
        ui.weak(tr(ui, "Insufficient continuous observations"));
    } else {
        let (bar, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 8.), Sense::hover());
        response.on_hover_text(tr(ui, "Known locations only"));
        let mut left = bar.left();
        for (_, color, seconds) in &zones {
            let right = left + bar.width() * (seconds / total) as f32;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(pos2(left, bar.top()), pos2(right, bar.bottom())),
                1.,
                *color,
            );
            left = right;
        }
        ui.horizontal_wrapped(|ui| {
            for (key, color, seconds) in zones {
                let fraction = 100. * seconds / total;
                let (r, response) = ui.allocate_exact_size(vec2(49., 17.), Sense::hover());
                let icon = egui::Rect::from_min_size(r.min + vec2(1., 2.), vec2(13., 13.));
                lane_icon(ui.painter(), icon, key, color);
                ui.painter().text(
                    r.left_center() + vec2(17., 0.),
                    egui::Align2::LEFT_CENTER,
                    format!("{fraction:.0}%"),
                    egui::FontId::proportional(11.),
                    color,
                );
                response.on_hover_text(format!(
                    "{}  {}  ({fraction:.1}%)
{}",
                    tr(ui, zone_label(key)),
                    clock_label(seconds),
                    tr(ui, "Known locations only")
                ));
            }
        });
    }
    ui.add_space(4.);
    ui.label(egui::RichText::new(tr(ui, "Item appearance")).strong())
        .on_hover_text(tr(
            ui,
            "Not confirmed purchase times; starting inventory excluded",
        ));
    if data.items.is_empty() {
        ui.weak(tr(ui, "No new durable items observed"));
    } else {
        let groups = item_intervals(&data.items);
        let max_rows = ((ui.available_height() - 3.) / 27.).floor().clamp(1., 6.) as usize;
        let shown = if groups.len() > max_rows {
            max_rows.saturating_sub(1)
        } else {
            groups.len()
        };
        for (interval, items) in groups.iter().take(shown) {
            let width = ui.available_width();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let (label, _) = ui.allocate_exact_size(vec2(48., 24.), Sense::hover());
                ui.painter().text(
                    label.left_center(),
                    egui::Align2::LEFT_CENTER,
                    interval_label(*interval, items),
                    egui::FontId::monospace(11.),
                    Color32::from_rgb(233, 190, 129),
                );
                let capacity = ((width - 51.) / 34.).floor().max(1.) as usize;
                let count = if items.len() > capacity {
                    capacity.saturating_sub(1)
                } else {
                    items.len()
                };
                for item in items.iter().take(count) {
                    if timing_icon(ui, item, seek, icons, catalog) {
                        requested = Some(item.clock);
                    }
                }
                if count < items.len() {
                    ui.menu_button(format!("+{}", items.len() - count), |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(240.)
                            .show(ui, |ui| {
                                for item in items.iter().skip(count) {
                                    if super::timeline_analytics::item_menu_row(
                                        ui, item, icons, catalog,
                                    )
                                    .clicked()
                                        && seek
                                    {
                                        requested = Some(item.clock);
                                        ui.close();
                                    }
                                }
                            });
                    });
                }
            });
        }
        if shown < groups.len() {
            ui.menu_button(format!("+{} · 10 min", groups.len() - shown), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(260.)
                    .show(ui, |ui| {
                        for (interval, items) in groups.iter().skip(shown) {
                            ui.strong(interval_label(*interval, items));
                            for item in items {
                                if super::timeline_analytics::item_menu_row(
                                    ui, item, icons, catalog,
                                )
                                .clicked()
                                    && seek
                                {
                                    requested = Some(item.clock);
                                    ui.close();
                                }
                            }
                        }
                    });
            });
        }
    }
    requested
}

fn item_intervals(
    items: &[crate::activity::ItemMoment],
) -> Vec<(i64, Vec<&crate::activity::ItemMoment>)> {
    let mut groups = std::collections::BTreeMap::<i64, Vec<_>>::new();
    for item in items.iter().filter(|item| item.clock.is_finite()) {
        let interval = (item.clock / 600.).floor().max(0.) as i64;
        groups.entry(interval).or_default().push(item);
    }
    groups
        .into_iter()
        .map(|(interval, mut items)| {
            items.sort_by(|a, b| a.clock.total_cmp(&b.clock));
            (interval, items)
        })
        .collect()
}
fn interval_label(interval: i64, items: &[&crate::activity::ItemMoment]) -> String {
    let first_minute = if interval == 0 {
        items
            .first()
            .map_or(0, |item| (item.clock / 60.).floor().min(0.) as i64)
    } else {
        interval.saturating_mul(10)
    };
    format!(
        "{}–{}",
        first_minute,
        interval.saturating_add(1).saturating_mul(10)
    )
}
fn timing_icon(
    ui: &mut Ui,
    item: &crate::activity::ItemMoment,
    seek: bool,
    icons: &mut dyn crate::icons::Icons,
    catalog: &dyn crate::icons::Catalog,
) -> bool {
    let name = item.item.trim_start_matches("item_");
    let (r, response) = ui.allocate_exact_size(
        vec2(31., 24.),
        if seek { Sense::click() } else { Sense::hover() },
    );
    let painter = ui.painter_at(r);
    if let Some(texture) = icons.get(ui.ctx(), "items", name) {
        crate::icons::paint_fitted(&painter, r, &texture, Color32::WHITE);
    } else {
        let initials = name
            .split('_')
            .filter_map(|p| p.chars().next())
            .take(3)
            .collect::<String>()
            .to_uppercase();
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            initials,
            egui::FontId::proportional(11.),
            ui.visuals().text_color(),
        );
    }
    catalog.attach_tooltip(
        &response,
        r,
        "items",
        name,
        Some((
            format!(
                "{}  {}",
                clock_label(item.clock),
                tr(ui, "First observed in inventory")
            ),
            ui.visuals().weak_text_color(),
        )),
    );
    seek && response.clicked()
}

const HEAT_SIZE: usize = 192;
const HEAT_RADIUS: i32 = 12;
const HEAT_SIGMA: f32 = 4.3;

#[derive(Clone, Copy)]
struct Bounds {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}
impl Bounds {
    fn new(min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Option<Self> {
        ([min_x, max_x, min_y, max_y].into_iter().all(f64::is_finite)
            && min_x < max_x
            && min_y < max_y)
            .then_some(Self {
                min_x,
                max_x,
                min_y,
                max_y,
            })
    }
    fn project(self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.min_x) / (self.max_x - self.min_x),
            (self.max_y - y) / (self.max_y - self.min_y),
        )
    }
}

#[derive(Clone)]
struct CachedHeat {
    key: u64,
    texture: egui::TextureHandle,
}

fn heat_texture(
    ui: &Ui,
    data: &ActivityAnalytics,
    cursor: Option<f64>,
    bounds: Bounds,
) -> Option<egui::TextureHandle> {
    use std::hash::{Hash, Hasher};
    let id = ui.id().with("activity_heat_texture");
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for v in [bounds.min_x, bounds.max_x, bounds.min_y, bounds.max_y] {
        v.to_bits().hash(&mut hash);
    }
    let mut has_data = false;
    for p in data
        .presence
        .iter()
        .filter(|p| cursor.is_none_or(|t| p.until <= t))
    {
        p.x.hash(&mut hash);
        p.y.hash(&mut hash);
        p.seconds.to_bits().hash(&mut hash);
        has_data |= p.seconds > 0.;
    }
    if !has_data {
        return None;
    }
    // The key changes when either the set of completed time buckets or
    // their observed weights changes; a stationary cursor and unchanged
    // capture never rerasterize on each rendered frame.
    let key = hash.finish();
    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedHeat>(id))
        && cached.key == key
    {
        return Some(cached.texture);
    }
    let image = raster(data, cursor, bounds);
    let texture =
        ui.ctx()
            .load_texture("activity_heat_density", image, egui::TextureOptions::LINEAR);
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            CachedHeat {
                key,
                texture: texture.clone(),
            },
        )
    });
    Some(texture)
}

fn heat_color(t: f32) -> Color32 {
    if !t.is_finite() || t <= 0.005 {
        return Color32::TRANSPARENT;
    }
    let t = t.clamp(0., 1.);
    // The terrain is mostly green, muted tan and charcoal. Use a distinct
    // electric blue/violet -> magenta -> luminous cream ramp. Gamma-expand
    // the lower densities so short lane visits do not vanish under a hotspot.
    let strength = t.powf(0.42);
    let (a, b, f) = if strength < 0.56 {
        ([79., 139., 255.], [221., 64., 252.], strength / 0.56)
    } else {
        (
            [221., 64., 252.],
            [255., 240., 184.],
            (strength - 0.56) / 0.44,
        )
    };
    let rgb = std::array::from_fn::<_, 3, _>(|i| (a[i] + (b[i] - a[i]) * f) as u8);
    let opacity = (t.powf(0.30) * 230.) as u8;
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], opacity)
}
fn raster(data: &ActivityAnalytics, cursor: Option<f64>, bounds: Bounds) -> egui::ColorImage {
    let mut seed = vec![0_f32; HEAT_SIZE * HEAT_SIZE];
    let step = crate::activity::CELL_SIZE;
    for cell in data
        .presence
        .iter()
        .filter(|p| cursor.is_none_or(|t| p.until <= t))
    {
        if !cell.seconds.is_finite() || cell.seconds <= 0. {
            continue;
        }
        let (u, v) = bounds.project((cell.x as f64 + 0.5) * step, (cell.y as f64 + 0.5) * step);
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            continue;
        }
        let x = u * (HEAT_SIZE - 1) as f64;
        let y = v * (HEAT_SIZE - 1) as f64;
        // Bilinear splat to eliminate raster snapping, while retaining the
        // measured cell's location rather than drawing a path through gaps.
        for iy in [y.floor() as usize, y.ceil() as usize] {
            for ix in [x.floor() as usize, x.ceil() as usize] {
                let wx = (1. - (x - ix as f64).abs()) as f32;
                let wy = (1. - (y - iy as f64).abs()) as f32;
                let dx = if x.fract() == 0. { 0.5 } else { 1. };
                let dy = if y.fract() == 0. { 0.5 } else { 1. };
                seed[iy * HEAT_SIZE + ix] += (cell.seconds.min(1e6) as f32) * wx * wy * dx * dy;
            }
        }
    }
    let kernel: Vec<f32> = (-HEAT_RADIUS..=HEAT_RADIUS)
        .map(|d| (-0.5 * (d as f32 / HEAT_SIGMA).powi(2)).exp())
        .collect();
    let blur = |src: &[f32], vertical: bool| {
        let mut out = vec![0_f32; src.len()];
        for y in 0..HEAT_SIZE as i32 {
            for x in 0..HEAT_SIZE as i32 {
                let mut sum = 0.;
                for d in -HEAT_RADIUS..=HEAT_RADIUS {
                    let (sx, sy) = if vertical { (x, y + d) } else { (x + d, y) };
                    if sx >= 0 && sy >= 0 && sx < HEAT_SIZE as i32 && sy < HEAT_SIZE as i32 {
                        sum += src[sy as usize * HEAT_SIZE + sx as usize]
                            * kernel[(d + HEAT_RADIUS) as usize];
                    }
                }
                out[y as usize * HEAT_SIZE + x as usize] = sum;
            }
        }
        out
    };
    let blurred = blur(&blur(&seed, false), true);
    // Preserve a useful absolute floor: a single brief sighting stays green
    // rather than appearing as a maximum red hot spot.
    let peak = blurred.iter().copied().fold(12., f32::max);
    egui::ColorImage::new(
        [HEAT_SIZE, HEAT_SIZE],
        blurred.into_iter().map(|v| heat_color(v / peak)).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::PresenceCell;
    #[test]
    fn item_intervals_are_chronological_and_keep_boundary_items() {
        use crate::activity::ItemMoment;
        let items: Vec<_> = [650., -12., 599.9, 600., 1200., 10.]
            .into_iter()
            .map(|clock| ItemMoment {
                clock,
                item: "item_blink".into(),
            })
            .collect();
        let groups = item_intervals(&items);
        assert_eq!(interval_label(groups[0].0, &groups[0].1), "-1–10");
        assert_eq!(
            groups.iter().map(|(bucket, _)| *bucket).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(
            groups[0].1.iter().map(|i| i.clock).collect::<Vec<_>>(),
            vec![-12., 10., 599.9]
        );
        assert_eq!(
            groups[1].1.iter().map(|i| i.clock).collect::<Vec<_>>(),
            vec![600., 650.]
        );
    }
    #[test]
    fn heat_palette_is_distinct_from_green_terrain_even_at_low_density() {
        let low = heat_color(0.1);
        assert!(low.a() > 100);
        assert!(low.b() > low.g());
        let mid = heat_color(0.4);
        assert!(mid.r() > mid.g() && mid.b() > mid.g());
        let peak = heat_color(1.);
        assert!(peak.a() > 220 && peak.r() > peak.b());
        assert_eq!(heat_color(0.), Color32::TRANSPARENT);
    }

    #[test]
    fn gaussian_density_fades_and_respects_cursor_and_world_bounds() {
        let bounds = Bounds::new(-5000., 5000., -5000., 5000.).unwrap();
        let data = ActivityAnalytics {
            presence: vec![
                PresenceCell {
                    x: 0,
                    y: 0,
                    until: 5.,
                    seconds: 60.,
                },
                PresenceCell {
                    x: -8,
                    y: -8,
                    until: 15.,
                    seconds: 400.,
                },
                PresenceCell {
                    x: 99,
                    y: 0,
                    until: 1.,
                    seconds: 1000.,
                },
            ],
            ..Default::default()
        };
        let image = raster(&data, Some(5.), bounds);
        let (u, v) = bounds.project(250., 250.);
        let x = (u * (HEAT_SIZE - 1) as f64).round() as usize;
        let y = (v * (HEAT_SIZE - 1) as f64).round() as usize;
        let at = |x, y| image.pixels[y * HEAT_SIZE + x];
        assert!(at(x, y).a() > at(x + 5, y).a());
        assert!(at(x + 5, y).a() > at(x + 10, y).a());
        assert_eq!(at(x + 20, y), Color32::TRANSPARENT);
        assert_eq!(at(1, 1), Color32::TRANSPARENT);
        assert!(at(x, y).r() > at(x, y).g());
        let later = raster(&data, Some(15.), bounds);
        assert!(
            later.pixels.iter().filter(|c| c.a() > 0).count()
                > image.pixels.iter().filter(|c| c.a() > 0).count()
        );
    }
}

#[cfg(test)]
#[test]
fn zone_legend_matches_the_heat_cursor_without_future_samples() {
    let data: ActivityAnalytics = serde_json::from_value(serde_json::json!({
        "zones":[{"zone":"top","seconds":15.},{"zone":"bot","seconds":45.}],
        "zone_history":[{"zone":"top","seconds":15.,"until":15.},
                        {"zone":"bot","seconds":45.,"until":60.}]}))
    .unwrap();
    let now = known_zones(&data, Some(20.));
    assert_eq!(now.iter().map(|z| z.0).collect::<Vec<_>>(), vec!["top"]);
    assert_eq!(now[0].2, 15.);
    assert_eq!(known_zones(&data, None)[0].0, "bot");
    assert!(known_zones(&data, Some(1.)).is_empty());
}

#[cfg(test)]
#[test]
fn zone_legend_ignores_unknown_and_ranks_known_locations() {
    let data: ActivityAnalytics = serde_json::from_value(serde_json::json!({"zones":[
        {"zone":"top","seconds":15.},{"zone":"unknown","seconds":900.},
        {"zone":"mid","seconds":45.},{"zone":"unclassified","seconds":30.}
    ]}))
    .unwrap();
    let zones = known_zones(&data, None);
    assert_eq!(
        zones.iter().map(|z| z.0).collect::<Vec<_>>(),
        vec!["mid", "unclassified", "top"]
    );
    assert_eq!(zones.iter().map(|z| z.2).sum::<f64>(), 90.);
}

#[cfg(test)]
#[test]
fn death_skull_is_visible_at_cursor_and_wins_over_nearby_position_samples() {
    let data: ActivityAnalytics = serde_json::from_value(serde_json::json!({"route":[
        {"clock":10.,"x":0.,"y":0.,"alive":false,"death":true,"connected":true},
        {"clock":11.,"x":0.,"y":0.,"alive":true,"death":false,"connected":true},
        {"clock":20.,"x":1000.,"y":1000.,"alive":false,"death":true,"connected":true}
    ]}))
    .unwrap();
    let ctx = egui::Context::default();
    let mut fonts = egui::FontDefinitions::default();
    crate::phosphor::install(&mut fonts);
    ctx.set_fonts(fonts);
    let draw = |events| {
        let mut requested = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(240., 280.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    requested = map(ui, &data, Some(15.), true, None);
                });
            },
        );
        (requested, output)
    };
    draw(vec![]);
    let (_, output) = draw(vec![]);
    assert_eq!(output.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text==crate::phosphor::glyph("skull"))).count(),1);
    let center = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("activity-map-rect")))
        .unwrap()
        .center();
    draw(vec![egui::Event::PointerMoved(center)]);
    for pressed in [true, false] {
        let (seek, _) = draw(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
        if !pressed {
            assert_eq!(seek, Some(10.));
        }
    }
}
