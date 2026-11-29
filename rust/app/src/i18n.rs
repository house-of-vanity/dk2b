use eframe::egui;
use serde::{Deserialize, Serialize};

mod diagnostics;
mod overlay_errors;
mod party_errors;
pub use diagnostics::diagnostic;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}

impl Language {
    pub fn pick<T>(self, english: T, russian: T) -> T {
        match self {
            Self::English => english,
            Self::Russian => russian,
        }
    }
}

pub fn install(ctx: &egui::Context, language: Language) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("dk2b_language"), language));
}

pub fn current(ctx: &egui::Context) -> Language {
    ctx.data(|data| data.get_temp(egui::Id::new("dk2b_language")))
        .unwrap_or_default()
}

pub fn lang(ui: &egui::Ui) -> Language {
    current(ui.ctx())
}

pub fn tr<'a>(ui: &egui::Ui, english: &'a str, russian: &'a str) -> &'a str {
    lang(ui).pick(english, russian)
}

pub fn tool_name(language: Language, key: &str) -> &str {
    match key {
        "automatic_context" => language.pick("Match context", "Контекст матча"),
        "current_state" => language.pick("Selected snapshot", "Выбранный снимок"),
        "match_summary" => language.pick("Match summary", "Сводка матча"),
        "state_at" => language.pick("Snapshot at game time", "Снимок по игровому времени"),
        "match_timeline" => language.pick("Timeline", "Ход матча"),
        "find_matches" => language.pick("Match search", "Поиск матчей"),
        "lookup_entities" => language.pick("Game reference", "Игровой справочник"),
        "tool" => language.pick("Tool", "Инструмент"),
        _ => key,
    }
}
