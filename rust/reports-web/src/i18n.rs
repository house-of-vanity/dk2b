#[derive(Clone, Copy, PartialEq)]
pub enum Language {
    English,
    Russian,
}
impl Language {
    pub fn pick<'a>(self, en: &'a str, ru: &'a str) -> &'a str {
        if self == Self::Russian { ru } else { en }
    }
}
pub fn lang(ui: &egui::Ui) -> Language {
    ui.ctx()
        .data(|d| d.get_temp::<Language>(egui::Id::new("reference-language")))
        .unwrap_or(Language::English)
}
pub fn tr<'a>(ui: &egui::Ui, en: &'a str, ru: &'a str) -> &'a str {
    lang(ui).pick(en, ru)
}
