use serde_json::{Value, json};

// Small, reviewable, patch-independent guidance; mechanics remain in versioned constants.
const PRINCIPLES: &[(&str, &[&str], &str)] = &[
    (
        "items",
        &[
            "куп",
            "собр",
            "предмет",
            "билд",
            "購入",
            "買",
            "アイテム",
            "ビルド",
            "装備",
            "item",
            "build",
            "band",
            "бенд",
            "брейс",
        ],
        "Выбор предмета: сравни пользу для роли и выбранного билда с угрозой в этом матче. Для цели закупки важен тайминг. Детали рецепта и текущий бюджет нужны при вопросе о самой покупке.",
    ),
    (
        "position",
        &[
            "пози",
            "умира",
            "смерт",
            "драк",
            "fight",
            "position",
            "снайпер",
            "sniper",
        ],
        "Позиционирование: оцени угрозы сближения и контроля только по известным данным. Для героя дальней атаки сохраняй безопасную дистанцию, путь отхода и прикрытие союзников. Отсутствие врага в наблюдениях не означает безопасность. Не утверждай наличие обзора, врагов рядом или готовность союзных способностей без данных.",
    ),
    (
        "economy",
        &["фарм", "золот", "тайминг", "farm", "gold", "лини", "lane"],
        "Экономика: сравнивай изменения золота, добиваний и смертей на интервале, а не один GPM со стандартом для всех ролей. Потраченные деньги уменьшают текущее золото без потери общего прогресса. Без роли, состояния линии и карты не предписывай конкретный маршрут фарма.",
    ),
    (
        "objectives",
        &["рош", "баш", "пуш", "rosh", "push", "tower", "карт"],
        "Цели: преимущество после драки можно конвертировать в безопасную цель, обзор или фарм. Выбор зависит от живых героев, ресурсов, положения волн и видимости. Если этих данных нет, дай условную рекомендацию, а не утверждение, что Рошан или башня доступны.",
    ),
];

const ALIASES: &[(&str, &str)] = &[
    ("кроба", "death_prophet"),
    ("дп", "death_prophet"),
    ("death prophet", "death_prophet"),
    ("снайпер", "sniper"),
    ("снапер", "sniper"),
    ("снайп", "sniper"),
    ("пт", "power_treads"),
    ("power treads", "power_treads"),
    ("фазы", "phase_boots"),
    ("phase boots", "phase_boots"),
    ("бкб", "black_king_bar"),
    ("bkb", "black_king_bar"),
    ("black king bar", "black_king_bar"),
    ("врайс банд", "wraith_band"),
    ("врайс бенд", "wraith_band"),
    ("wraith band", "wraith_band"),
    ("аганим", "ultimate_scepter"),
    ("aghs", "ultimate_scepter"),
    ("линза", "aether_lens"),
    ("aether lens", "aether_lens"),
    ("дагер", "blink"),
    ("blink dagger", "blink"),
    ("форстаф", "force_staff"),
];

pub fn canonical(input: &str) -> String {
    let catalog = crate::entities::Catalog::builtin();
    if let Some(mention) = catalog
        .mentions(input)
        .into_iter()
        .find(|m| m.start == 0 && m.end == input.len())
    {
        return mention.entity.name;
    }
    let key = input.to_lowercase().replace(['_', '-'], " ");
    let key = key
        .trim_start_matches("npc dota hero ")
        .trim_start_matches("item ")
        .trim();
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, name)| (*name).to_owned())
        .unwrap_or_else(|| key.replace(' ', "_"))
}

pub fn retrieval(question: &str, context: &Value, catalog: &crate::entities::Catalog) -> Value {
    let q = question.to_lowercase();
    let mut names = Vec::<String>::new();
    for mention in catalog.mentions(question) {
        if !names.contains(&mention.entity.name) {
            names.push(mention.entity.name);
        }
    }
    let question_names = names.clone();
    if let Some(hero) = context.pointer("/state/hero/name").and_then(Value::as_str) {
        let hero = canonical(hero);
        if !names.contains(&hero) {
            names.push(hero);
        }
    }
    // Ownership is already in the snapshot. Include full item descriptions only
    // when named in the question; a component in a slot is not the suggested build.
    names.truncate(5);
    let principles: Vec<Value> = PRINCIPLES
        .iter()
        .filter(|(_, terms, _)| terms.iter().any(|t| q.contains(t)))
        .take(3)
        .map(|(id, _, text)| json!({"id":id,"text":text}))
        .collect();
    json!({"version":2,"kind":"curated conditional guidance, not patch mechanics or meta statistics","principles":principles,"entity_names":names,"question_entities":question_names})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_have_word_boundaries_and_question_priority() {
        let c = json!({"state":{"hero":{"name":"npc_dota_hero_sniper"},"items":{"slot0":{"name":"item_boots"}}}});
        let r = retrieval(
            "Купить второй Wraith Band против кробы?",
            &c,
            crate::entities::Catalog::builtin(),
        );
        assert!(
            r["entity_names"]
                .as_array()
                .unwrap()
                .contains(&json!("wraith_band"))
        );
        assert!(
            !retrieval(
                "оптимально",
                &json!({}),
                crate::entities::Catalog::builtin()
            )["entity_names"]
                .as_array()
                .unwrap()
                .contains(&json!("power_treads"))
        );
        assert_eq!(canonical("item_black_king_bar"), "black_king_bar");
        assert!(!r["principles"].as_array().unwrap().is_empty());
    }
}
