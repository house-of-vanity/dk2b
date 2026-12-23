//! Fixed-size, language-independent Roshan indicators shared by every HUD backend.
use super::overlay_contract::{Output, Scalar};
use crate::{i18n::tr, model::UiSnapshot, overlay_tooltip::Hover, phosphor::glyph};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use serde_json::Value;

pub(super) fn size(settings: &Value) -> egui::Vec2 {
    appearance_size(&settings["appearance"])
}
pub(super) fn appearance_size(appearance: &Value) -> egui::Vec2 {
    match appearance.as_str() {
        Some("icon") => egui::vec2(18., 20.),
        Some("square") => egui::Vec2::splat(22.),
        _ => egui::vec2(96., 22.),
    }
}
fn text<'a>(output: Option<&'a Output>, key: &str) -> Option<&'a str> {
    match output?.fields.get(key)? {
        Scalar::Text(s) => Some(s),
        _ => None,
    }
}
fn number(output: Option<&Output>, key: &str) -> Option<f64> {
    match output?.fields.get(key)? {
        Scalar::Number(n) if n.is_finite() && *n >= 0. => Some(*n),
        _ => None,
    }
}
fn clock(seconds: f64) -> String {
    let seconds = seconds.ceil().clamp(0., 5999.) as u32;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
pub(super) fn draw(
    ui: &mut egui::Ui,
    output: Option<&Output>,
    settings: &Value,
    snapshot: Option<&UiSnapshot>,
) {
    let square = settings["appearance"] == "square";
    let observed = text(output, "location");
    let location = observed
        .or_else(|| text(output, "expected_location"))
        .unwrap_or("unknown");
    let stale = text(output, "status") == Some("stale");
    let possible = text(output, "phase") == Some("respawn_possible");
    let dead = location == "dead";
    let estimated = observed.is_none() && location != "unknown" && !stale && !possible;
    let title = match location {
        _ if stale => "Stale data",
        _ if possible => "May have respawned",
        "upper_pit" => "Upper pit",
        "lower_pit" => "Lower pit",
        "moving_upper" => "Moving to upper pit",
        "moving_lower" => "Moving to lower pit",
        "dead" => "Roshan defeated",
        _ => "Location unknown",
    };
    let tint = if stale || location == "unknown" {
        Color32::from_rgb(137, 157, 174)
    } else if dead {
        Color32::from_rgb(228, 113, 113)
    } else if estimated || possible || location.starts_with("moving") {
        Color32::from_rgb(246, 193, 103)
    } else {
        Color32::from_rgb(103, 217, 171)
    };
    let pit = if dead || possible {
        text(output, "expected_location").unwrap_or("unknown")
    } else {
        location
    };
    let direction = match pit {
        "upper_pit" => "↑",
        "lower_pit" => "↓",
        "moving_upper" => "↗",
        "moving_lower" => "↘",
        _ => "?",
    };
    let phase_seconds = number(output, "seconds").filter(|_| dead || possible);
    let rotation = snapshot
        .and_then(|s| s.live.as_ref())
        .and_then(|r| r["map"]["clock_time"].as_f64())
        .filter(|t| t.is_finite() && *t >= 0. && text(output, "expected_location").is_some())
        .map(|t| {
            if t < 900. {
                900. - t
            } else {
                300. - t.rem_euclid(300.)
            }
        });
    let timer = if stale {
        None
    } else if dead || possible {
        phase_seconds
    } else {
        rotation
    };
    let timer_icon = if dead || possible {
        "hourglass"
    } else {
        "arrow-clockwise"
    };
    let timer_title = if dead || possible {
        "Roshan phase countdown"
    } else {
        "Next pit change"
    };
    let desired = size(settings);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(desired.x.min(ui.available_width().max(1.)), desired.y),
        Sense::hover(),
    );
    let p = ui.painter_at(rect);
    if settings["appearance"] == "icon" {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph("skull"),
            FontId::proportional(14.),
            tint,
        );
    } else {
        p.rect_filled(rect, 4., Color32::from_rgb(15, 27, 34));
        p.rect_stroke(
            rect,
            4.,
            Stroke::new(0.7_f32, tint.gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
        let c = rect.min + egui::vec2(11., 10.5);
        for sign in [-1., 1.] {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(sign * 3., -3.),
                    c + egui::vec2(sign * 9., -8.),
                    c + egui::vec2(sign * 6., 1.),
                ],
                tint,
                Stroke::NONE,
            ));
        }
        p.text(
            c,
            Align2::CENTER_CENTER,
            glyph("skull"),
            FontId::proportional(15.),
            tint,
        );
        if square {
            let badge = rect.right_bottom() - egui::vec2(4., 5.);
            p.circle_filled(badge, 5., Color32::from_rgb(15, 27, 34));
            p.text(
                badge,
                Align2::CENTER_CENTER,
                if stale {
                    "?"
                } else if dead {
                    glyph("hourglass")
                } else if possible {
                    "?"
                } else {
                    direction
                },
                FontId::proportional(10.),
                tint,
            );
        } else {
            p.vline(
                rect.left() + 24.,
                rect.top() + 4. ..=rect.bottom() - 4.,
                Stroke::new(0.5_f32, Color32::from_gray(57)),
            );
            p.text(
                rect.min + egui::vec2(34., 11.),
                Align2::CENTER_CENTER,
                if stale { "?" } else { direction },
                FontId::proportional(15.),
                tint,
            );
            p.text(
                rect.min + egui::vec2(48., 11.),
                Align2::CENTER_CENTER,
                glyph(timer_icon),
                FontId::proportional(11.),
                tint,
            );
            p.text(
                rect.right_center() - egui::vec2(4., 0.),
                Align2::RIGHT_CENTER,
                timer.map(clock).unwrap_or_else(|| "?".into()),
                FontId::monospace(10.),
                tint,
            );
        }
        if estimated {
            p.text(
                rect.left_top() + egui::vec2(2., 0.),
                Align2::LEFT_TOP,
                "~",
                FontId::proportional(9.),
                tint,
            );
        }
        if let Some(seconds) = timer {
            let range = if dead {
                480.
            } else if possible {
                180.
            } else if seconds > 300. {
                900.
            } else {
                300.
            };
            let fraction = (seconds / range).clamp(0., 1.) as f32;
            let line = Rect::from_min_size(
                rect.left_bottom() + egui::vec2(3., -2.),
                egui::vec2((rect.width() - 6.).max(0.) * fraction, 1.),
            );
            p.rect_filled(line, 0., tint.gamma_multiply(0.7));
        }
    }
    response.hud_hover_ui(|ui| {
        ui.set_max_width(240.);
        ui.strong(tr(ui, "Roshan"));
        ui.colored_label(tint, tr(ui, title));
        if let Some(seconds) = timer {
            ui.label(format!("{} · {}", tr(ui, timer_title), clock(seconds)));
        }
        if dead || possible {
            if let Some(pit) = text(output, "expected_location") {
                ui.weak(format!(
                    "{} · {}",
                    tr(ui, "Expected Roshan pit"),
                    tr(
                        ui,
                        if pit == "upper_pit" {
                            "Upper pit"
                        } else {
                            "Lower pit"
                        }
                    )
                ));
            }
        }
        if estimated {
            ui.weak(tr(
                ui,
                "Expected pit from the game clock. Roshan may be dead or moving.",
            ));
        } else if let Some(source) = text(output, "source") {
            ui.weak(tr(ui, source));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use serde_json::json;
    #[test]
    fn appearances_have_fixed_bounds_and_only_symbols_and_numbers_in_every_state() {
        for language in [Language::English, Language::Russian] {
            let ctx = egui::Context::default();
            super::super::install_font(&ctx);
            crate::i18n::install(&ctx, language);
            for appearance in ["wide", "square", "icon"] {
                let settings = json!({"appearance":appearance});
                for (location, phase, seconds) in [
                    ("upper_pit", "alive", None),
                    ("lower_pit", "alive", None),
                    ("moving_upper", "alive", None),
                    ("moving_lower", "alive", None),
                    ("dead", "respawning", Some(274.)),
                    ("unknown", "respawn_possible", Some(80.)),
                    ("unknown", "", None),
                ] {
                    let mut output = Output::default();
                    output
                        .fields
                        .insert("location".into(), Scalar::Text(location.into()));
                    output
                        .fields
                        .insert("phase".into(), Scalar::Text(phase.into()));
                    if let Some(seconds) = seconds {
                        output
                            .fields
                            .insert("seconds".into(), Scalar::Number(seconds));
                    }
                    let snapshot = UiSnapshot {
                        live: Some(json!({"map":{"clock_time":1000}})),
                        ..Default::default()
                    };
                    let result = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(200., 80.),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().frame(egui::Frame::NONE).show(
                                ctx,
                                |ui| {
                                    ui.set_width(size(&settings).x);
                                    draw(ui, Some(&output), &settings, Some(&snapshot));
                                },
                            );
                        },
                    );
                    if appearance == "icon" {
                        assert_eq!(size(&settings), egui::vec2(18., 20.));
                        assert!(
                            !result
                                .shapes
                                .iter()
                                .any(|s| matches!(&s.shape, egui::Shape::Rect(r)
                                    if r.fill.a() > 0 || !r.stroke.is_empty()))
                        );
                        let labels: Vec<_> = result
                            .shapes
                            .iter()
                            .filter_map(|s| match &s.shape {
                                egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                                _ => None,
                            })
                            .collect();
                        assert_eq!(labels, [glyph("skull")]);
                        continue;
                    }
                    let bounds = result
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Rect(r) if r.fill == Color32::from_rgb(15, 27, 34) => {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .unwrap();
                    assert_eq!(bounds.size(), size(&settings));
                    for shape in &result.shapes {
                        if let egui::Shape::Text(t) = &shape.shape {
                            assert!(
                                !t.galley.job.text.chars().any(|c| c.is_alphabetic()),
                                "Unexpected text: {}",
                                t.galley.job.text
                            );
                            assert!(
                                bounds.expand(1.).contains_rect(t.visual_bounding_rect()),
                                "{appearance}: {} outside {bounds:?}",
                                t.galley.job.text
                            );
                        }
                    }
                    if appearance == "wide" && seconds == Some(274.) {
                        assert!(result.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text == "4:34")));
                    }
                }
            }
        }
    }
}
