//! Match literal game-constant labels at presentation time. Entity names and IDs
//! stay in their original form for lookups, tool calls and the icon cache.
use crate::entities::Entity;
use crate::i18n::Language;
use std::{collections::HashMap, sync::LazyLock};

// Valve's paired property names, extracted from Dota 2 client version 6997 using
// scripts/extract_stat_labels.py. The catalog never changes numeric game data.
static STAT_LABELS: LazyLock<HashMap<&'static str, (&'static str, &'static str)>> =
    LazyLock::new(|| {
        include_str!("../../assets/stat_labels.tsv")
            .lines()
            .filter_map(|line| {
                let (key, text) = line.split_once('\t')?;
                Some((key, text.split_once('\t')?))
            })
            .collect()
    });

fn russian(english: &str) -> Option<&'static str> {
    Some(match english.trim().to_ascii_lowercase().as_str() {
        "primary attribute" => "Основной атрибут",
        "attack type" => "Тип атаки",
        "activation" => "Применение",
        "affects" => "Цели",
        "damage type" => "Тип урона",
        "pierces debuff immunity" => "Сквозь невосприимчивость к эффектам",
        "dispellable" => "Можно развеять",
        "melee" => "Ближний бой",
        "ranged" => "Дальний бой",
        "universal" => "Универсальный",
        "active" => "Активная",
        "passive" => "Пассивная",
        "toggle" => "Переключаемая",
        "channeled" => "Прерываемая",
        "autocast" => "Автоприменение",
        "attack modifier" => "Модификатор атаки",
        "hidden" => "Скрытая",
        "aoe" => "По области",
        "unit target" => "На существо",
        "no target" => "Без цели",
        "point target" => "На точку",
        "instant cast" => "Мгновенно",
        "magical" => "Магический",
        "physical" => "Физический",
        "pure" => "Чистый",
        "friendly" => "Союзники",
        "enemy" => "Противники",
        "both" => "Союзники и противники",
        "yes" => "Да",
        "no" | "cannot be dispelled" => "Нет",
        "strong dispels only" => "Только сильное развеивание",
        "strength" => "Сила",
        "agility" => "Ловкость",
        "intelligence" | "intellect" => "Интеллект",
        "all attributes" | "all stats" => "Все атрибуты",
        "selected attribute" => "Выбранный атрибут",
        "secondary stats" => "Дополнительные атрибуты",
        "base armor" => "Базовая броня",
        "armor" => "Броня",
        "armor reduction" | "corruption armor" => "Снижение брони",
        "base health" => "Базовое здоровье",
        "base mana" => "Базовая мана",
        "base attack time" => "Интервал атак",
        "base attack damage" => "Базовый урон атаки",
        "attack damage" => "Урон атаки",
        "base damage" => "Базовый урон",
        "damage" | "damage pct" => "Урон",
        "max damage" => "Максимальный урон",
        "min damage" => "Минимальный урон",
        "damage reduction" => "Снижение урона",
        "incoming damage" => "Входящий урон",
        "outgoing damage" => "Исходящий урон",
        "damage interval" => "Интервал урона",
        "damage delay" => "Задержка урона",
        "damage per second" | "dps" => "Урон в секунду",
        "bonus damage" => "Дополнительный урон",
        "bonus damage threshold" => "Порог дополнительного урона",
        "crit chance" => "Шанс критического удара",
        "crit multiplier" | "crit damage" => "Критический урон",
        "block chance" => "Шанс блока",
        "proc chance" => "Шанс срабатывания",
        "magic damage attack" | "magic attack damage" => "Магический урон атаки",
        "creep damage pct" => "Урон по крипам",
        "burn damage" => "Урон от горения",
        "shrapnel damage" => "Урон Shrapnel",
        "nova damage" => "Урон Crystal Nova",
        "headshot chance" => "Шанс Headshot",
        "spell damage reduction" => "Снижение урона заклинаний",
        "attack speed" => "Скорость атаки",
        "attack speed slow" | "attackspeed slow" => "Замедление атаки",
        "attack range" => "Дальность атаки",
        "active attack range bonus" => "Дальность атаки при активации",
        "passive attack range bonus" => "Пассивная дальность атаки",
        "attack range (melee only)" => "Дальность атаки в ближнем бою",
        "attack range (ranged only)" => "Дальность атаки в дальнем бою",
        "attack range (melee & ranged)" => "Дальность атаки",
        "aura bonus attack range (ranged only)" => "Аура дальности атаки дальнего боя",
        "move speed" | "movement speed" | "movespeed" | "movement speed pct" => {
            "Скорость передвижения"
        }
        "move speed (melee heroes)" => "Скорость героев ближнего боя",
        "move speed (ranged heroes)" => "Скорость героев дальнего боя",
        "speed" => "Скорость",
        "projectile speed" => "Скорость снаряда",
        "attack projectile speed" => "Скорость снаряда атаки",
        "spread speed" => "Скорость распространения",
        "attack animation speed" => "Скорость анимации атаки",
        "range" => "Дальность",
        "radius" | "effect radius" => "Радиус",
        "area of effect" => "Область действия",
        "impact radius" => "Радиус попадания",
        "start radius" => "Начальный радиус",
        "end radius" => "Конечный радиус",
        "aura radius" => "Радиус ауры",
        "vision radius" => "Радиус обзора",
        "bonus night vision" => "Дополнительный ночной обзор",
        "bonus vision" => "Дополнительный обзор",
        "duration" | "abilityduration" => "Длительность",
        "max duration" => "Максимальная длительность",
        "debuff duration" => "Длительность ослабления",
        "buff duration" => "Длительность усиления",
        "stun duration" => "Длительность оглушения",
        "slow duration" => "Длительность замедления",
        "silence duration" => "Длительность безмолвия",
        "knockback duration" => "Длительность отбрасывания",
        "knockback distance" => "Дальность отбрасывания",
        "knockback resistance" => "Сопротивление отбрасыванию",
        "vision duration" => "Длительность обзора",
        "physical barrier duration" => "Длительность физического барьера",
        "summon duration" => "Время жизни призванных существ",
        "illusion duration" | "image duration" => "Время жизни иллюзий",
        "image damage" => "Урон иллюзий",
        "image damage taken" => "Урон по иллюзиям",
        "burn duration" => "Длительность горения",
        "linger duration" => "Остаточное действие",
        "hero duration" => "Длительность на героях",
        "creep duration" => "Длительность на крипах",
        "fade time" => "Уход в невидимость",
        "windwalk duration" => "Длительность невидимости",
        "windwalk movement speed" => "Скорость в невидимости",
        "windwalk bonus damage" => "Урон из невидимости",
        "cast range" | "abilitycastrange" => "Дальность применения",
        "enemy cast range" => "Дальность на противника",
        "aura bonus cast range" => "Аура дальности применения",
        "cast point" | "abilitycastpoint" => "Время до применения",
        "cast speed bonus" => "Скорость применения",
        "abilitychanneltime" | "channel time" => "Время поддержания",
        "charge restore" | "charge restore time" => "Восстановление заряда",
        "charges" => "Заряды",
        "max charges" => "Максимум зарядов",
        "cooldown" => "Перезарядка",
        "cooldown reduction" => "Сокращение перезарядки",
        "cooldown reduction on kill" => "Сокращение перезарядки за убийство",
        "blink range" => "Дальность прыжка",
        "blink damage cooldown" => "Перезарядка после урона",
        "blink range clamp" => "Дальность прыжка при превышении",
        "distance" => "Расстояние",
        "max distance" => "Максимальная дальность",
        "break distance" => "Дальность разрыва",
        "bounce range" => "Дальность отскока",
        "bounce bonus damage" => "Урон за отскок",
        "slow" => "Замедление",
        "movement slow" | "movespeed slow" | "slow movement speed" => "Замедление передвижения",
        "slow (melee)" => "Замедление в ближнем бою",
        "slow (range)" => "Замедление в дальнем бою",
        "slow resistance" => "Сопротивление замедлению",
        "status resistance" => "Сопротивление эффектам",
        "magic resistance" | "magic resist" => "Сопротивление магии",
        "forced movement reduction" => "Снижение принудительного перемещения",
        "mana" => "Мана",
        "max mana" => "Максимум маны",
        "mana regeneration" | "mana regen" => "Восстановление маны",
        "aura mana regen" => "Восстановление маны аурой",
        "mana restore" => "Пополнение маны",
        "mana cost" => "Расход маны",
        "mana cost/mana loss reduction" => "Снижение расхода и потерь маны",
        "manacost reduction" => "Снижение расхода маны",
        "mana regen amplification" => "Усиление восстановления маны",
        "mana regen multiplier" => "Множитель восстановления маны",
        "health" => "Здоровье",
        "health regeneration" | "health regen" | "hp regen" => "Регенерация здоровья",
        "health restoration" | "heal" => "Лечение",
        "max health regen" => "Максимальная регенерация здоровья",
        "max health increase" => "Прибавка к максимуму здоровья",
        "health penalty" => "Штраф к здоровью",
        "lifesteal" => "Вампиризм",
        "spell lifesteal" => "Вампиризм заклинаниями",
        "spell amplification" | "spell amp" => "Усиление заклинаний",
        "health regen and lifesteal amp" => "Усиление регенерации и вампиризма",
        "aura health regen" => "Регенерация здоровья аурой",
        "evasion" => "Уклонение",
        "gpm bonus" => "Бонус золота в минуту",
        "scan cooldown reduction" => "Сокращение перезарядки сканирования",
        "town portal scroll cooldown" => "Перезарядка Town Portal Scroll",
        "town portal scroll channel time" => "Время применения Town Portal Scroll",
        "observer vision range" => "Дальность обзора Observer Ward",
        "observer duration (minutes)" => "Длительность Observer Ward (мин)",
        "sentry duration (minutes)" => "Длительность Sentry Ward (мин)",
        "sentry true sight range" => "Дальность обнаружения Sentry Ward",
        "primary stat" => "Основной атрибут",
        "max stacks" => "Максимум эффектов",
        "stack duration" => "Длительность эффекта",
        "attack factor" | "attack effectiveness" => "Коэффициент урона атаки",
        "buff" => "Усиление",
        "debuff" => "Ослабление",
        "count" => "Количество",
        "chance" => "Шанс",
        "chance to cast" => "Шанс применения",
        "charge" => "Заряд",
        "leap" => "Прыжок",
        "delay" => "Задержка",
        "time" => "Время",
        "bonus" => "Бонус",
        "creep" => "Крип",
        "hero" => "Герой",
        "attack" => "Атака",
        "hit" => "Попадание",
        "stun" => "Оглушение",
        "silence" => "Безмолвие",
        "reduction" => "Снижение",
        "critical" | "crit" => "Критический удар",
        "mana burn" => "Сжигание маны",
        "resistance" | "resist" => "Сопротивление",
        "duration increase" => "Увеличение длительности",
        _ => return None,
    })
}

pub(super) fn translate(language: Language, value: &str) -> &str {
    match language {
        Language::English => value,
        Language::Russian => russian(value).unwrap_or(value),
    }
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
    let path = format!("{prefix}{}/{key}", entity.name);
    if let Some(&(en, ru)) = STAT_LABELS
        .get(path.as_str())
        .or_else(|| STAT_LABELS.get(key))
    {
        return language.pick(en, ru).into();
    }
    if language == Language::English {
        return english.into();
    }
    let label = english.trim_start_matches(['-', ' ']);
    if let Some(name) = russian(label) {
        return name.into();
    }
    let key = key.replace('_', " ");
    let bare = key
        .strip_prefix("bonus ")
        .or_else(|| key.strip_suffix(" bonus"))
        .unwrap_or(&key);
    if let Some(name) = russian(bare) {
        return name.into();
    }
    // The catalog is patch-dependent. Preserve the full provider label for new
    // or hero-specific mechanics until a precise translation is available.
    english.into()
}
