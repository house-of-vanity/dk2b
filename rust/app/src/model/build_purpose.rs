use crate::i18n::Language;
use serde::{Deserialize, Serialize};

pub(super) fn optional_purpose<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BuildPurpose>, D::Error> {
    let key = Option::<String>::deserialize(deserializer)?;
    Ok(BuildPurpose::ALL
        .iter()
        .copied()
        .find(|purpose| Some(purpose.key()) == key.as_deref()))
}

// The planner, durable IDs and both presentations share the same vocabulary.
// Adding a goal requires its icon and both user-facing translations.
macro_rules! build_purposes {
    ($($variant:ident ($key:literal, $icon:literal, $en:literal, $ru:literal,
                       $detail_en:literal, $detail_ru:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
        pub enum BuildPurpose {
            $(#[serde(rename = $key)] $variant),+
        }
        impl BuildPurpose {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn key(self) -> &'static str { match self { $(Self::$variant => $key),+ } }
            pub fn icon(self) -> &'static str { match self { $(Self::$variant => $icon),+ } }
            pub fn label(self, language: Language) -> &'static str {
                match self { $(Self::$variant => language.pick($en, $ru)),+ }
            }
            pub fn description(self, language: Language) -> &'static str {
                match self { $(Self::$variant => language.pick($detail_en, $detail_ru)),+ }
            }
        }
    };
}

build_purposes! {
    Farm("farm", "coins", "Faster farm", "Ускорить фарм",
        "Clear creep waves and camps faster.", "Быстрее зачищать волны крипов и лесные лагеря."),
    AttackDamage("attack_damage", "sword", "Attack damage", "Урон с руки",
        "Deal more damage to heroes with regular attacks.", "Наносить больше урона героям обычными атаками."),
    SpellDamage("spell_damage", "fire", "Spell damage", "Урон заклинаний",
        "Deal more damage with your spells in fights.", "Усилить урон своих заклинаний в драке."),
    Pickoff("pickoff", "crosshair", "Pick off heroes", "Ловить по одному",
        "Reach an isolated enemy and finish them before help arrives.", "Добраться до одиночной цели и убить её до подхода помощи."),
    Survive("survive", "shield", "Stay alive", "Выживаемость",
        "Survive enemy focus and stay in the fight.", "Пережить фокус противника и продолжить драку."),
    SaveAllies("save_allies", "heart", "Save allies", "Спасать союзников",
        "Keep a focused teammate alive or help them escape.", "Спасти союзника под фокусом или помочь ему отойти."),
    Mobility("mobility", "person-simple-run", "Reposition", "Смена позиции",
        "Get to a better position or escape pursuit.", "Занять выгодную позицию или уйти от погони."),
    Initiate("initiate", "lightning", "Start fights", "Начинать драку",
        "Reach a target first so your team can follow up.", "Первым добраться до цели, чтобы команда успела атаковать."),
    Control("control", "hand", "Disable enemies", "Контроль",
        "Stop enemies from escaping, attacking or casting.", "Помешать врагам уйти, атаковать или применить способность."),
    Push("push", "castle-turret", "Take towers", "Сносить башни",
        "Pressure towers and turn a won fight into an objective.", "Давить на башни и сносить их после удачной драки."),
    ProtectChannel("protect_channel", "hourglass", "Protect channels", "Защитить каст",
        "Keep enemies from interrupting a channeled spell.", "Дать произнести поддерживаемое заклинание до конца."),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn every_purpose_has_a_unique_glyph_id_and_translations() {
        let mut glyphs = HashSet::new();
        for &purpose in BuildPurpose::ALL {
            let glyph = crate::phosphor::glyph(purpose.icon());
            assert!(!glyph.is_empty() && glyphs.insert(glyph));
            assert_eq!(serde_json::to_value(purpose).unwrap(), purpose.key());
            assert_ne!(
                purpose.label(Language::English),
                purpose.label(Language::Russian)
            );
            assert_ne!(
                purpose.description(Language::English),
                purpose.description(Language::Russian)
            );
        }
    }
}
