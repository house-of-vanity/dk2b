use crate::{i18n::tr, model::GraphSample};
use egui::{self, Color32, RichText, Stroke, Ui, pos2, vec2};
const RADIANT: Color32 = Color32::from_rgb(116, 213, 143);
const DIRE: Color32 = Color32::from_rgb(232, 108, 102);
type Metric = fn(&GraphSample) -> Option<f64>;
type Teams = fn(&GraphSample) -> (Option<f64>, Option<f64>);
fn lead_color(v: f64) -> Color32 {
    if v >= 0. { RADIANT } else { DIRE }
}
fn signed_segment(p: &egui::Painter, a: egui::Pos2, av: f64, b: egui::Pos2, bv: f64, zero: f32) {
    let draw = |a: egui::Pos2, b: egui::Pos2, color: Color32| {
        p.add(egui::Shape::convex_polygon(
            vec![pos2(a.x, zero), a, b, pos2(b.x, zero)],
            color.gamma_multiply(0.46),
            Stroke::NONE,
        ));
        p.line_segment([a, b], Stroke::new(2.0_f32, color));
    };
    if (av < 0. && bv > 0.) || (av > 0. && bv < 0.) {
        let t = (av.abs() / (av.abs() + bv.abs())) as f32;
        let cross = pos2(a.x + (b.x - a.x) * t, zero);
        draw(a, cross, lead_color(av));
        draw(cross, b, lead_color(bv));
    } else {
        draw(a, b, lead_color(if av == 0. { bv } else { av }));
    }
}
/// A linear, zero-inclusive domain based on both observed extremes, not
/// the larger absolute extreme mirrored into an unused half of the plot.
fn lead_domain(min: f64, max: f64) -> (f64, f64) {
    let lo = min.min(0.);
    let hi = max.max(0.);
    let span = hi - lo;
    if span == 0. {
        return (-1., 1.);
    }
    let padding = (span * 0.045).max(0.5);
    (
        if lo < 0. { lo - padding } else { 0. },
        if hi > 0. { hi + padding } else { 0. },
    )
}

/// Whole-number 1/2/5 grid increments, with no dense or fractional kill ticks.
fn lead_tick_step(span: f64, height: f32) -> f64 {
    let target = (height / 12.).floor().clamp(2., 5.) as f64;
    let wanted = (span / target * 0.75).max(1.);
    let magnitude = 10_f64.powf(wanted.log10().floor());
    [1., 2., 5., 10.]
        .into_iter()
        .map(|n| n * magnitude)
        .find(|n| *n >= wanted)
        .unwrap_or(10. * magnitude)
}

fn lead_tick_label(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    if value.abs() >= 1000. {
        let v = value / 1000.;
        if v.fract() == 0. {
            format!("{v:+.0}k")
        } else {
            format!("{v:+.1}k")
        }
    } else {
        format!("{value:+.0}")
    }
}

fn plot_rect(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(rect.min + vec2(36., 20.), rect.max - vec2(6., 13.))
}
fn axis_tick_label(value: f64, signed: bool) -> String {
    let label = lead_tick_label(value);
    if signed {
        label
    } else {
        label.trim_start_matches('+').to_owned()
    }
}

