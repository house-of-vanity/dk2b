//! One archived Dota match dashboard, used by the desktop and WASM hosts.
use crate::{
    GraphSample,
    activity::ActivityAnalytics,
    graphs, hud,
    i18n::{Language, lang},
    icons::{Catalog, Icons},
    recommendation_log,
    recommendations::RecommendationHistory,
    review_activity,
    review_map::MapBackground,
    scoreboard::{self, Combat, Peer},
    theme,
};
use egui::{self, Color32, Rect, Ui};
use serde_json::Value;

pub struct Analytics<'a> {
    pub graphs: &'a [GraphSample],
    pub recommendations: &'a RecommendationHistory,
    pub activity: &'a ActivityAnalytics,
    pub background: Option<&'a MapBackground>,
    pub vision: Option<&'a crate::vision_actions::VisionActions>,
}

pub struct Overview<'a> {
    pub raw: &'a Value,
    pub result: &'a str,
    pub mode: &'a str,
    pub end_clock: Option<f64>,
    pub clock: Option<f64>,
    pub peers: &'a [Peer<'a>],
    pub combat: Option<&'a Combat>,
    pub analytics: Option<Analytics<'a>>,
}

pub fn mode_label(mode: &str, language: Language) -> String {
    let mode = match mode {
        "Local bots / test" => language.text("Local bots"),
        s if s.starts_with("Mode unavailable") => language.text("Online match"),
        "All Pick" => language.text("All Pick"),
        "Ranked All Pick" => language.text("Ranked All Pick"),
        "Captains Mode" => language.text("Captains Mode"),
        "Random Draft" => language.text("Random Draft"),
        "Single Draft" => language.text("Single Draft"),
        "All Random" => language.text("All Random"),
        "Turbo" => language.text("Turbo"),
        s => s,
    };
    match mode.strip_prefix("Mode ") {
        Some(code) => format!("{} {code}", language.text("Mode")),
        None => mode.to_owned(),
    }
}

pub fn outcome(result: &str, live: bool, language: Language) -> (&'static str, Color32) {
    let active = Color32::from_rgb(116, 229, 190);
    match result {
        "Win" => (language.text("Victory"), active),
        "Loss" => (language.text("Defeat"), Color32::from_rgb(239, 146, 138)),
        _ if live => (language.text("Live"), active),
        _ => (language.text("Partial"), Color32::from_rgb(184, 164, 146)),
    }
}

/// The exact native arrangement. Compact screens can stack the same panels
/// instead of shrinking the type to phone-unreadable dimensions.
pub fn show(
    ui: &mut Ui,
    data: &Overview<'_>,
    stacked: bool,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) -> Option<f64> {
    let mut selected = None;
    let mut panel = |ui: &mut Ui, column: theme::OverviewColumn| {
        use theme::OverviewColumn::*;
        if column == Stats {
            theme::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let l = lang(ui);
                let (title, color) = outcome(data.result, false, l);
                ui.horizontal(|ui| {
                    ui.colored_label(color, title);
                    if !data.mode.is_empty() {
                        ui.separator();
                        ui.label(mode_label(data.mode, l));
                    }
                    if let Some(clock) = data.end_clock {
                        ui.monospace(crate::clock_label(clock));
                    }
                });
                hud::review_packet(ui, data.raw, icons, catalog, true);
            });
            scoreboard::scoreboard(
                icons,
                catalog,
                ui,
                data.raw,
                data.peers,
                data.combat,
                data.clock,
            );
            if let Some(a) = &data.analytics {
                selected = graphs::show(ui, a.graphs, data.clock, true).or(selected);
            }
        } else if let Some(a) = &data.analytics {
            if column == Recommendations {
                selected =
                    recommendation_log::show(ui, a.recommendations, data.clock, icons, catalog)
                        .or(selected);
            } else {
                selected = review_activity::show(
                    ui,
                    a.activity,
                    data.clock,
                    true,
                    a.background,
                    review_activity::MapPlayers {
                        raw: data.raw,
                        peers: data.peers,
                        vision: a.vision,
                    },
                    icons,
                    catalog,
                )
                .or(selected);
                if column == MapWithLog {
                    selected = recommendation_log::compact(
                        ui,
                        a.recommendations,
                        data.clock,
                        icons,
                        catalog,
                    )
                    .or(selected);
                }
            }
        }
    };
    if stacked {
        panel(ui, theme::OverviewColumn::Stats);
        panel(ui, theme::OverviewColumn::MapWithLog);
    } else {
        theme::overview_columns(ui, false, panel);
    }
    selected
}

pub struct Fit {
    pub measured: Rect,
    pub transform: egui::emath::TSTransform,
}

/// Exactly the same bounded scaled scene as desktop; no outer scrolling or
/// overlapping min-rects. Internal list scrolling stays within its own column.
pub fn fit(
    ui: &mut Ui,
    area: Rect,
    fit_id: egui::Id,
    content_salt: impl std::hash::Hash,
    render: impl FnOnce(&mut Ui),
) -> Fit {
    let base_scale = (area.width() / 920.)
        .min(area.height() / 610.)
        .min(1.)
        .max(f32::EPSILON);
    let scale = ui
        .data(|d| d.get_temp::<(egui::Vec2, f32)>(fit_id))
        .filter(|(old_area, _)| (*old_area - area.size()).length() < 0.5)
        .map(|(_, scale)| scale)
        .unwrap_or(base_scale)
        .min(base_scale);
    let logical = area.size() / scale;
    let layer = egui::LayerId::new(ui.layer_id().order, fit_id);
    ui.ctx().set_sublayer(ui.layer_id(), layer);
    let transform = egui::emath::TSTransform::from_translation(area.min.to_vec2())
        * egui::emath::TSTransform::from_scaling(scale);
    ui.ctx().set_transform_layer(layer, transform);
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(content_salt)
            .layer_id(layer)
            .max_rect(Rect::from_min_size(egui::Pos2::ZERO, logical)),
    );
    content.set_clip_rect(transform.inverse() * area);
    render(&mut content);
    let measured = content.min_rect();
    let size = measured.size();
    let overflow = (size.y / logical.y).max(size.x / logical.x).max(1.);
    let next_scale = if overflow > 1.002 {
        (scale / overflow).max(f32::EPSILON)
    } else {
        scale
    };
    ui.data_mut(|d| d.insert_temp(fit_id, (area.size(), next_scale)));
    if (next_scale - scale).abs() > 0.001 {
        ui.ctx().request_repaint();
        if !ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
            ui.ctx().request_discard("fit match overview");
        }
    }
    Fit {
        measured: transform * measured,
        transform,
    }
}
