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
    ($($variant:ident ($key:literal, $icon:literal, $en:literal, $detail_en:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
        pub enum BuildPurpose {
            $(#[serde(rename = $key)] $variant),+
        }
        impl BuildPurpose {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn key(self) -> &'static str { match self { $(Self::$variant => $key),+ } }
            pub fn icon(self) -> &'static str { match self { $(Self::$variant => $icon),+ } }
            pub fn label(self, language: Language) -> &'static str {
                match self { $(Self::$variant => language.text($en)),+ }
            }
            pub fn description(self, language: Language) -> &'static str {
                match self { $(Self::$variant => language.text($detail_en)),+ }
            }
        }
    };
}

build_purposes! {
    SelfBuild("self", "target", "Self",
        "Continue your current inventory and adapt to this match."),
    PhysicalDefense("physical_defense", "gear", "Physical defense",
        "Survive attacks and physical damage."),
    MagicDefense("magic_defense", "drop", "Magic defense",
        "Survive spell damage and enemy disables."),
    Farm("farm", "coins", "Faster farm",
        "Clear creep waves and camps faster."),
    AttackDamage("attack_damage", "sword", "Attack damage",
        "Deal more damage to heroes with regular attacks."),
    SpellDamage("spell_damage", "fire", "Spell damage",
        "Deal more damage with your spells in fights."),
    Pickoff("pickoff", "crosshair", "Pick off heroes",
        "Reach an isolated enemy and finish them before help arrives."),
    Survive("survive", "shield", "Stay alive",
        "Survive enemy focus and stay in the fight."),
    SaveAllies("save_allies", "heart", "Save allies",
        "Keep a focused teammate alive or help them escape."),
    Mobility("mobility", "person-simple-run", "Reposition",
        "Get to a better position or escape pursuit."),
    Initiate("initiate", "lightning", "Start fights",
        "Reach a target first so your team can follow up."),
    Control("control", "hand", "Disable enemies",
        "Stop enemies from escaping, attacking or casting."),
    Push("push", "castle-turret", "Take towers",
        "Pressure towers and turn a won fight into an objective."),
    ProtectChannel("protect_channel", "hourglass", "Protect channels",
        "Keep enemies from interrupting a channeled spell."),
}

impl BuildPurpose {
    pub const SHOP_FOCUSES: &'static [Self] = &[
        Self::SelfBuild,
        Self::AttackDamage,
        Self::SpellDamage,
        Self::PhysicalDefense,
        Self::MagicDefense,
        Self::SaveAllies,
        Self::Control,
        Self::Mobility,
    ];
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
            if purpose != BuildPurpose::SelfBuild {
                assert_ne!(
                    purpose.label(Language::English),
                    purpose.label(Language::Russian)
                );
            }
            assert_ne!(
                purpose.description(Language::English),
                purpose.description(Language::Russian)
            );
        }
    }
}
