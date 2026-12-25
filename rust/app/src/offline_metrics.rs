//! Adapt the source2-demo combat log to the shared replay analytics contract.
//! IMPORTANT: the replay observer must request `Interests::STRING_TABLE_STATE` in
//! addition to `COMBAT_LOG_ENTRIES`. Without it source2-demo 0.7.1 loses ability
//! names as new CombatLogNames rows arrive. Verified 1089/1089 hero ability names
//! and 775/775 item names in a real replay with the string-table interest.
use dota_review::offline_stats::{CombatEvent, EventKind, ObjectiveKind, OfflineStatsCollector};
use source2_demo::{prelude::CombatLogEntry, proto::DotaCombatlogTypes as Kind};

pub(crate) fn observe(collector: &mut OfflineStatsCollector, clock: f64, entry: &CombatLogEntry) {
    let is_hero = |name: &&str| dota_review::hero_identity::hero(name).is_some();
    let illusion = entry.is_attacker_illusion().unwrap_or(false);
    let attacker = entry
        .attacker_name()
        .ok()
        .filter(is_hero)
        .filter(|_| !illusion);
    // Damage and modifiers can be emitted by another controlled unit; only
    // accept a secondary source when the combat log literally names a hero.
    let attribution = attacker.or_else(|| {
        (!illusion)
            .then(|| entry.damage_source_name().ok().filter(is_hero))
            .flatten()
    });
    let target = entry
        .target_name()
        .ok()
        .filter(|_| !entry.is_target_illusion().unwrap_or(false));
    let source_team = entry
        .attacker_team()
        .ok()
        .and_then(|v| u8::try_from(v).ok())
        .filter(|t| *t == 2 || *t == 3);
    let target_team = entry
        .target_team()
        .ok()
        .and_then(|v| u8::try_from(v).ok())
        .filter(|t| *t == 2 || *t == 3);
    let named = |s: &&str| !s.is_empty() && *s != "dota_unknown" && *s != "null";
    let inflictor = entry.inflictor_name().ok().filter(named);
    let target_hero = entry
        .is_target_hero()
        .unwrap_or_else(|_| target.is_some_and(|s| dota_review::hero_identity::hero(s).is_some()))
        && !entry.is_target_illusion().unwrap_or(false);
    let mut send = |kind, source, target, name, amount, damage_type| {
        collector.observe_event(
            clock,
            CombatEvent {
                kind,
                source,
                source_team,
                target,
                target_team,
                name,
                amount,
                damage_type,
            },
        )
    };
    let value = entry.value().ok().map(f64::from);
    match entry.r#type() {
        Kind::DotaCombatlogDamage => {
            if target_hero {
                send(
                    EventKind::HeroDamage,
                    attribution,
                    target,
                    inflictor,
                    value,
                    entry.damage_type().ok(),
                );
            } else if entry.is_target_building().unwrap_or(false) {
                send(
                    EventKind::BuildingDamage,
                    attribution,
                    target,
                    inflictor,
                    value,
                    entry.damage_type().ok(),
                );
            }
        }
        Kind::DotaCombatlogHeal if target_hero => send(
            EventKind::HeroHealing,
            attribution,
            target,
            inflictor,
            value,
            None,
        ),
        // A modifier removal reports elapsed duration and resolves indefinite
        // stuns (e.g. hooks). Count durations only on removal, flags on add.
        Kind::DotaCombatlogModifierRemove if target_hero => {
            for (kind, duration) in [
                (EventKind::Stun, entry.stun_duration().ok()),
                (EventKind::Slow, entry.slow_duration().ok()),
            ] {
                if let Some(duration) = duration.filter(|v| *v != 0.) {
                    let elapsed = entry.modifier_elapsed_duration().ok().filter(|v| *v > 0.);
                    let actual = if duration < 0. {
                        elapsed
                    } else {
                        Some(elapsed.map_or(duration, |v| v.min(duration)))
                    };
                    if let Some(t) = actual {
                        send(
                            kind,
                            attribution,
                            target,
                            inflictor,
                            Some(f64::from(t)),
                            None,
                        );
                    }
                }
            }
        }
        Kind::DotaCombatlogModifierAdd if target_hero => {
            if entry.silence_modifier().unwrap_or(false) {
                send(
                    EventKind::Silence,
                    attribution,
                    target,
                    inflictor,
                    None,
                    None,
                );
            }
            if entry.root_modifier().unwrap_or(false) {
                send(EventKind::Root, attribution, target, inflictor, None, None);
            }
        }
        Kind::DotaCombatlogAbility if attacker.is_some() => {
            send(
                EventKind::AbilityCast,
                attacker,
                target,
                inflictor,
                None,
                None,
            );
        }
        Kind::DotaCombatlogItem if attacker.is_some() => {
            send(
                EventKind::ItemUse,
                attacker,
                target,
                inflictor.filter(|s| s.starts_with("item_")),
                None,
                None,
            );
        }
        Kind::DotaCombatlogPurchase
            if target.as_ref().is_some_and(is_hero) || attacker.is_some() =>
        {
            // Purchase records identify the buyer in target_name and the item
            // string-table index in value (verified against actual demo).
            send(
                EventKind::Purchase,
                None,
                target.or(attacker),
                entry
                    .value_name()
                    .ok()
                    .filter(|s| s.starts_with("item_"))
                    .or(inflictor.filter(|s| s.starts_with("item_"))),
                None,
                None,
            );
        }
        Kind::DotaCombatlogTeamBuildingKill => send(
            EventKind::Objective(ObjectiveKind::Building),
            attacker,
            target,
            inflictor,
            None,
            None,
        ),
        Kind::DotaCombatlogDeath => {
            if target_hero {
                send(
                    EventKind::HeroDeath,
                    attribution,
                    target,
                    inflictor,
                    None,
                    None,
                );
            } else if target.is_some() {
                send(
                    EventKind::UnitDeath,
                    attribution,
                    target,
                    inflictor,
                    None,
                    None,
                );
            }
            if target.is_some_and(|s| s == "npc_dota_roshan") {
                send(
                    EventKind::Objective(ObjectiveKind::Roshan),
                    attacker,
                    target,
                    None,
                    None,
                    None,
                );
            }
        }
        Kind::DotaCombatlogGold => send(
            EventKind::GoldGain,
            attacker,
            target,
            None,
            value,
            entry.gold_reason().ok(),
        ),
        Kind::DotaCombatlogXp => send(
            EventKind::XpGain,
            attacker,
            target,
            None,
            value,
            entry.xp_reason().ok(),
        ),
        Kind::DotaCombatlogAegisTaken => send(
            EventKind::Objective(ObjectiveKind::Aegis),
            attacker.or(target),
            None,
            inflictor,
            None,
            None,
        ),
        Kind::DotaCombatlogFirstBlood => send(
            EventKind::Objective(ObjectiveKind::FirstBlood),
            attacker,
            target,
            None,
            None,
            None,
        ),
        Kind::DotaCombatlogPickupRune => send(
            EventKind::Objective(ObjectiveKind::Rune),
            attacker.or(target),
            None,
            None,
            None,
            None,
        ),
        Kind::DotaCombatlogBuyback => send(
            EventKind::Objective(ObjectiveKind::Buyback),
            attacker.or(target),
            None,
            None,
            None,
            None,
        ),
        Kind::DotaCombatlogNeutralCampStack => send(
            EventKind::Objective(ObjectiveKind::CampStack),
            attacker.or(target),
            None,
            None,
            None,
            None,
        ),
        _ => {}
    }
}