fn chart(
    ui: &mut Ui,
    points: &[GraphSample],
    cursor: Option<f64>,
    seek: bool,
    title: &str,
    color: Color32,
    get: Metric,
    teams: Option<Teams>,
    height: f32,
) -> Option<f64> {
    let first = points.first()?.clock;
    let last = points.last()?.clock;
    let (min, max) = points
        .iter()
        .filter_map(get)
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(v), b.max(v))
        });
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), height),
        if seek {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );

    let p = ui.painter_at(r);
    p.rect_filled(r, 3., Color32::from_rgb(33, 28, 28));
    let selected = if let Some(t) = cursor {
        points.iter().rev().find(|p| p.clock <= t)
    } else {
        points.last()
    };
    let value = selected.and_then(get);
    let label = value
        .map(|v| {
            if teams.is_some() {
                format!("{v:+.0}")
            } else {
                format!("{v:.0}")
            }
        })
        .unwrap_or_else(|| "\u{2014}".into());
    p.text(
        r.left_top() + vec2(6., 4.),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    p.text(
        r.right_top() + vec2(-6., 4.),
        egui::Align2::RIGHT_TOP,
        label,
        egui::FontId::monospace(13.),
        if teams.is_some() {
            value.map(lead_color).unwrap_or(Color32::GRAY)
        } else {
            color
        },
    );
    // Keep titles and the time ruler compact so the data gets most of the height.
    let plot = plot_rect(r);
    #[cfg(any(test, debug_assertions, feature = "test-probes"))]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("graph-test-rect"), plot));
    if min.is_finite() {
        let (lo, hi) = if teams.is_some() {
            lead_domain(min, max)
        } else {
            (min.min(0.), max.max(min.min(0.) + 1.).max(0.))
        };
        let x = |t: f64| plot.left() + ((t - first) / (last - first).max(1.)) as f32 * plot.width();
        let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
        let zero = y(0.);
        let step = lead_tick_step(hi - lo, plot.height());
        let mut tick = (lo / step).ceil() * step;
        let mut last_tick_y: Option<f32> = None;
        // Every chart reserves the same axis width. Ordinary metrics have unsigned
        // numeric labels, signed team lead graphs retain their +/- labels.
        for _ in 0..24 {
            if !tick.is_finite() || tick > hi {
                break;
            }
            let at = y(tick);
            if tick != 0.
                && (at - zero).abs() >= 10.
                && last_tick_y.is_none_or(|last| (last - at).abs() >= 10.)
            {
                p.hline(
                    plot.x_range(),
                    at,
                    Stroke::new(0.7_f32, Color32::from_gray(60)),
                );
                p.text(
                    pos2(plot.left() - 4., at),
                    egui::Align2::RIGHT_CENTER,
                    axis_tick_label(tick, teams.is_some()),
                    egui::FontId::monospace(9.),
                    Color32::from_gray(166),
                );
                last_tick_y = Some(at);
            }
            tick += step;
        }
        let mut previous = None;
        for sample in points {
            if let Some(value) = get(sample).filter(|v| v.is_finite()) {
                let pos = pos2(x(sample.clock), y(value));
                if let Some((prev, old)) = previous {
                    if teams.is_some() {
                        signed_segment(&p, prev, old, pos, value, y(0.));
                    } else {
                        p.line_segment([prev, pos], Stroke::new(1.8_f32, color));
                    }
                } else {
                    p.circle_filled(
                        pos,
                        2.,
                        if teams.is_some() {
                            lead_color(value)
                        } else {
                            color
                        },
                    );
                }
                previous = Some((pos, value));
            } else {
                previous = None;
            }
        }
        {
            // Same zero tick and ruler on signed and ordinary graphs; the
            // baseline is drawn after the lead fill so it stays visible.
            p.hline(
                plot.x_range(),
                y(0.),
                Stroke::new(
                    if teams.is_some() { 1.1_f32 } else { 0.7_f32 },
                    Color32::from_gray(if teams.is_some() { 148 } else { 88 }),
                ),
            );
            p.text(
                pos2(plot.left() - 4., y(0.)),
                egui::Align2::RIGHT_CENTER,
                "0",
                egui::FontId::monospace(9.),
                Color32::from_gray(192),
            );
        }
        if let Some(clock) = cursor {
            p.vline(
                x(clock.clamp(first, last)),
                plot.y_range(),
                Stroke::new(1_f32, Color32::WHITE),
            );
        }
        if let Some(pos) = response.hover_pos().filter(|v| plot.contains(*v)) {
            let time = first + f64::from((pos.x - plot.left()) / plot.width()) * (last - first);
            // Immediate hover ruler: the white line remains the selected
            // snapshot, the gold line follows the mouse without seeking.
            p.vline(
                pos.x,
                plot.y_range(),
                Stroke::new(1.0_f32, Color32::from_rgb(233, 190, 129)),
            );
            let timestamp = super::clock_label(time);
            let font = egui::FontId::monospace(10.);
            let galley = p.layout_no_wrap(timestamp, font, Color32::WHITE);
            let left = (pos.x - galley.size().x * 0.5).clamp(
                plot.left(),
                (plot.right() - galley.size().x - 6.).max(plot.left()),
            );
            let badge = egui::Rect::from_min_size(
                egui::pos2(left, plot.top()),
                galley.size() + vec2(6., 2.),
            );
            p.rect_filled(badge, 2., Color32::from_rgb(90, 65, 41));
            p.galley(badge.min + vec2(3., 1.), galley, Color32::WHITE);
            let nearest = points
                .iter()
                .min_by(|a, b| (a.clock - time).abs().total_cmp(&(b.clock - time).abs()))
                .unwrap();
            if let Some(v) = get(nearest).filter(|v| v.is_finite()) {
                p.circle_filled(pos2(x(nearest.clock), y(v)), 3., Color32::WHITE);
                let tooltip = if let Some(teams) = teams {
                    let (radiant, dire) = teams(nearest);
                    let fmt = |x: Option<f64>| {
                        x.map(|n| format!("{n:.0}"))
                            .unwrap_or_else(|| "\u{2014}".into())
                    };
                    format!(
                        "{} · {v:+.0}\nRadiant {} : Dire {}",
                        super::clock_label(nearest.clock),
                        fmt(radiant),
                        fmt(dire)
                    )
                } else {
                    format!("{} · {v:.0}", super::clock_label(nearest.clock))
                };
                response.clone().on_hover_text(tooltip);
            }
            if seek && response.clicked() {
                return Some(time.clamp(first, last));
            }
        }
    } else {
        if teams.is_some() {
            let y = plot.center().y;
            let mut x = plot.left();
            while x < plot.right() {
                p.line_segment(
                    [pos2(x, y), pos2((x + 4.).min(plot.right()), y)],
                    Stroke::new(1_f32, Color32::from_gray(100)),
                );
                x += 8.;
            }
        }
        p.text(
            plot.center() - vec2(0., 10.),
            egui::Align2::CENTER_CENTER,
            tr(ui, "No data"),
            egui::FontId::proportional(11.),
            Color32::GRAY,
        );
    }
    // Compact ruler in positive game time only. Pregame is still plotted but
    // never repeats an arbitrary negative starting timestamp in each chart.
    let span = (last - first).max(1.);
    let target_ticks = (plot.width() / 46.).floor().clamp(2., 5.) as f64;
    let wanted = span / target_ticks;
    let step = [30., 60., 120., 300., 600., 900., 1800., 3600.]
        .into_iter()
        .find(|step| *step >= wanted)
        .unwrap_or(3600.);
    let mut time = (first.max(0.) / step).ceil() * step;
    while time <= last && time.is_finite() {
        let x = plot.left() + ((time - first) / span) as f32 * plot.width();
        p.line_segment(
            [pos2(x, plot.bottom()), pos2(x, plot.bottom() + 3.)],
            Stroke::new(1_f32, Color32::from_gray(100)),
        );
        p.text(
            pos2(
                x.clamp(
                    plot.left() + 12.,
                    (plot.right() - 12.).max(plot.left() + 12.),
                ),
                r.bottom() - 2.,
            ),
            egui::Align2::CENTER_BOTTOM,
            super::clock_label(time),
            egui::FontId::monospace(9.),
            Color32::GRAY,
        );
        time += step;
    }
    None
}
pub fn show(ui: &mut Ui, points: &[GraphSample], cursor: Option<f64>, seek: bool) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    ui.label(RichText::new(tr(ui, "Match graphs")).strong());
    let team_gold = points.iter().any(|p| p.team_gold_lead.is_some());
    let economic: (&str, Color32, Metric, Option<Teams>) = if team_gold {
        (
            "Team gold lead",
            Color32::from_rgb(238, 193, 110),
            |p| p.team_gold_lead,
            Some(|p| (p.radiant_net_worth, p.dire_net_worth)),
        )
    } else {
        ("XPM", Color32::from_rgb(184, 152, 239), |p| p.xpm, None)
    };
    let specs: [(&str, Color32, Metric, Option<Teams>); 4] = [
        ("GPM", Color32::from_rgb(133, 222, 168), |p| p.gpm, None),
        ("GOLD", Color32::from_rgb(238, 193, 110), |p| p.gold, None),
        economic,
        (
            "Team kill lead",
            Color32::from_rgb(132, 181, 235),
            |p| p.kill_lead,
            Some(|p| (p.radiant_kills, p.dire_kills)),
        ),
    ];
    let cols = if ui.available_width() >= 350. { 2 } else { 1 };
    let rows = specs.len().div_ceil(cols);
    let height = ((ui.available_height() - ui.spacing().item_spacing.y * rows as f32 - 3.)
        / rows as f32)
        .clamp(64., 110.);
    let mut target = None;
    for group in specs.chunks(cols) {
        ui.columns(cols, |columns| {
            for (i, (key, color, get, teams)) in group.iter().enumerate() {
                let ui = &mut columns[i];
                let title = tr(ui, key);
                if let Some(time) = chart(
                    ui, points, cursor, seek, title, *color, *get, *teams, height,
                ) {
                    target = Some(time);
                }
            }
        });
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_lead_domain_uses_actual_extremes_without_mirroring() {
        for (min, max) in [(0., 32.), (-2., 32.), (-32., 0.), (-32., 2.)] {
            let (lo, hi) = lead_domain(min, max);
            assert!(lo <= min.min(0.) && hi >= max.max(0.));
            // An advantage of 32 uses nearly all the plot, not half.
            assert!(32. / (hi - lo) >= 0.8);
            assert!(5. / (hi - lo) > 0.12);
        }
        assert_eq!(lead_domain(0., 0.), (-1., 1.));
        let (lo, hi) = lead_domain(-12., 12.);
        assert_eq!(lo, -hi);
        assert_eq!(lead_tick_step(34., 48.), 10.);
    }

    #[test]
    fn unsigned_and_signed_metrics_share_plot_gutter_and_have_labels() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(250., 78.));
        let plot = plot_rect(rect);
        assert_eq!(plot.left(), 36.);
        assert_eq!(plot.right(), 244.);
        assert_eq!(axis_tick_label(1500., false), "1.5k");
        assert_eq!(axis_tick_label(1500., true), "+1.5k");
        assert_eq!(axis_tick_label(500., false), "500");
    }
    #[test]
    fn signed_lead_chart_has_readable_ticks_and_real_vertical_separation() {
        let ctx = egui::Context::default();
        let points: Vec<_> = [0., -2., 10., 15., 32.]
            .into_iter()
            .enumerate()
            .map(|(i, v)| GraphSample {
                clock: i as f64 * 60.,
                kill_lead: Some(v),
                ..Default::default()
            })
            .collect();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(300., 200.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = chart(
                        ui,
                        &points,
                        None,
                        true,
                        "Team kill lead",
                        RADIANT,
                        |p| p.kill_lead,
                        Some(|p| (p.radiant_kills, p.dire_kills)),
                        100.,
                    );
                });
            },
        );
        for label in ["0", "+10", "+20", "+30", "+32"] {
            assert!(
                output.shapes.iter().any(|s| {
                    matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == label)
                }),
                "missing tick/header {label}"
            );
        }
        let segments: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.color == RADIANT => {
                    Some(*points)
                }
                _ => None,
            })
            .collect();
        assert!(segments.iter().any(|p| (p[0].y - p[1].y).abs() >= 8.));
        let min_y = segments
            .iter()
            .flatten()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        let max_y = segments
            .iter()
            .flatten()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(max_y - min_y > 54., "{min_y}..{max_y}");
    }

    #[test]
    fn signed_lead_crossing_draws_both_teams_without_a_false_bridge() {
        let ctx = egui::Context::default();
        let out = ctx.run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            signed_segment(&painter, pos2(0., 2.), 4., pos2(100., 18.), -4., 10.);
        });
        let fills: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Path(p) => Some(p.fill),
                _ => None,
            })
            .collect();
        assert!(fills.contains(&RADIANT.gamma_multiply(0.46)));
        assert!(fills.contains(&DIRE.gamma_multiply(0.46)));
    }
    #[test]
    fn archive_graph_click_seeks_and_live_hover_does_not() {
        let ctx = egui::Context::default();
        let points = [
            GraphSample {
                clock: 0.,
                gpm: Some(100.),
                ..Default::default()
            },
            GraphSample {
                clock: 100.,
                gpm: Some(300.),
                ..Default::default()
            },
        ];
        let draw = |events: Vec<egui::Event>, seek: bool| {
            let mut result = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(500., 250.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        result = chart(
                            ui,
                            &points,
                            Some(20.),
                            seek,
                            "GPM",
                            Color32::LIGHT_GREEN,
                            |p| p.gpm,
                            None,
                            75.,
                        );
                    });
                },
            );
            (result, output)
        };
        for seek in [false, true] {
            draw(vec![], seek);
            let rect = ctx.data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new("graph-test-rect"))
                    .unwrap()
            });
            let pos = rect.center();
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let (hover, output) = draw(vec![egui::Event::PointerMoved(pos)], seek);
            assert!(hover.is_none());
            assert!(
                output.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "0:50")
                )
            );
            draw(vec![egui::Event::PointerMoved(pos), event(true)], seek);
            let (value, _) = draw(vec![event(false)], seek);
            if seek {
                assert!((value.unwrap() - 50.).abs() < 1.);
            } else {
                assert_eq!(value, None);
            }
        }
    }
}
