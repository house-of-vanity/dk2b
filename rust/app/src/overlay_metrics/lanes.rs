use serde_json::Value;

type Position = (f64, f64);
const NAMES: [&str; 3] = ["top", "mid", "bot"];
const CORRIDOR: f64 = 750.0;

pub fn world_position(raw: &Value) -> Option<Position> {
    let coords = |v: &Value, x: &str, y: &str| v[x].as_f64().zip(v[y].as_f64());
    coords(&raw["hero"], "xpos", "ypos")
        .or_else(|| coords(&raw["position"], "x", "y"))
        .or_else(|| {
            let minimap = raw["minimap"].as_object()?;
            let mut marked = minimap
                .values()
                .filter(|m| m["image"] == "minimap_herocircle_self");
            if let Some(me) = marked.next() {
                return marked
                    .next()
                    .is_none()
                    .then(|| coords(me, "xpos", "ypos"))
                    .flatten();
            }
            let hero = raw["hero"]["name"].as_str()?;
            let short_name = hero.strip_prefix("npc_dota_hero_").unwrap_or(hero);
            if short_name.is_empty() {
                return None;
            }
            let mut matches = minimap.values().filter(|m| {
                ["unitname", "name"].iter().any(|k| {
                    m[*k].as_str().is_some_and(|name| {
                        name.strip_prefix("npc_dota_hero_").unwrap_or(name) == short_name
                    })
                })
            });
            let me = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            coords(me, "xpos", "ypos")
        })
}

fn segment(p: Position, a: Position, b: Position) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Lane is established near observed named towers or the stretch between
/// adjacent towers. Side-lane T1s are never joined across the inside of a bend.
pub fn observed_lane(raw: &Value) -> Option<&'static str> {
    if let Some(name) = NAMES.iter().copied().find(|&v| raw["lane"] == v) {
        return Some(name);
    }
    lane_at(&raw["minimap"], world_position(raw)?)
}

pub(super) fn lane_at(minimap: &Value, pos: Position) -> Option<&'static str> {
    let mut towers = [[[None; 3]; 2]; 3];
    for marker in minimap.as_object()?.values() {
        let Some(name) = marker["unitname"].as_str() else {
            continue;
        };
        let (side, rest) = if let Some(rest) = name.strip_prefix("npc_dota_goodguys_tower") {
            (0, rest)
        } else if let Some(rest) = name.strip_prefix("npc_dota_badguys_tower") {
            (1, rest)
        } else {
            continue;
        };
        let Some((tier, lane)) = rest.split_once('_') else {
            continue;
        };
        let Some(lane) = NAMES.iter().position(|&n| n == lane) else {
            continue;
        };
        let tier = match tier {
            "1" => 0,
            "2" => 1,
            "3" => 2,
            _ => continue,
        };
        towers[lane][side][tier] = marker["xpos"].as_f64().zip(marker["ypos"].as_f64());
    }
    let mut closest = [f64::INFINITY; 3];
    for (lane, sides) in towers.iter().enumerate() {
        for line in sides {
            for &tower in line.iter().flatten() {
                closest[lane] = closest[lane].min(segment(pos, tower, tower));
            }
            for pair in line.windows(2) {
                if let [Some(a), Some(b)] = pair {
                    closest[lane] = closest[lane].min(segment(pos, *a, *b));
                }
            }
        }
        if NAMES[lane] == "mid"
            && let (Some(a), Some(b)) = (sides[0][0], sides[1][0])
        {
            closest[lane] = closest[lane].min(segment(pos, a, b));
        }
    }
    let mut rank = [0usize, 1, 2];
    rank.sort_by(|a, b| closest[*a].total_cmp(&closest[*b]));
    let best = closest[rank[0]];
    (best <= CORRIDOR && closest[rank[1]] - best >= 200.0).then_some(NAMES[rank[0]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
            super::super::group_location(&p, &json!({"position":{"x":-5200,"y":6000},"lane":"top"})).0,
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
