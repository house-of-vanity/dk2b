pub use dota_review::lanes::*;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn calibrated_replay_follows_outer_lane_bends_and_not_jungle() {
        let map = json!({"map":{"name":"start"},"dk2b_game_version":{"client":"7047","server":"7047","revision":"11363779"}});
        let mut g = LaneGeometry::default();
        assert_eq!(g.activity_lane(&map, Some((5520., -4900.))), Some("bot"));
        assert_eq!(g.activity_lane(&map, Some((6200., -3500.))), Some("bot"));
        assert_eq!(g.activity_lane(&map, Some((-6200., 4400.))), Some("top"));
        assert_eq!(g.activity_lane(&map, Some((0., 0.))), Some("mid"));
        assert_eq!(g.activity_lane(&map, Some((0., 3500.))), None);
        assert_eq!(g.activity_lane(&map, Some((-5550., -5300.))), None);
        // Positions remain classifiable after towers die or fog hides them;
        // the tactical classifier still refuses to guess a lane without evidence.
        assert_eq!(
            g.activity_lane(&json!({"minimap":{}}), Some((5520., -4900.))),
            Some("bot")
        );
        assert_eq!(
            observed_lane(&json!({"hero":{"xpos":5520,"ypos":-4900}})),
            None
        );
    }

    #[test]
    fn replay_remembers_towers_and_uses_a_bend_for_unknown_builds() {
        let mut g = LaneGeometry::default();
        let initial = json!({"minimap":{
            "a":{"unitname":"npc_dota_goodguys_tower1_bot","xpos":4859,"ypos":-6379},
            "b":{"unitname":"npc_dota_goodguys_tower2_bot","xpos":-360,"ypos":-6256},
            "c":{"unitname":"npc_dota_badguys_tower1_bot","xpos":6269,"ypos":-2240},
            "d":{"unitname":"npc_dota_badguys_tower2_bot","xpos":6400,"ypos":384}
        }});
        assert_eq!(
            g.activity_lane(&initial, Some((6200., -5000.))),
            Some("bot")
        );
        assert_eq!(
            g.activity_lane(&json!({"minimap":{}}), Some((6200., -5000.))),
            Some("bot")
        );
        assert_eq!(
            g.activity_lane(&json!({}), Some((5300., -3500.))),
            Some("bot")
        );
        assert_eq!(g.activity_lane(&json!({}), Some((4000., -3500.))), None);
    }

    #[test]
    fn self_marker_wins_and_ambiguous_copy_of_hero_stays_unknown() {
        let mut raw = json!({"hero":{"name":"npc_dota_hero_sniper"},"minimap":{
            "ally":{"name":"sniper","xpos":35,"ypos":400},
            "other":{"unitname":"npc_dota_hero_axe","xpos":350,"ypos":40}
        }});
        assert_eq!(world_position(&raw), Some((35., 400.)));
        raw["minimap"]["illusion"] = json!({"unitname":"npc_dota_hero_sniper","xpos":0,"ypos":0});
        assert_eq!(world_position(&raw), None);
        raw["minimap"]["ally"]["image"] = json!("minimap_herocircle_self");
        assert_eq!(world_position(&raw), Some((35., 400.)));
    }
    #[test]
    fn uses_named_towers_to_group_distant_allies_but_leaves_jungle_and_corners_unknown() {
        let mut p = json!({"hero":{"xpos":-6390,"ypos":-1900},"minimap":{
            "a":{"unitname":"npc_dota_goodguys_tower1_top","xpos":-6336,"ypos":1856},
            "b":{"unitname":"npc_dota_goodguys_tower2_top","xpos":-6501,"ypos":-872},
            "c":{"unitname":"npc_dota_goodguys_tower3_top","xpos":-6592,"ypos":-3408},
            "d":{"unitname":"npc_dota_badguys_tower1_top","xpos":-5274,"ypos":6036},
            "e":{"unitname":"npc_dota_goodguys_tower1_mid","xpos":-1234,"ypos":-1232},
            "f":{"unitname":"npc_dota_badguys_tower1_mid","xpos":832,"ypos":848}
        }});
        assert_eq!(observed_lane(&p), Some("top"));
        assert_eq!(
            super::super::group_location(
                &p,
                &json!({"position":{"x":-5200,"y":6000},"lane":"top"})
            )
            .0,
            super::super::GroupRange::SameLane
        );
        p["hero"] = json!({"xpos":0,"ypos":0});
        assert_eq!(observed_lane(&p), Some("mid"));
        p["hero"] = json!({"xpos":-5805,"ypos":3946});
        assert_eq!(
            observed_lane(&p),
            None,
            "two side-lane T1s cannot establish a path"
        );
        p["hero"] = json!({"xpos":2800,"ypos":-1000});
        assert_eq!(observed_lane(&p), None);
    }
}
