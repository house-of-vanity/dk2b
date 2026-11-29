pub use dk2b_locales::Language;
#[path = "../../app/src/i18n/fonts.rs"]
pub(crate) mod fonts;
pub fn lang(ui: &egui::Ui) -> Language {
    ui.ctx()
        .data(|d| d.get_temp::<Language>(egui::Id::new("reference-language")))
        .unwrap_or_default()
}
pub fn tr<'a>(ui: &egui::Ui, key: &'a str) -> &'a str {
    lang(ui).text(key)
}
