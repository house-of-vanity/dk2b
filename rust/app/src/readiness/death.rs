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
