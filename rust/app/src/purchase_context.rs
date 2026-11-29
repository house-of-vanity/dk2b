use serde::Serialize;
use serde_json::Value;

/// Shopping advice uses the game clock, including pauses. Kill scores never
/// stand in for unobserved enemy wealth or the player's role.
#[derive(Clone, Debug, Serialize)]
pub struct ShoppingContext {
    game_minute: Option<i32>,
    timing: &'static str,
    personal_tempo: &'static str,
    team_kill_delta: Option<i64>,
    net_worth: Option<u64>,
    new_midas_policy: MidasPolicy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum MidasPolicy {
    ConsiderIfItFits,
    ConvertKillLeadIntoImmediateImpact,
    LateForNewInvestment,
    UnknownGameTime,
}

impl ShoppingContext {
    pub fn from_packet(packet: &Value) -> Self {
        let player = &packet["player"];
        let map = &packet["map"];
        let game_minute = map["clock_time"]
            .as_f64()
            .filter(|c| c.is_finite())
            .map(|seconds| (seconds / 60.0).floor() as i32);
        let timing = match game_minute {
            None => "unknown",
            Some(..0) => "pregame",
            Some(0..=9) => "laning",
            Some(10..=19) => "early_midgame",
            Some(20..=34) => "midgame",
            Some(_) => "late_game",
        };
        let kills = player["kills"].as_u64();
        let deaths = player["deaths"].as_u64();
        let high_kill_advantage = kills
            .zip(deaths)
            .is_some_and(|(k, d)| k >= 8 && k.saturating_sub(d) >= 6);
        let personal_tempo = match kills.zip(deaths) {
            _ if high_kill_advantage => "many_kills_few_deaths",
            Some((k, d)) if d >= 4 && d.saturating_sub(k) >= 3 => "more_deaths_than_kills",
            Some(_) => "no_clear_kill_advantage",
            None => "unknown",
        };
        let team_kill_delta = map["radiant_score"]
            .as_i64()
            .zip(map["dire_score"].as_i64())
            .and_then(|(radiant, dire)| match player["team_name"].as_str()? {
                "radiant" => radiant.checked_sub(dire),
                "dire" => dire.checked_sub(radiant),
                _ => None,
            });
        // Conservative defaults for an automatic shopping suggestion. These
        // thresholds describe our recommendation policy, not a game mechanic.
        let new_midas_policy = match game_minute {
            Some(m) if m >= 15 && high_kill_advantage => {
                MidasPolicy::ConvertKillLeadIntoImmediateImpact
            }
            Some(m) if m >= 20 => MidasPolicy::LateForNewInvestment,
            Some(_) => MidasPolicy::ConsiderIfItFits,
            None => MidasPolicy::UnknownGameTime,
        };
        Self {
            game_minute,
            timing,
            personal_tempo,
            team_kill_delta,
            net_worth: player["net_worth"].as_u64(),
            new_midas_policy,
        }
    }

    pub fn allows_item(&self, item: &str) -> bool {
        item.trim_start_matches("item_") != "hand_of_midas"
            || self.new_midas_policy == MidasPolicy::ConsiderIfItFits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn midas_window_uses_the_match_clock_and_score_without_banning_combat_items() {
        let mut match_state = json!({"hero":{"name":"npc_dota_hero_sniper"}, "map":{"clock_time":1200,"game_time":65},
            "player":{"kills":15,"deaths":0,"gpm":599,"gold":3000}});
        for (clock, kills, deaths, eligible) in [
            (1200, 15, 0, false),
            (19 * 60 + 7, 15, 0, false),
            (12 * 60, 2, 0, true),
            (19 * 60, 2, 1, true),
            (20 * 60, 2, 1, false),
        ] {
            match_state["map"]["clock_time"] = json!(clock);
            match_state["player"]["kills"] = json!(kills);
            match_state["player"]["deaths"] = json!(deaths);
            let context = ShoppingContext::from_packet(&match_state);
            assert_eq!(context.allows_item("hand_of_midas"), eligible);
            assert!(context.allows_item("mjollnir") && context.allows_item("black_king_bar"));
        }
        match_state["map"]["clock_time"] = Value::Null;
        let context = ShoppingContext::from_packet(&match_state);
        assert_eq!(context.game_minute, None);
        assert!(!context.allows_item("item_hand_of_midas"));
    }

    #[test]
    fn team_score_is_relative_to_the_observed_side_and_missing_values_stay_unknown() {
        let mut state =
            json!({"map":{"radiant_score":19,"dire_score":15},"player":{"team_name":"dire"}});
        assert_eq!(
            ShoppingContext::from_packet(&state).team_kill_delta,
            Some(-4)
        );
        state["player"]["team_name"] = json!("radiant");
        assert_eq!(
            ShoppingContext::from_packet(&state).team_kill_delta,
            Some(4)
        );
        state["map"]["dire_score"] = Value::Null;
        let context = ShoppingContext::from_packet(&state);
        assert_eq!(context.team_kill_delta, None);
        assert_eq!(context.net_worth, None);
    }
}
