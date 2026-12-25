use crate::i18n::{Language, lang};
use crate::{chat_text::ChatText, icons::Icons, model::MatchSummary, phosphor::glyph};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Ui};

pub const HEIGHT: f32 = 40.0;
const SECONDARY: Color32 = Color32::from_rgb(184, 164, 146);

pub fn hero_name(hero: &str, catalog: &ChatText, language: Language) -> String {
    let key = hero.trim_start_matches("npc_dota_hero_");
    catalog
        .with_definition("heroes", key, |d| {
            d.and_then(|d| d["localized_name"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            if key.is_empty() || key == "base" {
                return language.text("Hero selection").into();
            }
            crate::entities::hero_title(key)
        })
}

pub fn clock_label(seconds: f64) -> String {
    let secs = (seconds.trunc() as i64).unsigned_abs();
    format!(
        "{}{}:{:02}",
        if seconds < 0.0 { "−" } else { "" },
        secs / 60,
        secs % 60
    )
}

fn age(ms: i64, language: Language) -> String {
    let minutes = crate::model::now_ms().saturating_sub(ms).max(0) / 60_000;
    match minutes {
        0 => language.text("Just now").into(),
        1..=59 => format!("{minutes}{}", language.text("m ago")),
        60..=1439 => format!("{}{}", minutes / 60, language.text("h ago")),
        _ => format!("{}{}", minutes / 1440, language.text("d ago")),
    }
}

pub(super) fn mode_label(game: &MatchSummary, language: Language) -> String {
    dota_review::dashboard::mode_label(&game.mode, language)
}

pub(super) fn outcome(
    game: &MatchSummary,
    live: bool,
    language: Language,
) -> (&'static str, Color32) {
    dota_review::dashboard::outcome(&game.result, live, language)
}

pub fn show(
    ui: &mut Ui,
    game: &MatchSummary,
    selected: bool,
    live: bool,
    icons: &mut Icons,
    catalog: &ChatText,
) -> bool {
    let language = lang(ui);
    let (row, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), HEIGHT), Sense::click());
    let fill = match (selected, response.hovered()) {
        (true, _) => Color32::from_rgb(85, 39, 35),
        (_, true) => Color32::from_rgb(61, 43, 36),
        _ => Color32::from_rgb(39, 32, 32),
    };
    let p = ui.painter_at(row);
    p.rect_filled(row, 5.0, fill);
    if selected {
        p.rect_filled(
            Rect::from_min_size(row.min, egui::vec2(3.0, row.height())),
            2.0,
            Color32::from_rgb(233, 190, 129),
        );
    }
    let left = row.left() + 9.0;
    let right = row.right() - 8.0;
    let art = Rect::from_min_size(egui::pos2(left, row.top() + 6.0), egui::vec2(49.0, 28.0));
    let key = game.hero.trim_start_matches("npc_dota_hero_");
    if let Some(texture) = icons.get(ui.ctx(), "heroes", key) {
        crate::icons::paint_fitted(&p, art, &texture, Color32::WHITE);
    } else {
        p.rect_filled(art, 3.0, Color32::from_rgb(59, 45, 37));
        p.text(
            art.center(),
            Align2::CENTER_CENTER,
            glyph("users"),
            FontId::proportional(18.0),
            SECONDARY,
        );
    }
    let mut replay_hovered = false;
    if !live && game.dota_match_id.parse::<u64>().is_ok_and(|id| id > 0) {
        let c = egui::pos2(art.right() - 4., art.top() + 4.);
        if game.offline_replay != crate::model::OfflineReplayStatus::Missing {
            paint_replay_indicator(
                ui,
                &p,
                c,
                5.,
                game.offline_replay,
                game.offline_replay_progress,
            );
            let hit = Rect::from_center_size(c, egui::vec2(14., 14.));
            let badge = ui.interact(hit, response.id.with("replay_progress"), Sense::hover());
            replay_hovered = badge.hovered();
            badge.on_hover_text(replay_indicator_hint(
                language,
                game.offline_replay,
                game.offline_replay_progress,
            ));
        }
    }
    let mode = mode_label(game, language);
    let (result, color) = outcome(game, live, language);
    let result_box = p.text(
        egui::pos2(right, row.top() + 12.),
        Align2::RIGHT_CENTER,
        result,
        FontId::proportional(11.0),
        color,
    );
    if !replay_hovered && !key.is_empty() && key != "base" {
        catalog.attach_tooltip(&response, art, "heroes", key, None);
    }
    let clock = game
        .last_game_clock
        .map(clock_label)
        .unwrap_or_else(|| "—".into());
    p.text(
        egui::pos2(right, row.bottom() - 10.),
        Align2::RIGHT_CENTER,
        clock,
        FontId::monospace(11.),
        SECONDARY,
    );
    let title = Rect::from_min_max(
        egui::pos2(art.right() + 7., row.top()),
        egui::pos2(result_box.left().min(right - 44.) - 5., row.bottom()),
    );
    let lane = p.with_clip_rect(title);
    lane.text(
        title.min + egui::vec2(0., 3.),
        Align2::LEFT_TOP,
        hero_name(&game.hero, catalog, language),
        FontId::proportional(14.),
        Color32::WHITE,
    );
    lane.text(
        title.min + egui::vec2(0., 21.),
        Align2::LEFT_TOP,
        format!("{} · {}", age(game.last_seen, language), mode),
        FontId::proportional(11.),
        SECONDARY,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{} · {} · {}", game.hero, mode, result),
        )
    });
    response.clicked()
}

