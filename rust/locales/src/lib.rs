//! One registry for desktop, overlays, reports and AI language selection.
//! Add a catalog and a registry entry to introduce another language.
mod diagnostics;
pub use diagnostics::diagnostic;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::HashMap, sync::LazyLock};

pub struct Locale {
    pub code: &'static str,
    pub name: &'static str,
    pub ai_name: &'static str,
    catalog: &'static str,
}

pub static LOCALES: &[Locale] = &[
    Locale {
        code: "en",
        name: "English",
        ai_name: "English",
        catalog: include_str!("../assets/en.tsv"),
    },
    Locale {
        code: "ru",
        name: "Русский",
        ai_name: "Russian",
        catalog: include_str!("../assets/ru.tsv"),
    },
    Locale {
        code: "ja",
        name: "日本語",
        ai_name: "Japanese",
        catalog: include_str!("../assets/ja.tsv"),
    },
];

static STRINGS: LazyLock<Vec<HashMap<&'static str, &'static str>>> = LazyLock::new(|| {
    LOCALES
        .iter()
        .map(|locale| {
            locale
                .catalog
                .lines()
                .filter(|line| !line.is_empty())
                .map(|line| line.split_once('\t').expect("checked localization catalog"))
                .collect()
        })
        .collect()
});

pub fn lookup(language: Language, key: &str) -> Option<&'static str> {
    let index = LOCALES
        .iter()
        .position(|l| l.code == language.code())
        .unwrap_or(0);
    STRINGS[index].get(key).copied()
}

impl Locale {
    pub fn language(&self) -> Language {
        Language(self.code)
    }
    pub fn text<'a>(&self, key: &'a str) -> &'a str {
        let index = LOCALES
            .iter()
            .position(|l| l.code == self.code)
            .unwrap_or(0);
        STRINGS[index]
            .get(key)
            .copied()
            .or_else(|| STRINGS[0].get(key).copied())
            .unwrap_or(key)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Language(&'static str);

#[allow(non_upper_case_globals)]
impl Language {
    // Compatibility names for existing saved settings and downstream code;
    // menus and resolution always use LOCALES, never a hardcoded list.
    pub const English: Self = Self("en");
    pub const Russian: Self = Self("ru");
    pub const Japanese: Self = Self("ja");
    pub fn from_code(code: &str) -> Option<Self> {
        LOCALES
            .iter()
            .find(|l| l.code == code)
            .map(Locale::language)
    }
    pub fn from_tag(tag: &str) -> Self {
        Self::from_code(tag.split(['-', '_']).next().unwrap_or("")).unwrap_or_default()
    }
    pub fn locale(self) -> &'static Locale {
        LOCALES
            .iter()
            .find(|l| l.code == self.0)
            .unwrap_or(&LOCALES[0])
    }
    pub fn code(self) -> &'static str {
        self.0
    }
    pub fn ai_name(self) -> &'static str {
        self.locale().ai_name
    }
    pub fn text(self, key: &str) -> &str {
        self.locale().text(key)
    }
    pub fn format(self, key: &str, args: &[String]) -> String {
        format_template(self.text(key), args)
    }
}

impl Default for Language {
    fn default() -> Self {
        Self::English
    }
}
impl Serialize for Language {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}
impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::from_code(&code)
            .ok_or_else(|| serde::de::Error::custom(format!("Unsupported language: {code}")))
    }
}

/// Catalog placeholders are explicit indexes, so translators may reorder values.
/// Values are appended verbatim and are never interpreted as nested templates.
pub fn format_template(template: &str, args: &[String]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        if let Some(end) = tail.find('}') {
            if let Ok(index) = tail[..end].parse::<usize>() {
                if let Some(value) = args.get(index) {
                    result.push_str(value);
                } else {
                    result.push_str(&rest[start..start + end + 2]);
                }
                rest = &tail[end + 1..];
                continue;
            }
        }
        result.push('{');
        rest = tail;
    }
    result.push_str(rest);
    result
}

pub fn contains_japanese(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}'))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn placeholders(s: &str) -> Vec<usize> {
        let mut out = Vec::new();
        for part in s.split('{').skip(1) {
            if let Some((index, _)) = part.split_once('}') {
                if let Ok(index) = index.parse() {
                    out.push(index)
                }
            }
        }
        out.sort();
        out
    }
    #[test]
    fn every_registered_catalog_is_complete_unique_and_preserves_parameters() {
        let english: HashMap<_, _> = LOCALES[0]
            .catalog
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .collect();
        let mut codes = std::collections::HashSet::new();
        for locale in LOCALES {
            assert!(codes.insert(locale.code));
            let mut seen = std::collections::HashSet::new();
            for line in locale.catalog.lines() {
                let (key, text) = line.split_once('\t').expect("two TSV columns");
                assert!(
                    english.contains_key(key),
                    "extra key {key} in {}",
                    locale.code
                );
                assert!(seen.insert(key), "duplicate {key} in {}", locale.code);
                assert!(!text.is_empty(), "empty {key} in {}", locale.code);
                assert_eq!(
                    placeholders(english.get(key).copied().unwrap_or(key)),
                    placeholders(text),
                    "parameters of {key} in {}",
                    locale.code
                );
            }
            for key in english.keys() {
                assert!(seen.contains(key), "missing {key} in {}", locale.code);
            }
        }
    }
    #[test]
    fn language_codes_round_trip_and_unknown_codes_are_rejected() {
        for locale in LOCALES {
            let language = locale.language();
            assert_eq!(
                serde_json::from_str::<Language>(&serde_json::to_string(&language).unwrap())
                    .unwrap(),
                language
            );
        }
        assert!(serde_json::from_str::<Language>("\"unknown\"").is_err());
        assert_eq!(Language::from_tag("ja-JP"), Language::Japanese);
    }
    #[test]
    fn format_can_reorder_values_without_interpreting_user_text() {
        assert_eq!(
            format_template("{1} / {0}", &["{1}".into(), "日本語".into()]),
            "日本語 / {1}"
        );
    }
}
