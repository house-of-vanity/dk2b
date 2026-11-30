use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Buyback {
    Available,
    Unavailable,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Death {
    pub respawn_seconds: Option<u32>,
    pub buyback: Buyback,
    pub after_buyback: bool,
}

pub(crate) const BUYBACK_LIFE: &str = "dk2b_buyback_deaths";

/// The death counter identifies the life purchased by a buyback. A cooldown
/// alone may also belong to an earlier life after a normal respawn.
pub(crate) fn observe_life(old: &Value, next: &mut Value) {
    let Some(deaths) = next["player"]["deaths"].as_u64() else {
        return;
    };
    let Some(alive) = next["hero"]["alive"].as_bool() else {
        return;
    };
    let previous = &old["hero"];
    let cd = nonnegative(&next["hero"]["buyback_cooldown"]);
    let bought = alive
        && previous["alive"] == false
        && old["player"]["deaths"].as_u64() == Some(deaths)
        && cd
            .zip(nonnegative(&previous["buyback_cooldown"]))
            .is_some_and(|(now, before)| now > before && now > 0.);
    let anchor = if bought {
        Some(deaths)
    } else {
        previous[BUYBACK_LIFE].as_u64().filter(|&n| {
            if alive {
                deaths == n && cd != Some(0.)
            } else {
                n.checked_add(1) == Some(deaths)
                    && (cd.is_some_and(|s| s > 0.) || previous["alive"] == false)
            }
        })
    };
    if let Some(n) = anchor {
        next["hero"][BUYBACK_LIFE] = n.into();
    }
}

fn nonnegative(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n >= 0.)
}

/// Local GSI and party frames both carry these fields. Elapsed time uses the
/// match clock, so a pause or a stationary replay cursor freezes the timer.
pub(crate) fn at(raw: &Value, elapsed: f64, stale: bool) -> Option<Death> {
    let hero = &raw["hero"];
    if stale || !elapsed.is_finite() || elapsed < 0. || hero["alive"].as_bool() != Some(false) {
        return None;
    }
    // GSI can report zero while alive is still false. Only a positive reading
    // supplies a countdown. Its expiry needs a new observation of the hero.
    let respawn = nonnegative(&hero["respawn_seconds"])
        .filter(|&seconds| seconds > 0. && seconds <= u32::MAX as f64);
    if respawn.is_some_and(|seconds| elapsed >= seconds) {
        return None;
    }

    let cooldown = nonnegative(&hero["buyback_cooldown"]);
    let funds = nonnegative(&hero["buyback_cost"])
        .filter(|cost| *cost > 0.)
        .zip(nonnegative(&raw["player"]["gold"]))
        .map(|(cost, gold)| gold >= cost);
    let buyback = if cooldown.is_some_and(|cd| cd > elapsed) || funds == Some(false) {
        Buyback::Unavailable
    } else if cooldown == Some(0.) && funds == Some(true) {
        Buyback::Available
    } else {
        // A predicted cooldown expiry alone does not confirm buyback availability.
        Buyback::Unknown
    };
    Some(Death {
        respawn_seconds: respawn.map(|seconds| (seconds - elapsed).ceil() as u32),
        buyback,
        after_buyback: hero[BUYBACK_LIFE]
            .as_u64()
            .and_then(|n| n.checked_add(1))
            .is_some_and(|n| raw["player"]["deaths"].as_u64() == Some(n)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn observed() -> Value {
        json!({
            "hero": {"alive": false, "respawn_seconds": 11, "buyback_cost": 249, "buyback_cooldown": 0},
            "player": {"gold": 249}
        })
    }

    #[test]
    fn only_the_next_death_on_a_confirmed_bought_life_is_marked() {
        let packet = |alive, deaths, cooldown| json!({"hero":{"alive":alive,"buyback_cooldown":cooldown,"respawn_seconds":18},"player":{"deaths":deaths}});
        let original = packet(false, 3, 0);
        let mut bought = packet(true, 3, 470);
        observe_life(&original, &mut bought);
        let mut dead = packet(false, 4, 390);
        observe_life(&bought, &mut dead);
        assert!(at(&dead, 0., false).unwrap().after_buyback);
        assert!(at(&dead, 0., true).is_none());
        let mut alive = packet(true, 4, 360);
        observe_life(&dead, &mut alive);
        let mut later = packet(false, 5, 350);
        observe_life(&alive, &mut later);
        assert!(!at(&later, 0., false).unwrap().after_buyback);
        let mut expired = packet(false, 4, 0);
        observe_life(&bought, &mut expired);
        assert!(!at(&expired, 0., false).unwrap().after_buyback);
    }

    #[test]
    fn requires_current_death_and_projects_only_observed_seconds() {
        let mut raw = observed();
        assert_eq!(at(&raw, 5.25, false).unwrap().respawn_seconds, Some(6));
        assert_eq!(at(&raw, 11., false), None);
        assert_eq!(at(&raw, 0., true), None);
        for absent in [Value::Null, json!(0), json!(-1)] {
            raw["hero"]["respawn_seconds"] = absent;
            assert_eq!(at(&raw, 0., false).unwrap().respawn_seconds, None);
        }
        raw["hero"]["respawn_seconds"] = json!(11);
        for alive in [Value::Null, json!(true)] {
            raw["hero"]["alive"] = alive;
            assert_eq!(at(&raw, 0., false), None);
        }
    }

    #[test]
    fn buyback_uses_positive_cost_funds_and_confirmed_cooldown() {
        let mut raw = observed();
        assert_eq!(at(&raw, 0., false).unwrap().buyback, Buyback::Available);
        raw["hero"]["buyback_cooldown"] = json!(3);
        assert_eq!(at(&raw, 2.9, false).unwrap().buyback, Buyback::Unavailable);
        assert_eq!(at(&raw, 3., false).unwrap().buyback, Buyback::Unknown);
        raw["hero"]["buyback_cooldown"] = Value::Null;
        assert_eq!(at(&raw, 0., false).unwrap().buyback, Buyback::Unknown);
        raw["player"]["gold"] = json!(248);
        assert_eq!(at(&raw, 0., false).unwrap().buyback, Buyback::Unavailable);
        raw["hero"]["buyback_cooldown"] = json!(0);
        for missing_cost in [Value::Null, json!(0), json!(-1)] {
            raw["hero"]["buyback_cost"] = missing_cost;
            assert_eq!(at(&raw, 0., false).unwrap().buyback, Buyback::Unknown);
        }
        raw["hero"]["buyback_cost"] = json!(249);
        raw["player"]["gold"] = Value::Null;
        assert_eq!(at(&raw, 0., false).unwrap().buyback, Buyback::Unknown);
    }
}
