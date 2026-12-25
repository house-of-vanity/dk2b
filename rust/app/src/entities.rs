//! Deterministic entity mentions shared by retrieval and chat rendering.
use serde_json::Value;
use std::{collections::HashMap, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub kind: String,
    pub name: String,
}
pub fn hero_title(id: &str) -> String {
    if id == "bex" {
        return "Bex & Bogg".into();
    }
    id.split('_')
        .filter_map(|word| {
            let mut chars = word.chars();
            Some(chars.next()?.to_uppercase().collect::<String>() + chars.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
#[derive(Default)]
pub struct Catalog {
    terms: HashMap<char, Vec<(String, Entity)>>,
    definitions: HashMap<String, Value>,
}
#[derive(Debug)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    pub entity: Entity,
}
const COMMON: &[(&str, &str, &str)] = &[
    ("heroes", "bex", "bex & bogg|bex|bogg|бекс|богг"),
    (
        "items",
        "desolator",
        "дезолятор|дезолатор|дезоль|дезоляторчик",
    ),
    (
        "items",
        "wraith_band",
        "врайс банд|врайс бенд|врейс бенд|врейс банд|рейс бенд",
    ),
    ("items", "bracer", "брейсер"),
    ("items", "null_talisman", "нулл талисман|нул талисман"),
    ("items", "power_treads", "пт|power treads"),
    ("items", "phase_boots", "фазы|phase boots"),
    ("items", "black_king_bar", "бкб|bkb|black king bar"),
    (
        "items",
        "ultimate_scepter",
        "аганим|aghs|aghanim's scepter|aghanim’s scepter",
    ),
    (
        "items",
        "aghanims_shard",
        "шард|aghanim's shard|aghanim’s shard",
    ),
    ("items", "aether_lens", "линза|aether lens"),
    ("items", "blink", "дагер|блинк|blink dagger"),
    ("items", "force_staff", "форстаф|форс стаф|force staff"),
    ("items", "dragon_lance", "драгон ленс|dragon lance"),
    ("items", "hurricane_pike", "пика|hurricane pike"),
    ("items", "mask_of_madness", "мом|mask of madness"),
    (
        "items",
        "tpscroll",
        "свиток телепортации|town portal scroll",
    ),
    ("heroes", "sniper", "снайпер|снапер|снайп"),
    ("heroes", "drow_ranger", "drow|traxex|дровка|тракса"),
    (
        "heroes",
        "skeleton_king",
        "wraith king|wk|вк|врайт кинг|рейз кинг|рэйз кинг|леорик",
    ),
    ("heroes", "queenofpain", "queen of pain|qop"),
    ("heroes", "vengefulspirit", "vengeful spirit|venge"),
    ("heroes", "pangolier", "pango"),
    ("heroes", "death_prophet", "кроба|дп|death prophet"),
    ("heroes", "axe", "акс"),
    (
        "heroes",
        "crystal_maiden",
        "цм|кристал мейден|crystal maiden",
    ),
    ("abilities", "sniper_shrapnel", "шрапнель|shrapnel"),
    ("abilities", "sniper_headshot", "хедшот|headshot"),
    ("abilities", "sniper_take_aim", "take aim"),
    ("abilities", "sniper_assassinate", "ассасинейт|assassinate"),
];
impl Catalog {
    pub fn builtin() -> &'static Self {
        static CATALOG: std::sync::LazyLock<Catalog> =
            std::sync::LazyLock::new(|| Catalog::load(Path::new("")));
        &CATALOG
    }
    pub fn load(directory: &Path) -> Self {
        let data = ["heroes", "items", "abilities", "hero_abilities"]
            .into_iter()
            .filter_map(|kind| {
                let path = directory.join(format!("{kind}.json"));
                if directory.as_os_str().is_empty()
                    || !std::fs::metadata(&path).is_ok_and(|m| m.len() <= 16 * 1024 * 1024)
                {
                    return None;
                }
                let value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
                Some((kind.to_owned(), value))
            })
            .collect();
        Self::from_datasets(data)
    }

    /// Same catalog and aliases for cached desktop data and browser API data.
    pub fn from_datasets(datasets: HashMap<String, Value>) -> Self {
        let mut terms = HashMap::new();
        let mut definitions = HashMap::new();
        let mut add = |kind: &str, name: &str, alias: &str| {
            if !crate::assets::valid(kind, name) || alias.trim().is_empty() {
                return;
            }
            let entity = Entity {
                kind: kind.into(),
                name: name.into(),
            };
            terms.insert(alias.to_lowercase(), entity.clone());
            // Only explicit Cyrillic aliases receive a conservative set of case endings.
            if alias.chars().count() >= 5
                && alias.chars().all(|c| ('а'..='я').contains(&c) || c == 'ё')
            {
                if alias.ends_with('а') {
                    let stem = alias.trim_end_matches('а');
                    for suffix in ["ы", "у", "ой", "е"] {
                        terms.insert(format!("{stem}{suffix}"), entity.clone());
                    }
                } else if alias.chars().last().is_some_and(|c| !"яьыей".contains(c)) {
                    for suffix in ["а", "у", "ом", "е", "ы", "ов"] {
                        terms.insert(format!("{alias}{suffix}"), entity.clone());
                    }
                }
            }
        };
        for kind in ["heroes", "items", "abilities"] {
            if let Some(Value::Object(data)) = datasets.get(kind) {
                for (id, value) in data {
                    let name = value
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .trim_start_matches("npc_dota_hero_")
                        .trim_start_matches("item_");
                    add(kind, name, name);
                    add(kind, name, &name.replace('_', " "));
                    for field in ["localized_name", "dname"] {
                        if let Some(display) = value.get(field).and_then(Value::as_str) {
                            add(kind, name, display);
                        }
                    }
                    definitions.insert(format!("{kind}/{name}"), value.clone());
                }
            }
        }
        if let Some(Value::Object(data)) = datasets.get("hero_abilities") {
            for (id, value) in data {
                let name = id.trim_start_matches("npc_dota_hero_");
                definitions.insert(format!("hero_abilities/{name}"), value.clone());
            }
        }
        // Curated aliases override ambiguous display labels from external constants.
        for (kind, name, aliases) in COMMON {
            add(kind, name, name);
            add(kind, name, &name.replace('_', " "));
            for alias in aliases.split('|') {
                add(kind, name, alias);
            }
        }
        let mut terms: Vec<_> = terms.into_iter().collect();
        terms.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        let mut indexed: HashMap<char, Vec<(String, Entity)>> = HashMap::new();
        for (term, entity) in terms {
            if let Some(first) = term.chars().next() {
                indexed.entry(first).or_default().push((term, entity));
            }
        }
        Self {
            terms: indexed,
            definitions,
        }
    }
    pub fn definition(&self, entity: &Entity) -> Option<&Value> {
        self.definitions
            .get(&format!("{}/{}", entity.kind, entity.name))
    }
    pub fn item(&self, name: &str) -> Option<&Value> {
        self.definitions.get(&format!("items/{name}"))
    }
    pub fn mentions(&self, text: &str) -> Vec<Mention> {
        let mut found = Vec::new();
        let mut skip = 0;
        for (start, first) in text.char_indices() {
            if start < skip || text[..start].chars().next_back().is_some_and(word) {
                continue;
            }
            let Some(terms) = self
                .terms
                .get(&first.to_lowercase().next().unwrap_or(first))
            else {
                continue;
            };
            for (term, entity) in terms {
                let end = start + term.len();
                if let Some(candidate) = text.get(start..end)
                    && candidate.to_lowercase() == *term
                    && !text[end..].chars().next().is_some_and(word)
                {
                    found.push(Mention {
                        start,
                        end,
                        entity: entity.clone(),
                    });
                    skip = end;
                    break;
                }
            }
        }
        found
    }
}
fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mentions_are_longest_bounded_and_handle_russian_cases() {
        let catalog = Catalog::load(Path::new("nonexistent-fixtures"));
        let text = "**Дезолятора** и Wraith Band для Снайпера. оптимально.";
        let mentions = catalog.mentions(text);
        assert_eq!(
            mentions
                .iter()
                .map(|m| m.entity.name.as_str())
                .collect::<Vec<_>>(),
            ["desolator", "wraith_band", "sniper"]
        );
        assert_eq!(&text[mentions[0].start..mentions[0].end], "Дезолятора");
        assert!(
            catalog
                .mentions("desolator_recipe птшка неоптимально")
                .is_empty()
        );
    }

    #[test]
    fn common_hero_short_names_resolve_with_and_without_cached_definitions() {
        let directory = tempfile::tempdir().unwrap();
        let heroes = serde_json::json!({
            "6": {"name": "npc_dota_hero_drow_ranger", "localized_name": "Drow Ranger"},
            "42": {"name": "npc_dota_hero_skeleton_king", "localized_name": "Wraith King"}
        });
        std::fs::write(directory.path().join("heroes.json"), heroes.to_string()).unwrap();
        let cached = Catalog::load(directory.path());
        for catalog in [Catalog::builtin(), &cached] {
            let line = "Only Skeleton King and Drow are visible. DROW RANGER’s arrows.";
            let mentions = catalog.mentions(line);
            assert_eq!(
                mentions
                    .iter()
                    .map(|m| (
                        &line[m.start..m.end],
                        m.entity.kind.as_str(),
                        m.entity.name.as_str()
                    ))
                    .collect::<Vec<_>>(),
                [
                    ("Skeleton King", "heroes", "skeleton_king"),
                    ("Drow", "heroes", "drow_ranger"),
                    ("DROW RANGER", "heroes", "drow_ranger")
                ]
            );
            assert!(
                catalog
                    .mentions("drowning, windrow, drow_ranger_frost_arrows, ranger")
                    .is_empty()
            );
        }
        let drow = cached.mentions("Drow").pop().unwrap().entity;
        assert_eq!(cached.definition(&drow), Some(&heroes["6"]));
    }
}
