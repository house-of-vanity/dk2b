//! Compact full-match paths, used in both archive hosts. Each point is
//! [match clock, world x, world y, alive (0/1)]. These are historical only.
use serde_json::{Value, json};
pub type Tracks = [Vec<[f64; 4]>; 10];
pub fn append(tracks: &mut Tracks, clock: f64, raw: &Value) {
    if !clock.is_finite() {
        return;
    }
    for (i, track) in tracks.iter_mut().enumerate() {
        let h = &raw["hero"][format!("team{}", i / 5 + 2)][format!("player{}", i % 5)];
        let Some((x, y)) = h["xpos"]
            .as_f64()
            .zip(h["ypos"].as_f64())
            .filter(|(x, y)| x.is_finite() && y.is_finite())
        else {
            continue;
        };
        let Some(alive) = h["alive"].as_bool() else {
            continue;
        };
        if track
            .last()
            .is_some_and(|p| clock - p[0] < 2. && p[3] == (alive as u8 as f64))
        {
            continue;
        }
        track.push([clock, x, y, alive as u8 as f64]);
    }
}
pub fn apply_recent(raw: &mut Value, tracks: &Tracks, clock: Option<f64>) {
    let Some(t) = clock.filter(|t| t.is_finite()) else {
        return;
    };
    if raw["dk2b_offline_replay"].as_bool() != Some(true) {
        return;
    }
    let Some(team) = raw["player"]["team_name"].as_str() else {
        return;
    };
    let local = crate::player_slot(&raw["player"], Some(team)).map(|n| n as usize);
    let local_team = if team == "radiant" {
        0
    } else if team == "dire" {
        1
    } else {
        return;
    };
    let mut trails = Vec::new();
    for (i, track) in tracks.iter().enumerate() {
        if local == Some(i) {
            continue;
        }
        let start = track.partition_point(|p| p[0] < t - 180.);
        let end = track.partition_point(|p| p[0] <= t);
        if end > start {
            trails.push(json!({"slot":i,"enemy":i/5!=local_team,"points":&track[start..end]}));
        }
    }
    raw["dk2b_replay_trails"] = json!(trails);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_future_or_local_trails() {
        let mut t: Tracks = Default::default();
        for i in 0..10 {
            t[i] = vec![
                [0., 0., 0., 1.],
                [100., 1., 1., 1.],
                [200., 2., 2., 1.],
                [300., 3., 3., 1.],
            ];
        }
        let mut raw =
            json!({"dk2b_offline_replay":true,"player":{"team_name":"radiant","team_slot":0}});
        apply_recent(&mut raw, &t, 250.0.into());
        let paths = raw["dk2b_replay_trails"].as_array().unwrap();
        assert_eq!(paths.len(), 9);
        assert_eq!(paths.iter().filter(|x| x["enemy"] == true).count(), 5);
        assert!(
            paths
                .iter()
                .all(|t| t["points"].as_array().unwrap().len() == 2)
        );
    }
}
