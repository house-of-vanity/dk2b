//! A counter takes at most one automatic slot in a build. Hero identity is
//! evidence of a potential ability, not a claim that it is learned or active.
use crate::{
    model::{BuildPurpose, PurchaseOption},
    observed_enemies::Evidence,
    purchase_progress::owned_items,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MKB: &str = "monkey_king_bar";
const NULLIFIER: &str = "nullifier";
const DUST: &str = "dust";
const SENTRY: &str = "ward_sentry";
const HEX: &str = "sheepstick";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mechanic {
    Evasion,
    Invisibility,
    Ethereal,
    Mobility,
}

impl Mechanic {
    fn for_counter(id: &str) -> Option<Self> {
        match id {
            MKB => Some(Self::Evasion),
            NULLIFIER => Some(Self::Ethereal),
            DUST | SENTRY => Some(Self::Invisibility),
            HEX => Some(Self::Mobility),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Pressure {
    Unknown,
    Ordinary,
    High,
    Low,
}

impl Pressure {
    fn observed(kills: Option<i64>, deaths: Option<i64>) -> Self {
        match kills.zip(deaths) {
            Some((k, d)) if k >= 5 && k.saturating_sub(d) >= 3 => Self::High,
            Some((k, d)) if d >= 5 && d.saturating_sub(k) >= 4 => Self::Low,
            Some(_) => Self::Ordinary,
            None => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
struct Threat {
    hero: String,
    mechanic: Mechanic,
    source: &'static str,
    observed_item: bool,
    pressure: Pressure,
    observed_kd: Option<(i64, i64)>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Matchup {
    threats: Vec<Threat>,
    attack_carry_kit: bool,
    owned_attack_items: usize,
    combat_purchase_timing: bool,
    detection_timing: bool,
    own_accuracy: bool,
    own_dispel: bool,
    own_detection: bool,
    ally_accuracy: bool,
    ally_dispel: bool,
    ally_detection: bool,
    own_hex: bool,
    ally_hex: bool,
}

impl Matchup {
    pub fn new(hero: &str, evidence: &Evidence, packet: &Value) -> Self {
        use Mechanic::*;
        let owned: BTreeSet<_> = owned_items(packet).collect();
        let ally_has = |ids: &[&str]| {
            evidence
                .allies
                .values()
                .any(|ally| ids.iter().any(|id| ally.items.contains(*id)))
        };
        let seconds = packet.pointer("/map/clock_time").and_then(Value::as_f64);
        let gold = packet.pointer("/player/gold").and_then(Value::as_u64);
        let owned_attack_items = owned
            .iter()
            .filter(|item| {
                matches!(
                    **item,
                    "bfury"
                        | "butterfly"
                        | "greater_crit"
                        | "lesser_crit"
                        | "desolator"
                        | "satanic"
                        | "maelstrom"
                        | "mjollnir"
                        | "dragon_lance"
                        | "mask_of_madness"
                        | "echo_sabre"
                        | "harpoon"
                        | "diffusal_blade"
                        | "disperser"
                )
            })
            .count();
        let ahead_of_timing = owned_attack_items > 0 && gold.is_some_and(|g| g >= 3000);
        let mut threats = Vec::new();
        for (id, unit) in &evidence.enemies {
            let hero = id.trim_start_matches("npc_dota_hero_");
            let pressure = Pressure::observed(unit.kills, unit.deaths);
            let mut observe = |mechanic, source, observed_item| {
                threats.push(Threat {
                    hero: hero.to_owned(),
                    mechanic,
                    source,
                    observed_item,
                    pressure,
                    observed_kd: unit.kills.zip(unit.deaths),
                })
            };
            let intrinsic = match hero {
                "phantom_assassin" => Some((Evasion, "Immaterial")),
                "windrunner" => Some((Evasion, "Windrun")),
                "riki" => Some((Invisibility, "Cloak and Dagger")),
                "nyx_assassin" => Some((Invisibility, "Vendetta")),
                "bounty_hunter" => Some((Invisibility, "Shadow Walk")),
                "weaver" => Some((Invisibility, "Shukuchi")),
                "necrolyte" => Some((Ethereal, "Ghost Shroud")),
                "antimage" | "queenofpain" => Some((Mobility, "Blink")),
                "puck" => Some((Mobility, "Ethereal Jaunt")),
                _ => None,
            };
            if let Some((kind, name)) = intrinsic {
                observe(kind, name, false);
            }
            for (id, kind, name) in [
                ("butterfly", Evasion, "Butterfly"),
                ("invis_sword", Invisibility, "Shadow Blade"),
                ("silver_edge", Invisibility, "Silver Edge"),
                ("glimmer_cape", Invisibility, "Glimmer Cape"),
                ("ghost", Ethereal, "Ghost Scepter"),
                ("blink", Mobility, "Blink Dagger"),
                ("swift_blink", Mobility, "Swift Blink"),
                ("overwhelming_blink", Mobility, "Overwhelming Blink"),
                ("arcane_blink", Mobility, "Arcane Blink"),
            ] {
                if unit.items.contains(id) && !intrinsic.is_some_and(|(k, _)| k == kind) {
                    observe(kind, name, true);
                }
            }
        }
        Self {
            threats,
            attack_carry_kit: attack_carry_kit(hero),
            owned_attack_items,
            // These times are recommendation thresholds, not game mechanics.
            combat_purchase_timing: seconds
                .is_some_and(|t| t >= 18.0 * 60.0 || (ahead_of_timing && t >= 12.0 * 60.0)),
            detection_timing: seconds.is_some_and(|t| t >= 6.0 * 60.0),
            own_accuracy: owned.contains(MKB) || owned.contains("bloodthorn"),
            own_dispel: owned.contains(NULLIFIER),
            own_detection: [DUST, SENTRY, "gem"].iter().any(|id| owned.contains(id)),
            ally_accuracy: ally_has(&[MKB, "bloodthorn"]),
            ally_dispel: ally_has(&[NULLIFIER]),
            ally_detection: ally_has(&[DUST, SENTRY, "gem"]),
            own_hex: owned.contains(HEX),
            ally_hex: ally_has(&[HEX]),
        }
    }

    pub fn handles_hero(&self, id: &str) -> bool {
        self.threats
            .iter()
            .any(|t| !t.observed_item && t.hero == id.trim_start_matches("npc_dota_hero_"))
    }

    fn score(&self, threat: &Threat, purpose: BuildPurpose) -> Option<i16> {
        let pressure = match threat.pressure {
            Pressure::High => 36,
            Pressure::Low => -55,
            Pressure::Unknown | Pressure::Ordinary => 0,
        };
        let weight = match threat.mechanic {
            Mechanic::Invisibility
                if !self.own_detection && (self.detection_timing || threat.observed_item) =>
            {
                // Confirmed team detection lowers urgency, but proximity and
                // remaining charges are not guaranteed by last-seen contents.
                58 - if self.ally_detection { 26 } else { 0 }
            }
            Mechanic::Evasion | Mechanic::Ethereal if self.combat_purchase_timing => {
                let style_weight = match purpose {
                    BuildPurpose::AttackDamage
                        if self.attack_carry_kit || self.owned_attack_items >= 2 =>
                    {
                        74
                    }
                    BuildPurpose::Farm | BuildPurpose::Pickoff
                        if self.attack_carry_kit && self.owned_attack_items > 0 =>
                    {
                        57
                    }
                    _ => return None,
                };
                match threat.mechanic {
                    Mechanic::Evasion if !self.own_accuracy => {
                        style_weight - if self.ally_accuracy { 7 } else { 0 }
                    }
                    Mechanic::Ethereal if !self.own_dispel => {
                        style_weight - if self.ally_dispel { 25 } else { 6 }
                    }
                    _ => return None,
                }
            }
            Mechanic::Mobility
                if self.combat_purchase_timing
                    && !self.own_hex
                    && matches!(purpose, BuildPurpose::Control | BuildPurpose::Pickoff) =>
            {
                69 - if self.ally_hex { 22 } else { 0 }
            }
            _ => return None,
        };
        Some(weight + pressure + i16::from(threat.observed_item))
    }

    fn ranked(&self, purpose: BuildPurpose) -> Vec<(i16, &Threat)> {
        let mut ranked: Vec<_> = self
            .threats
            .iter()
            .filter_map(|t| self.score(t, purpose).map(|score| (score, t)))
            .collect();
        ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        ranked
    }

    // Rank buckets, identity and source matter to the displayed picks.
    // Changing an unrelated gold figure or going 11/1 -> 12/1 does not.
    pub fn priority_signature(&self, purpose: BuildPurpose) -> Option<String> {
        let mut relevant = Vec::new();
        if purpose == BuildPurpose::SpellDamage
            && self.threats.iter().any(|t| t.mechanic == Mechanic::Evasion)
        {
            relevant.push("spell_ignores_evasion".into());
        }
        for (score, t) in self.ranked(purpose) {
            if score >= 45 || t.pressure == Pressure::Low {
                let key = format!("{}:{}:{score}", t.hero, t.source);
                relevant.push(key);
            }
        }
        (!relevant.is_empty()).then(|| relevant.join("|"))
    }

    pub fn prioritize(
        &self,
        purpose: BuildPurpose,
        picks: &mut Vec<PurchaseOption>,
        shop: &BTreeMap<String, u64>,
        queued: &BTreeSet<String>,
    ) {
        if picks.is_empty() {
            return;
        }
        let ranked = self.ranked(purpose);
        // An attack's Pierce doesn't make spells hit more often. Keep a queued
        // choice, or make the distinction explicit if only two options exist.
        if purpose == BuildPurpose::SpellDamage
            && self.threats.iter().any(|t| t.mechanic == Mechanic::Evasion)
            && let Some(i) = picks.iter().position(|p| p.item == MKB)
        {
            let mut off_style = picks.remove(i);
            if queued.contains(MKB) || picks.len() < 2 {
                off_style.reason =
                    "Only improves attacks against evasion. Your spells already bypass it.".into();
                off_style.reason_ru =
                    "Поможет только атакам. Уклонение не мешает заклинаниям.".into();
                picks.push(off_style);
            }
        }
        // Baseline suggestions against a repeatedly dying opponent are optional.
        // Keep explicit quickbuy choices and a viable pair in a two-item plan.
        for i in (0..picks.len()).rev() {
            let Some(kind) = Mechanic::for_counter(&picks[i].item) else {
                continue;
            };
            let Some((_, source)) = ranked.iter().find(|(_, t)| t.mechanic == kind) else {
                continue;
            };
            if source.pressure != Pressure::Low {
                continue;
            }
            if picks.len() > 2 && !queued.contains(&picks[i].item) {
                picks.remove(i);
            } else {
                let mut optional = picks.remove(i);
                (optional.reason, optional.reason_ru) = source.reason(&optional.item, true);
                picks.push(optional);
            }
        }
        let choice = ranked
            .into_iter()
            .filter(|(score, _)| *score >= 45)
            .find_map(|(_, threat)| {
                counter_candidates(threat.mechanic, purpose)
                    .iter()
                    .filter_map(|id| {
                        shop.get(*id)
                            .filter(|cost| **cost > 0)
                            .map(|cost| (*id, *cost))
                    })
                    .next()
                    .map(|(id, cost)| (threat, id, cost))
            });
        let Some((threat, id, cost)) = choice else {
            return;
        };
        let protected = |p: &PurchaseOption| {
            queued.contains(&p.item)
                || matches!(
                    p.item.as_str(),
                    "boots" | "power_treads" | "phase_boots" | "black_king_bar"
                )
        };
        if !picks.iter().any(|p| p.item == id) && picks.len() >= 3 {
            let Some(i) = picks.iter().rposition(|p| !protected(p)) else {
                return;
            };
            picks.remove(i);
        }
        picks.retain(|p| p.item != id);
        let first = picks.iter().take_while(|p| protected(p)).count();
        let keep_primary = matches!(purpose, BuildPurpose::Farm | BuildPurpose::Pickoff);
        let index = first.max(usize::from(keep_primary)).min(picks.len());
        let (reason, reason_ru) = threat.reason(id, false);
        picks.insert(
            index,
            PurchaseOption {
                item: id.into(),
                cost,
                reason,
                reason_ru,
            },
        );
        // If the model itself also listed multiple counter-items, leave room
        // for the build's main goal. Preserve a pair and every queued choice.
        while picks.len() > 2 {
            let Some(i) = picks.iter().rposition(|p| {
                p.item != id
                    && !protected(p)
                    && Mechanic::for_counter(&p.item)
                        .is_some_and(|kind| self.threats.iter().any(|t| t.mechanic == kind))
            }) else {
                break;
            };
            picks.remove(i);
        }
    }
}

fn counter_candidates(kind: Mechanic, purpose: BuildPurpose) -> &'static [&'static str] {
    match kind {
        Mechanic::Evasion => &[MKB],
        Mechanic::Ethereal => &[NULLIFIER],
        Mechanic::Mobility => &[HEX],
        Mechanic::Invisibility
            if matches!(
                purpose,
                BuildPurpose::SaveAllies | BuildPurpose::ProtectChannel | BuildPurpose::Farm
            ) =>
        {
            &[SENTRY, DUST]
        }
        Mechanic::Invisibility => &[DUST, SENTRY],
    }
}

impl Threat {
    fn reason(&self, counter: &str, optional: bool) -> (String, String) {
        let hero = hero_name(&self.hero);
        let (mechanic, ru) = match self.mechanic {
            Mechanic::Evasion => ("evasion", "уклонения"),
            Mechanic::Invisibility => ("invisibility", "невидимости"),
            Mechanic::Ethereal => ("ethereal protection", "защиты от атак"),
            Mechanic::Mobility => ("escape", "побега"),
        };
        if optional && let Some((k, d)) = self.observed_kd {
            return (
                format!("Situational against {hero}’s {mechanic} at their observed {k}/{d} K/D."),
                format!("По ситуации против {ru} {hero}. У героя {k}/{d} по убийствам и смертям."),
            );
        }
        let src = self.source;
        if self.observed_item {
            return match counter {
                MKB => (
                    format!("{hero} was seen with {src}. Pierce can bypass its evasion."),
                    format!("У {hero} замечен {src}. Атаки смогут игнорировать уклонение."),
                ),
                NULLIFIER => (
                    format!("{hero} was seen with {src}. Dispel its ethereal protection."),
                    format!("У {hero} замечен {src}. Развеивает его защиту от атак."),
                ),
                HEX => (
                    format!("{src} was seen on {hero}. Hex them before they use it."),
                    format!("У {hero} замечен {src}. Примените хекс до прыжка."),
                ),
                SENTRY => (
                    format!("{src} was seen on {hero}. Set detection where you will fight."),
                    format!("У {hero} замечен {src}. Поставьте вард там, где ждёте драку."),
                ),
                _ => (
                    format!("{src} was seen on {hero}. Reveal them nearby if they turn invisible."),
                    format!(
                        "У {hero} замечен {src}. Раскроет героя рядом, если он уйдёт в невидимость."
                    ),
                ),
            };
        }
        match counter {
            MKB => (
                format!("{hero} can evade attacks with {src}. Pierce helps your attacks connect."),
                format!("{src} даёт {hero} уклонение. Атаки получат шанс его игнорировать."),
            ),
            NULLIFIER => (
                format!("Dispel {hero}’s {src} to make them vulnerable to attacks."),
                format!("Развеивает {src}, чтобы по {hero} снова проходили атаки."),
            ),
            HEX => (
                format!("Hex {hero} before they can escape with {src}."),
                format!("Примените хекс к {hero}, пока герой не ушёл с помощью {src}."),
            ),
            SENTRY => (
                format!("{hero} can go invisible. Set detection where your team will fight."),
                format!("{hero} может уйти в невидимость. Поставьте вард в зоне драки."),
            ),
            _ => (
                format!("{hero} can turn invisible with {src}. Reveal them nearby."),
                format!("{hero} может уйти в невидимость с {src}. Раскроет героя рядом."),
            ),
        }
    }
}

fn hero_name(id: &str) -> String {
    match id {
        "windrunner" => "Windranger".into(),
        "necrolyte" => "Necrophos".into(),
        "nevermore" => "Shadow Fiend".into(),
        "skeleton_king" => "Wraith King".into(),
        "obsidian_destroyer" => "Outworld Destroyer".into(),
        "zuus" => "Zeus".into(),
        "antimage" => "Anti-Mage".into(),
        "queenofpain" => "Queen of Pain".into(),
        _ => id
            .split('_')
            .filter_map(|part| {
                let mut chars = part.chars();
                Some(format!(
                    "{}{}",
                    chars.next()?.to_uppercase(),
                    chars.as_str()
                ))
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// Conservative positive examples: these heroes have ordinary-attack scaling
// built into their kits. A ranged attack or the generic Carry role alone is
// insufficient for heroes that carry games primarily with spells.
fn attack_carry_kit(hero: &str) -> bool {
    matches!(
        hero.trim_start_matches("npc_dota_hero_"),
        "sniper"
            | "drow_ranger"
            | "phantom_assassin"
            | "ursa"
            | "troll_warlord"
            | "juggernaut"
            | "sven"
            | "skeleton_king"
            | "life_stealer"
            | "slark"
            | "templar_assassin"
            | "faceless_void"
            | "weaver"
            | "clinkz"
            | "riki"
            | "nevermore"
            | "antimage"
            | "bloodseeker"
            | "slardar"
            | "marci"
            | "monkey_king"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observed_enemies::UnitEvidence;
    use serde_json::json;

    fn unit(kd: Option<(i64, i64)>, items: &[&str]) -> UnitEvidence {
        UnitEvidence {
            kills: kd.map(|v| v.0),
            deaths: kd.map(|v| v.1),
            items: items.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn known(foes: &[(&str, UnitEvidence)]) -> Evidence {
        Evidence {
            enemies: foes
                .iter()
                .map(|(id, u)| (id.to_string(), u.clone()))
                .collect(),
            ..Default::default()
        }
    }

    fn at(minute: i64) -> Value {
        json!({"map":{"clock_time":minute * 60},
        "items":{"slot0":{"name":"item_maelstrom"},"slot1":{"name":"item_power_treads"}}})
    }

    fn priced() -> BTreeMap<String, u64> {
        [
            (MKB, 4910),
            (NULLIFIER, 4500),
            (DUST, 75),
            (SENTRY, 50),
            (HEX, 5200),
        ]
        .into_iter()
        .map(|(id, n)| (id.into(), n))
        .collect()
    }

    fn picks(ids: &[&str]) -> Vec<PurchaseOption> {
        ids.iter()
            .map(|id| PurchaseOption {
                item: id.to_string(),
                reason: "More damage.".into(),
                reason_ru: "Больше урона.".into(),
                cost: 100,
            })
            .collect()
    }

    #[test]
    fn evasive_enemy_matters_to_a_midgame_right_click_build() {
        let evidence = known(&[("phantom_assassin", unit(None, &[]))]);
        let shop = priced();
        let queue = BTreeSet::new();
        for (hero, minute, purpose, wanted) in [
            ("sniper", 20, BuildPurpose::AttackDamage, true),
            ("sniper", 1, BuildPurpose::AttackDamage, false),
            ("sniper", 20, BuildPurpose::SpellDamage, false),
            ("sniper", 20, BuildPurpose::SaveAllies, false),
            ("witch_doctor", 20, BuildPurpose::AttackDamage, false),
        ] {
            let context = Matchup::new(hero, &evidence, &at(minute));
            let mut options = picks(&["mjollnir", "blink", "manta"]);
            context.prioritize(purpose, &mut options, &shop, &queue);
            assert_eq!(
                options[0].item == MKB,
                wanted,
                "{hero}/{minute}/{purpose:?}"
            );
            if wanted {
                assert_eq!(options[0].cost, 4910);
                assert!(
                    options[0].reason.contains("Phantom Assassin")
                        && options[0].reason_ru.contains("уклонение")
                );
            }
        }
        let context = Matchup::new("sniper", &evidence, &at(20));
        let mut options = picks(&[MKB, "kaya", "ultimate_scepter"]);
        context.prioritize(BuildPurpose::SpellDamage, &mut options, &shop, &queue);
        assert_eq!(options.len(), 2);
        assert!(!options.iter().any(|p| p.item == MKB));
        let mut queued = picks(&[MKB, "kaya", "ultimate_scepter"]);
        context.prioritize(
            BuildPurpose::SpellDamage,
            &mut queued,
            &shop,
            &[MKB.into()].into(),
        );
        assert_eq!(queued.last().unwrap().item, MKB);
        assert!(queued.last().unwrap().reason.contains("spells"));
    }

    #[test]
    fn hot_opponents_outrank_unknown_and_counter_changes_as_they_trade_priority() {
        let apply = |pa, riki| {
            let evidence = known(&[
                ("phantom_assassin", unit(pa, &[])),
                ("riki", unit(riki, &[])),
            ]);
            let ctx = Matchup::new("sniper", &evidence, &at(20));
            let mut opts = picks(&["mjollnir", "black_king_bar", "blink"]);
            ctx.prioritize(
                BuildPurpose::AttackDamage,
                &mut opts,
                &priced(),
                &Default::default(),
            );
            (
                opts[0].item.clone(),
                ctx.priority_signature(BuildPurpose::AttackDamage),
            )
        };
        let one = apply(Some((8, 1)), None);
        let two = apply(Some((9, 1)), None);
        let three = apply(None, Some((8, 1)));
        assert_eq!(one.0, MKB);
        assert_eq!(one, two);
        assert_eq!(three.0, DUST);
        assert_ne!(one.1, three.1);
        let losing = known(&[("riki", unit(Some((0, 8)), &[]))]);
        let ctx = Matchup::new("sniper", &losing, &at(20));
        let mut opts = picks(&[DUST, "kaya", "blink"]);
        ctx.prioritize(
            BuildPurpose::SpellDamage,
            &mut opts,
            &priced(),
            &Default::default(),
        );
        assert_eq!(opts.len(), 2);
        assert!(!opts.iter().any(|p| p.item == DUST));
        let mut opts = picks(&[DUST, "blink"]);
        ctx.prioritize(
            BuildPurpose::SpellDamage,
            &mut opts,
            &priced(),
            &[DUST.into()].into(),
        );
        assert_eq!(opts[1].item, DUST);
        assert!(
            opts[1].reason_ru.contains("0/8") && opts[1].reason_ru.contains("невидимости Riki")
        );
    }

    #[test]
    fn observed_equipment_and_specific_abilities_contribute_independent_threats() {
        for (hero, items, purpose, expected, ru_source) in [
            (
                "lina",
                vec!["butterfly"],
                BuildPurpose::AttackDamage,
                MKB,
                "Butterfly",
            ),
            (
                "windrunner",
                vec![],
                BuildPurpose::AttackDamage,
                MKB,
                "Windrun",
            ),
            (
                "necrolyte",
                vec![],
                BuildPurpose::AttackDamage,
                NULLIFIER,
                "Ghost Shroud",
            ),
            (
                "lion",
                vec!["ghost"],
                BuildPurpose::AttackDamage,
                NULLIFIER,
                "Ghost Scepter",
            ),
            (
                "lina",
                vec!["invis_sword"],
                BuildPurpose::SpellDamage,
                DUST,
                "Shadow Blade",
            ),
            (
                "riki",
                vec![],
                BuildPurpose::SaveAllies,
                SENTRY,
                "невидимость",
            ),
            ("queenofpain", vec![], BuildPurpose::Control, HEX, "Blink"),
            (
                "lion",
                vec!["blink"],
                BuildPurpose::Control,
                HEX,
                "Blink Dagger",
            ),
        ] {
            let ctx = Matchup::new("sniper", &known(&[(hero, unit(None, &items))]), &at(20));
            let mut opts = picks(&["maelstrom", "blink"]);
            ctx.prioritize(purpose, &mut opts, &priced(), &Default::default());
            assert_eq!(opts[0].item, expected);
            assert!(opts[0].reason_ru.contains(ru_source));
            if !items.is_empty() {
                assert!(opts[0].reason.contains("seen"))
            }
        }
        let evidence = known(&[("necrolyte", unit(Some((12, 0)), &[]))]);
        let ctx = Matchup::new("sniper", &evidence, &at(25));
        assert_eq!(ctx.priority_signature(BuildPurpose::SpellDamage), None);
    }

    #[test]
    fn local_and_team_coverage_costs_and_queues_constrain_the_recommendation() {
        let mut evidence = known(&[("riki", unit(None, &[]))]);
        evidence
            .allies
            .insert("phantom_assassin".into(), unit(Some((15, 0)), &["gem"]));
        let ctx = Matchup::new("sniper", &evidence, &at(25));
        let mut opts = picks(&["mjollnir", "blink"]);
        ctx.prioritize(
            BuildPurpose::AttackDamage,
            &mut opts,
            &priced(),
            &Default::default(),
        );
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].item, "mjollnir");
        evidence.allies.clear();
        let ctx = Matchup::new("sniper", &evidence, &at(25));
        let mut shop = priced();
        shop.remove(DUST);
        ctx.prioritize(
            BuildPurpose::AttackDamage,
            &mut opts,
            &shop,
            &Default::default(),
        );
        assert_eq!(opts[0].item, SENTRY);
        let mut raw = at(25);
        raw["items"]["slot2"] = json!({"name":"item_dust","charges":1});
        let ctx = Matchup::new("sniper", &evidence, &raw);
        assert_eq!(ctx.priority_signature(BuildPurpose::AttackDamage), None);
        let pa = known(&[("phantom_assassin", unit(None, &[]))]);
        let ctx = Matchup::new("sniper", &pa, &at(25));
        let mut opts = picks(&["blink", "mjollnir", "skadi"]);
        ctx.prioritize(
            BuildPurpose::AttackDamage,
            &mut opts,
            &priced(),
            &["blink".into(), "mjollnir".into(), "skadi".into()].into(),
        );
        assert_eq!(opts, picks(&["blink", "mjollnir", "skadi"]));
        let mut shop = priced();
        shop.remove(MKB);
        ctx.prioritize(
            BuildPurpose::AttackDamage,
            &mut opts,
            &shop,
            &Default::default(),
        );
        assert_eq!(opts, picks(&["blink", "mjollnir", "skadi"]));
        let mut opts = picks(&[MKB, "mjollnir", MKB]);
        ctx.prioritize(
            BuildPurpose::AttackDamage,
            &mut opts,
            &priced(),
            &Default::default(),
        );
        assert_eq!(opts.iter().filter(|p| p.item == MKB).count(), 1);
    }
}