/// Draw the same circular status in the compact match row and the review header.
pub(crate) fn paint_replay_indicator(
    ui: &Ui,
    p: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    status: crate::model::OfflineReplayStatus,
    progress: Option<crate::model::OfflineReplayProgress>,
) {
    use crate::model::OfflineReplayStatus::*;
    const GREEN: Color32 = Color32::from_rgb(81, 210, 157);
    const GRAY: Color32 = Color32::from_rgb(102, 99, 93);
    const RED: Color32 = Color32::from_rgb(236, 111, 105);
    let width = 1.8_f32;
    match status {
        Ready => {
            p.circle_filled(center, radius, GREEN);
        }
        Missing => {
            p.circle_stroke(center, radius, egui::Stroke::new(width, GRAY));
        }
        Failed => {
            p.circle_stroke(center, radius, egui::Stroke::new(width, RED));
        }
        Processing => {
            p.circle_filled(center, radius + 1., Color32::from_black_alpha(105));
            p.circle_stroke(center, radius, egui::Stroke::new(width, GRAY));
            if let Some(value) = progress.and_then(|p| p.percent) {
                let fraction = (value.min(99) as f32) / 100.;
                if fraction > 0. {
                    let segments = (fraction * 40.).ceil().max(1.) as usize;
                    let points = (0..=segments)
                        .map(|i| {
                            let theta = -std::f32::consts::FRAC_PI_2
                                + std::f32::consts::TAU * fraction * i as f32 / segments as f32;
                            center + egui::vec2(theta.cos(), theta.sin()) * radius
                        })
                        .collect();
                    p.add(egui::Shape::line(points, egui::Stroke::new(width, GREEN)));
                }
            } else {
                let time = ui.input(|i| i.time);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(70));
                p.circle_stroke(
                    center,
                    radius,
                    egui::Stroke::new(
                        width,
                        GREEN.gamma_multiply((0.4 + 0.6 * (time * 5.).sin().abs()) as f32),
                    ),
                );
            }
        }
    }
}
pub(crate) fn replay_indicator_hint(
    l: Language,
    status: crate::model::OfflineReplayStatus,
    progress: Option<crate::model::OfflineReplayProgress>,
) -> String {
    use crate::model::{OfflineReplayStage, OfflineReplayStatus::*};
    match status {
        Missing => l.text("No offline replay - download in Dota").into(),
        Failed => l.text("Replay parsing failed - click to retry").into(),
        Ready => format!("100% · {}", l.text("Offline replay analytics applied")),
        Processing => {
            let stage = match progress.map(|p| p.stage) {
                Some(OfflineReplayStage::Opening) => l.text("Opening offline replay"),
                Some(OfflineReplayStage::Indexing) => l.text("Indexing replay analytics"),
                Some(OfflineReplayStage::Persisting) => l.text("Saving replay analytics"),
                _ => l.text("Parsing offline replay"),
            };
            progress
                .and_then(|p| p.percent)
                .map(|n| format!("{n}% · {stage}"))
                .unwrap_or_else(|| stage.into())
        }
    }
}
