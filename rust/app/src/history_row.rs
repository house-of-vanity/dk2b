use crate::i18n::{Language, lang};
use crate::{chat_text::ChatText, icons::Icons, model::MatchSummary, phosphor::glyph};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Ui};

pub const HEIGHT: f32 = 40.0;
const SECONDARY: Color32 = Color32::from_rgb(184, 164, 146);
const ACTIVE: Color32 = Color32::from_rgb(116, 229, 190);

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
    let mode = match game.mode.as_str() {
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

pub(super) fn outcome(
    game: &MatchSummary,
    live: bool,
    language: Language,
) -> (&'static str, Color32) {
    match game.result.as_str() {
        "Win" => (language.text("Victory"), ACTIVE),
        "Loss" => (language.text("Defeat"), Color32::from_rgb(239, 146, 138)),
        _ if live => (language.text("Live"), ACTIVE),
        _ => (language.text("Partial"), SECONDARY),
    }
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
        p.image(
            texture.id(),
            art,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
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
    let mode = mode_label(game, language);
    let (result, color) = outcome(game, live, language);
    let result_box = p.text(
        egui::pos2(right, row.top() + 12.),
        Align2::RIGHT_CENTER,
        result,
        FontId::proportional(11.0),
        color,
    );
    if !key.is_empty() && key != "base" {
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
