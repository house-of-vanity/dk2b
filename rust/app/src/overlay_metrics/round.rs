//! Local observations only. Never sent to a party peer or included in AI prompts.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Event {
    pub clock: f64,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Summary {
    pub events: VecDeque<Event>,
    pub dead: Option<f64>,
    pub stunned: Option<f64>,
    pub silenced: Option<f64>,
    pub critical: Option<f64>,
    pub best_streak: Option<u32>,
    pub observed: f64,
}

#[derive(Default)]
pub struct Tracker {
    id: Option<i64>,
    previous: Option<Sample>,
    streak: u32,
    pub summary: Summary,
}

struct Sample {
    time: f64,
    received_ms: i64,
    fraction: f64,
    paused: bool,
    kda: [Option<u32>; 3],
    flags: [Option<bool>; 4],
}

fn interval(sum: &mut Option<f64>, before: Option<bool>, after: Option<bool>, elapsed: f64) {
    // A transition lies somewhere between two samples. Use the midpoint;
    // never extrapolate a flag over missing telemetry.
    if let (Some(a), Some(b)) = (before, after) {
        *sum.get_or_insert(0.) += elapsed * (u8::from(a) + u8::from(b)) as f64 * 0.5;
    }
}

impl Tracker {
    pub fn observe(&mut self, id: i64, raw: &Value, received_ms: i64) {
        let map = &raw["map"];
        if self.id != Some(id) {
            *self = Self {
                id: Some(id),
                ..Default::default()
            };
        }
        let Some(time) = map["clock_time"].as_f64().filter(|v| v.is_finite()) else {
            self.previous = None;
            self.streak = 0;
            return;
        };
        if self.previous.as_ref().is_some_and(|p| p.time > time) {
            *self = Self {
                id: Some(id),
                ..Default::default()
            };
        }
        let hero = &raw["hero"];
        let player = &raw["player"];
        if let Some(streak) = player["kill_streak"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
        {
            self.summary.best_streak =
                Some(self.summary.best_streak.unwrap_or_default().max(streak));
        }
        let alive = hero["alive"].as_bool();
        let critical = hero["health"]
            .as_f64()
            .zip(hero["max_health"].as_f64())
            .filter(|(_, max)| *max > 0.)
            .map(|(hp, max)| hp > 0. && hp < max * 0.25);
        // Dota typically supplies whole seconds. Preserve short control effects
        // inside a tick, but re-anchor at each tick and never count wall time on pause.
        let paused = map["paused"] == true;
        let fraction = self
            .previous
            .as_ref()
            .filter(|p| p.time == time && time.fract() == 0.)
            .map_or(0., |p| {
                if paused || p.paused {
                    p.fraction
                } else {
                    (p.fraction
                        + received_ms.saturating_sub(p.received_ms).clamp(0, 1000) as f64 / 1000.)
                        .min(0.999)
                }
            });
        let sample = Sample {
            time,
            received_ms,
            fraction,
            paused,
            kda: ["kills", "deaths", "assists"]
                .map(|k| player[k].as_u64().and_then(|v| u32::try_from(v).ok())),
            flags: [
                alive.map(|a| !a),
                hero["stunned"].as_bool(),
                hero["silenced"].as_bool(),
                critical,
            ],
        };
        let Some(prev) = self.previous.replace(sample) else {
            return;
        };
        let now = self.previous.as_ref().unwrap();
        let dt = time - prev.time + fraction - prev.fraction;
        if time - prev.time > 5. {
            self.streak = 0;
            return;
        }
        let s = &mut self.summary;
        if dt > 0. {
            s.observed += dt;
            for (i, total) in [
                &mut s.dead,
                &mut s.stunned,
                &mut s.silenced,
                &mut s.critical,
            ]
            .into_iter()
            .enumerate()
            {
                interval(total, prev.flags[i], now.flags[i], dt);
            }
        }
        let [kills, deaths, assists] = std::array::from_fn(|i| {
            now.kda[i]
                .zip(prev.kda[i])
                .map_or(0, |(b, a)| b.saturating_sub(a))
        });
        if kills != 0 || deaths != 0 || assists != 0 {
            if s.events.len() == 256 {
                s.events.pop_front();
            }
            s.events.push_back(Event {
                clock: time,
                kills,
                deaths,
                assists,
            });
        }
        if now.kda[..2]
            .iter()
            .chain(&prev.kda[..2])
            .any(Option::is_none)
        {
            self.streak = 0;
        } else {
            self.streak = self.streak.saturating_add(kills);
            s.best_streak = Some(s.best_streak.unwrap_or_default().max(self.streak));
            if deaths > 0 {
                self.streak = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn packet(t: i32, k: u32, d: u32, stun: bool) -> Value {
        json!({"map":{"clock_time":t},"player":{"kills":k,"deaths":d},
               "hero":{"alive":true,"stunned":stun,"health":20,"max_health":100}})
    }

    #[test]
    fn pause_duplicates_gaps_and_missing_fields_are_not_play_time() {
        let mut tracker = Tracker::default();
        for p in [
            packet(10, 4, 0, false),
            packet(11, 5, 0, true),
            packet(11, 5, 0, true),
            packet(13, 6, 0, true),
            packet(14, 6, 1, false),
            packet(90, 9, 2, true),
        ] {
            tracker.observe(7, &p, 0);
        }
        let s = &tracker.summary;
        assert_eq!(s.events.len(), 3);
        assert_eq!(s.stunned, Some(3.));
        assert_eq!(s.silenced, None);
        assert_eq!(s.critical, Some(4.));
        assert_eq!(s.best_streak, Some(2));
        tracker.observe(7, &packet(2, 0, 0, false), 0);
        assert!(tracker.summary.events.is_empty());
        tracker.observe(8, &packet(3, 1, 0, false), 0);
        assert_eq!(tracker.summary.observed, 0.);
    }

    #[test]
    fn subsecond_stun_is_visible_and_a_long_pause_does_not_inflate_it() {
        let mut tracker = Tracker::default();
        for (ms, stun, paused) in [
            (0, false, false),
            (100, true, false),
            (300, true, true),
            (10000, true, true),
            (11000, true, false),
            (11200, false, false),
        ] {
            let mut raw = packet(15, 1, 0, stun);
            raw["map"]["paused"] = json!(paused);
            tracker.observe(1, &raw, ms);
        }
        tracker.observe(1, &packet(16, 1, 0, false), 11800);
        assert_eq!(tracker.summary.observed, 1.);
        assert!((tracker.summary.stunned.unwrap() - 0.15).abs() < 0.001);
    }
}
