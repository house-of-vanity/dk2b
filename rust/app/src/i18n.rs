pub use dk2b_locales::{LOCALES, Language, Locale};
use eframe::egui;
mod diagnostics;
pub(crate) mod fonts;
pub use diagnostics::diagnostic;

pub fn install(ctx: &egui::Context, language: Language) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("dk2b_locale"), language.locale()));
}
pub fn locale(ctx: &egui::Context) -> &'static Locale {
    ctx.data(|data| data.get_temp::<&'static Locale>(egui::Id::new("dk2b_locale")))
        .unwrap_or(Language::default().locale())
}
pub fn current(ctx: &egui::Context) -> Language {
    locale(ctx).language()
}
pub fn lang(ui: &egui::Ui) -> Language {
    current(ui.ctx())
}
pub fn tr<'a>(ui: &egui::Ui, key: &'a str) -> &'a str {
    locale(ui.ctx()).text(key)
}
pub fn tool_name(language: Language, key: &str) -> &str {
    language.text(match key {
        "automatic_context" => "Match context",
        "current_state" => "Selected snapshot",
        "match_summary" => "Match summary",
        "state_at" => "Snapshot at game time",
        "match_timeline" => "Timeline",
        "find_matches" => "Match search",
        "lookup_entities" => "Game reference",
        "tool" => "Tool",
        _ => key,
    })
}
