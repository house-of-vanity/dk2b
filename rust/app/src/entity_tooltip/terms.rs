//! Game names and identifiers stay canonical; only presentation labels are localized.
use crate::{entities::Entity, i18n::Language};
pub(super) fn translate(language: Language, value: &str) -> &str {
    // Borrowed input remains valid when a patch introduces an unknown label.
    let key = format!("term.{}", value.trim().to_ascii_lowercase());
    if let Some(text) = dk2b_locales::lookup(language, &key) {
        return text;
    }
    language.text(value)
}
pub(super) fn joined(language: Language, value: &str) -> String {
    value
        .split(" / ")
        .map(|s| translate(language, s))
        .collect::<Vec<_>>()
        .join(" / ")
}
pub(super) fn stat(language: Language, entity: &Entity, english: &str, key: &str) -> String {
    let prefix = if entity.kind == "items" { "item_" } else { "" };
    let path = format!("stat.{prefix}{}/{key}", entity.name);
    if let Some(text) = dk2b_locales::lookup(language, &path)
        .or_else(|| dk2b_locales::lookup(language, &format!("stat.{key}")))
    {
        return text.into();
    }
    translate(language, english.trim_start_matches(['-', ' '])).into()
}
