use crate::i18n::{Language, lang};
use crate::{chat_text::ChatText, icons::Icons, model::MatchSummary, phosphor::glyph};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Ui};

pub const HEIGHT: f32 = 66.0;
const SECONDARY: Color32 = Color32::from_rgb(159, 178, 195);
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
                return language.pick("Hero selection", "Выбор героя").into();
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
        0 => language.pick("Just now", "Только что").into(),
        1..=59 => format!("{minutes}{}", language.pick("m ago", " мин назад")),
        60..=1439 => format!("{}{}", minutes / 60, language.pick("h ago", " ч назад")),
        _ => format!("{}{}", minutes / 1440, language.pick("d ago", " дн назад")),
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
        (true, _) => Color32::from_rgb(30, 61, 62),
        (_, true) => Color32::from_rgb(35, 47, 61),
        _ => Color32::from_rgb(24, 33, 44),
    };
    let p = ui.painter_at(row);
    p.rect_filled(row, 5.0, fill);
    if selected {
        p.rect_filled(
            Rect::from_min_size(row.min, egui::vec2(3.0, row.height())),
            2.0,
            ACTIVE,
        );
    }
    let left = row.left() + 9.0;
    let right = row.right() - 8.0;
    let art = Rect::from_min_size(egui::pos2(left, row.top() + 8.0), egui::vec2(49.0, 28.0));
    let key = game.hero.trim_start_matches("npc_dota_hero_");
    if let Some(texture) = icons.get(ui.ctx(), "heroes", key) {
        p.image(
            texture.id(),
            art,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        p.rect_filled(art, 3.0, Color32::from_rgb(38, 51, 62));
        p.text(
            art.center(),
            Align2::CENTER_CENTER,
            glyph("users"),
            FontId::proportional(18.0),
            SECONDARY,
        );
    }
    let id = format!("#{}", game.id);
    let id_box = p.text(
        egui::pos2(right, art.top()),
        Align2::RIGHT_TOP,
        id,
        FontId::proportional(10.0),
        SECONDARY,
    );
    let title_box = Rect::from_min_max(
        egui::pos2(art.right() + 7.0, art.top() - 2.0),
        egui::pos2(id_box.left() - 4.0, art.bottom()),
    );
    p.with_clip_rect(title_box).text(
        title_box.min,
        Align2::LEFT_TOP,
        hero_name(&game.hero, catalog, language),
        FontId::proportional(14.0),
        Color32::WHITE,
    );
    let mode = match game.mode.as_str() {
        "Local bots / test" => language.pick("Local bots", "С ботами"),
        s if s.starts_with("Mode unavailable") => language.pick("Online match", "Сетевой матч"),
        "All Pick" => language.pick("All Pick", "Свободный выбор"),
        "Ranked All Pick" => language.pick("Ranked All Pick", "Рейтинговый матч"),
        "Captains Mode" => language.pick("Captains Mode", "Режим капитанов"),
        "Random Draft" => language.pick("Random Draft", "Случайный драфт"),
        "Single Draft" => language.pick("Single Draft", "Одиночный драфт"),
        "All Random" => language.pick("All Random", "Случайные герои"),
        "Turbo" => language.pick("Turbo", "Турбо"),
        s => s,
    };
    let mode = match mode.strip_prefix("Mode ") {
        Some(code) => format!("{} {code}", language.pick("Mode", "Режим")),
        None => mode.to_owned(),
    };
    p.text(
        egui::pos2(art.right() + 7.0, art.top() + 16.0),
        Align2::LEFT_TOP,
        &mode,
        FontId::proportional(11.0),
        SECONDARY,
    );
    let bottom_y = row.bottom() - 13.0;
    let (result, color) = match game.result.as_str() {
        "Win" => (language.pick("Victory", "Победа"), ACTIVE),
        "Loss" => (
            language.pick("Defeat", "Поражение"),
            Color32::from_rgb(239, 146, 138),
        ),
        _ if live => (language.pick("Live", "В игре"), ACTIVE),
        _ => (language.pick("Partial", "Фрагмент"), SECONDARY),
    };
    let result_box = p.text(
        egui::pos2(right, bottom_y),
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
    let foot = format!(
        "{} {clock}   ·   {}",
        glyph("timer"),
        age(game.last_seen, language)
    );
    let info = Rect::from_min_max(
        egui::pos2(left, bottom_y - 8.0),
        egui::pos2(result_box.left() - 5.0, row.bottom()),
    );
    p.with_clip_rect(info).text(
        egui::pos2(left, bottom_y),
        Align2::LEFT_CENTER,
        foot,
        FontId::proportional(11.0),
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
