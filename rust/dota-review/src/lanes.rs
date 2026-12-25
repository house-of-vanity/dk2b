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

/// Same calibrated terrain and named tower coordinates as the replay map.
/// The side-lane bends are traced on the 7.42 reference: they are *not*
/// straight diagonals from opposing T1s through the jungle.
const TOP_742: &[Position] = &[
    (-6592., -3408.),
    (-6501., -872.),
    (-6336., 1856.),
    (-6230., 3300.),
    (-6200., 4550.),
    (-5900., 5400.),
    (-5274., 6036.),
    (-128., 6016.),
    (3552., 5776.),
];
const MID_742: &[Position] = &[
    (-4640., -4144.),
    (-3008., -2744.),
    (-1234., -1232.),
    (832., 848.),
    (2704., 2272.),
    (4272., 3759.),
];
const BOT_742: &[Position] = &[
    (-3952., -6112.),
    (-360., -6256.),
    (4859., -6379.),
    (5600., -6180.),
    (6200., -5600.),
    (6350., -4750.),
    (6269., -2240.),
    (6400., 384.),
    (6336., 3032.),
];

pub fn verified_742a_build(raw: &Value) -> Option<&'static str> {
    if raw["map"]["name"]
        .as_str()
        .is_some_and(|name| !matches!(name, "dota" | "dota_8" | "start"))
        || raw["map"]["customgamename"]
            .as_str()
            .is_some_and(|name| !name.is_empty())
    {
        return None;
    }
    let v = &raw["dk2b_game_version"];
    match (
        v["client"].as_str()?,
        v["server"].as_str()?,
        v["revision"].as_str()?,
    ) {
        ("7047", "7047", "11363779") => Some("7047"),
        ("7048", "7048", "11364761") => Some("7048"),
        ("7049", "7049", "11364989") => Some("7049"),
        ("7052", "7052", "11365878") => Some("7052"),
        _ => None,
    }
}

fn ranked_lane(closest: [f64; 3], corridor: [f64; 3], separation: f64) -> Option<&'static str> {
    let mut rank = [0usize, 1, 2];
    rank.sort_by(|a, b| closest[*a].total_cmp(&closest[*b]));
    let best = closest[rank[0]];
    (best <= corridor[rank[0]] && closest[rank[1]] - best >= separation).then_some(NAMES[rank[0]])
}

pub fn calibrated_lane(pos: Position) -> Option<&'static str> {
    // Fountain/base interior is not time spent on a lane.
    if [(-5550., -5300.), (5010., 4790.)]
        .into_iter()
        .any(|a| segment(pos, a, a) < 1450.)
    {
        return None;
    }
    let closest = [TOP_742, MID_742, BOT_742].map(|path| {
        path.windows(2)
            .map(|pair| segment(pos, pair[0], pair[1]))
            .fold(f64::INFINITY, f64::min)
    });
    // Report lane vicinity (including pull/fight space), not just the road's
    // narrow paving. Ambiguous intersections and deeper jungle remain Other.
    ranked_lane(closest, [1200., 900., 1200.], 250.)
}

#[derive(Default)]
pub struct LaneGeometry {
    towers: [[[Option<Position>; 3]; 2]; 3],
    calibrated: bool,
}
impl LaneGeometry {
    fn observe_towers(&mut self, minimap: &Value) {
        for marker in minimap.as_object().into_iter().flat_map(|m| m.values()) {
            let Some(name) = marker["unitname"].as_str() else {
                continue;
            };
            let (side, rest) = if let Some(r) = name.strip_prefix("npc_dota_goodguys_tower") {
                (0, r)
            } else if let Some(r) = name.strip_prefix("npc_dota_badguys_tower") {
                (1, r)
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
            if let Some((x, y)) = marker["xpos"].as_f64().zip(marker["ypos"].as_f64())
                && x.is_finite()
                && y.is_finite()
            {
                self.towers[lane][side][tier] = Some((x, y));
            }
        }
    }

    fn from_towers(&self, pos: Position, replay: bool) -> Option<&'static str> {
        let mut closest = [f64::INFINITY; 3];
        for (lane, sides) in self.towers.iter().enumerate() {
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
            // Older/unknown builds: only bridge side-lane outer towers when
            // both approaches establish a plausible right-angle bend.
            if replay
                && NAMES[lane] != "mid"
                && let (Some(a), Some(a2), Some(b), Some(b2)) =
                    (sides[0][0], sides[0][1], sides[1][0], sides[1][1])
                && let Some(path) = tower_bend(a, a2, b, b2)
            {
                for pair in path.windows(2) {
                    closest[lane] = closest[lane].min(segment(pos, pair[0], pair[1]));
                }
            }
        }
        let corridor = if replay {
            [1050., 850., 1050.]
        } else {
            [CORRIDOR; 3]
        };
        ranked_lane(closest, corridor, if replay { 250. } else { 200. })
    }

    /// Retained per match, independent of fog, tower destruction, and which
    /// GSI packets happen to repeat the minimap. Keep tactical classification
    /// unchanged; broader lane vicinity is only for the historical dashboard.
    pub fn activity_lane(&mut self, raw: &Value, pos: Option<Position>) -> Option<&'static str> {
        self.calibrated |= verified_742a_build(raw).is_some();
        if let Some(name) = NAMES.iter().copied().find(|&v| raw["lane"] == v) {
            return Some(name);
        }
        if self.calibrated {
            return calibrated_lane(pos?);
        }
        self.observe_towers(&raw["minimap"]);
        self.from_towers(pos?, true)
    }
}

fn tower_bend(a: Position, a2: Position, b: Position, b2: Position) -> Option<[Position; 4]> {
    let sub = |p: Position, q: Position| (p.0 - q.0, p.1 - q.1);
    let normalize = |v: Position| {
        let n = v.0.hypot(v.1);
        (n > 0.).then_some((v.0 / n, v.1 / n))
    };
    let da = normalize(sub(a, a2))?;
    let db = normalize(sub(b, b2))?;
    let cross = |v: Position, w: Position| v.0 * w.1 - v.1 * w.0;
    let det = cross(da, db);
    if det.abs() < 0.7 {
        return None;
    }
    let diff = sub(b, a);
    let t = cross(diff, db) / det;
    let u = cross(diff, da) / det;
    if !(0. ..=6500.).contains(&t) || !(0. ..=6500.).contains(&u) {
        return None;
    }
    let corner = (a.0 + t * da.0, a.1 + t * da.1);
    let curve = 500_f64.min(t * 0.5).min(u * 0.5);
    Some([
        a,
        (corner.0 - curve * da.0, corner.1 - curve * da.1),
        (corner.0 - curve * db.0, corner.1 - curve * db.1),
        b,
    ])
}

pub fn lane_at(minimap: &Value, pos: Position) -> Option<&'static str> {
    let mut geometry = LaneGeometry::default();
    geometry.observe_towers(minimap);
    geometry.from_towers(pos, false)
}
