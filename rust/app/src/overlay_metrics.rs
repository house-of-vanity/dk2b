//! Local overlay calculations. Time windows use the Dota match clock.
mod lanes;
pub mod round;
pub(crate) use lanes::{LaneGeometry, calibrated_lane, verified_742a_build};
pub use lanes::{observed_lane, world_position};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

const WINDOW_SECS: u32 = 180;
const MIN_WINDOW_SECS: u32 = 30;
const MAX_GAP_SECS: u32 = 30;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerMetrics {
    pub mana_regen: Option<f64>,
    pub hp_regen: Option<f64>,
    pub gpm: Option<f64>,
    pub xpm: Option<f64>,
    pub mana_regen_estimated: bool,
    pub hp_regen_estimated: bool,
}

impl PlayerMetrics {
    /// Use the same units and confidence flags as the UI. A missing measurement
    /// stays absent in the prompt, including optional regen from older recordings.
    pub fn add_to_context(&self, context: &mut Value) {
        let mut measures = serde_json::Map::new();
        for (key, value) in [
            ("mana_regen", self.mana_regen),
            ("hp_regen", self.hp_regen),
            ("gpm", self.gpm),
            ("xpm", self.xpm),
        ] {
            if let Some(value) = value {
                measures.insert(key.into(), value.into());
            }
        }
        if self.hp_regen_estimated {
            measures.insert("hp_regen_estimated".into(), true.into());
        }
        if self.mana_regen_estimated {
            measures.insert("mana_regen_estimated".into(), true.into());
        }
        if !measures.is_empty() {
            context["metrics"] = Value::Object(measures);
        }
    }
}

#[derive(Clone, Copy)]
struct RegenInterval {
    end: f64,
    seconds: f64,
    gain: f64,
}

impl RegenInterval {
    fn rate(self) -> f64 {
        self.gain / self.seconds
    }
}

#[derive(Default)]
struct ResourceTrend {
    intervals: VecDeque<RegenInterval>,
    last_clock: Option<f64>,
    last_amount: Option<(f64, f64)>,
    anchor: Option<(f64, f64)>,
    measured: Option<(f64, f64)>,
}

impl ResourceTrend {
    fn observe(
        &mut self,
        clock: f64,
        amount: Option<f64>,
        cap: Option<f64>,
        direct: Option<f64>,
    ) -> Option<f64> {
        if self
            .last_clock
            .is_some_and(|last| clock < last || clock - last > 12.0)
        {
            *self = Self::default();
        }
        let new_second = self
            .last_clock
            .is_none_or(|last| clock.floor() > last.floor());
        self.last_clock = Some(clock);
        self.measured = self.measured.filter(|(time, _)| clock - time <= 45.0);
        let previous = self.last_amount;
        self.last_amount = amount.zip(cap);
        if let Some(rate) = direct {
            self.measured = Some((clock, rate));
            self.anchor = None;
            self.intervals.clear();
        } else if let Some((amount, cap)) = self.last_amount.filter(|(v, cap)| v < cap) {
            // A hit, cast, or capacity change invalidates only the interval crossing it.
            // Check every packet, including changes within the same game second.
            if previous.is_none_or(|(last, last_cap)| last > amount || last_cap != cap) {
                self.anchor = None;
            }
            // Only anchor on the first packet of a second. If a cast happened late
            // in that second, the short remainder is not a full second of regen.
            if new_second {
                if let Some((start, value)) = self.anchor {
                    let interval = RegenInterval {
                        end: clock,
                        seconds: clock - start,
                        gain: amount - value,
                    };
                    self.record(interval);
                }
                self.anchor = Some((clock, amount));
            }
        } else {
            // A full bar or missing sample cannot tell us the underlying rate.
            self.anchor = None;
        }
        self.measured.map(|(_, rate)| rate)
    }

    fn record(&mut self, newest: RegenInterval) {
        self.intervals
            .retain(|sample| newest.end - sample.end <= 20.0);
        self.intervals.push_back(newest);
        // A heal or mana restore is a positive jump. Use the median interval rate
        // to exclude bursts, then sum gains and elapsed time to smooth integer ticks.
        let mut rates: Vec<_> = self.intervals.iter().map(|sample| sample.rate()).collect();
        rates.sort_unstable_by(f64::total_cmp);
        let median = rates[rates.len() / 2];
        let consistent = |sample: &RegenInterval| {
            (sample.gain - median * sample.seconds).abs() <= 1.0 + median * 0.55
        };
        if newest.gain <= 0.0 || !consistent(&newest) {
            return;
        }
        let mut seconds = 0.0;
        let mut gain = 0.0;
        let mut count = 0;
        for sample in self.intervals.iter().filter(|s| consistent(s)) {
            seconds += sample.seconds;
            gain += sample.gain;
            count += 1;
        }
        if seconds >= 8.0 && count >= 3 && count * 2 > self.intervals.len() {
            self.measured = Some((newest.end, gain / seconds));
        }
    }
}

#[derive(Default)]
pub struct PlayerTracker {
    hero_name: Option<String>,
    match_id: Option<i64>,
    mana: ResourceTrend,
    health: ResourceTrend,
}

impl PlayerTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn observe(&mut self, match_id: i64, raw: &Value) -> PlayerMetrics {
        fn number(v: &Value) -> Option<f64> {
            v.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
        }
        let hero = &raw["hero"];
        let name = hero["name"].as_str();
        if self.match_id != Some(match_id) || self.hero_name.as_deref() != name {
            self.reset();
            self.match_id = Some(match_id);
            self.hero_name = name.map(str::to_owned);
        }
        let mut result = PlayerMetrics {
            gpm: number(&raw["player"]["gpm"]),
            xpm: number(&raw["player"]["xpm"]),
            ..Default::default()
        };
        let Some(clock) = raw["map"]["clock_time"]
            .as_f64()
            .filter(|n| n.is_finite() && hero["alive"] != false)
        else {
            self.reset();
            return result;
        };
        let mana_rate = number(&hero["mana_regen"]);
        let hp_rate = number(&hero["health_regen"]);
        result.mana_regen = self.mana.observe(
            clock,
            number(&hero["mana"]),
            number(&hero["max_mana"]),
            mana_rate,
        );
        result.hp_regen = self.health.observe(
            clock,
            number(&hero["health"]),
            number(&hero["max_health"]),
            hp_rate,
        );
        result.hp_regen_estimated = result.hp_regen.is_some() && hp_rate.is_none();
        result.mana_regen_estimated = result.mana_regen.is_some() && mana_rate.is_none();
        result
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct FarmPace {
    /// The running GPM reported by Dota.
    pub gpm: Option<f64>,
    pub cs_per_min: Option<f64>,
    pub window_secs: u32,
    /// Change in the reported GPM across the observed window.
    pub gpm_change: Option<f64>,
}

struct FarmSample {
    clock: u32,
    last_hits: Option<u64>,
    gpm: Option<f64>,
}

#[derive(Default)]
pub struct FarmTracker {
    match_id: Option<i64>,
    current_gpm: Option<f64>,
    samples: VecDeque<FarmSample>,
}

impl FarmTracker {
    pub fn reset(&mut self) {
        self.match_id = None;
        self.current_gpm = None;
        self.samples.clear();
    }

    pub fn observe(&mut self, match_id: i64, raw: &Value) {
        if self.match_id != Some(match_id) {
            self.reset();
            self.match_id = Some(match_id);
        }
        self.current_gpm = raw["player"]["gpm"].as_f64().filter(|n| *n >= 0.0);
        let Some(clock) = raw["map"]["clock_time"].as_f64().filter(|t| *t >= 0.0) else {
            self.samples.clear();
            return;
        };
        let sample = FarmSample {
            clock: clock as u32,
            last_hits: raw["player"]["last_hits"].as_u64(),
            gpm: self.current_gpm,
        };
        if let Some(last) = self.samples.back() {
            if sample.clock < last.clock
                || sample.clock - last.clock > MAX_GAP_SECS
                || sample
                    .last_hits
                    .zip(last.last_hits)
                    .is_some_and(|(new, old)| new < old)
            {
                self.samples.clear();
            } else if last.clock == sample.clock {
                // Paused games and fast GSI streams can send many packets in one second.
                self.samples.pop_back();
            }
        }
        while self
            .samples
            .front()
            .is_some_and(|first| sample.clock - first.clock > WINDOW_SECS)
        {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn pace(&self) -> FarmPace {
        let mut pace = FarmPace {
            gpm: self.current_gpm,
            ..FarmPace::default()
        };
        if let (Some(first), Some(last)) = (self.samples.front(), self.samples.back()) {
            pace.window_secs = last.clock - first.clock;
            if pace.window_secs >= MIN_WINDOW_SECS {
                pace.cs_per_min = last
                    .last_hits
                    .zip(first.last_hits)
                    .and_then(|(new, old)| new.checked_sub(old))
                    .map(|hits| hits as f64 * 60.0 / f64::from(pace.window_secs));
                pace.gpm_change = last.gpm.zip(first.gpm).map(|(new, old)| new - old);
            }
        }
        pace
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupRange {
    Nearby,
    SameLane,
    Distant,
    Unknown,
}

/// World units. A reproducible local circle works in both live play and when scrubbing
/// a recording backwards; it does not imply a lane, path length, or spell reach.
pub const NEARBY_RADIUS: f64 = 2000.0;
pub fn group_location(local: &Value, remote: &Value) -> (GroupRange, Option<f64>) {
    let other = world_position(remote);
    let distance = world_position(local)
        .zip(other)
        .map(|((x, y), (a, b))| (x - a).hypot(y - b));
    let range = if distance.is_some_and(|d| d <= NEARBY_RADIUS) {
        GroupRange::Nearby
    } else if observed_lane(local)
        .zip(observed_lane(remote).or_else(|| lanes::lane_at(&local["minimap"], other?)))
        .is_some_and(|(a, b)| a == b)
    {
        GroupRange::SameLane
    } else if distance.is_some() {
        GroupRange::Distant
    } else {
        GroupRange::Unknown
    };
    (range, distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(clock: i64, hits: u64, gpm: u64) -> Value {
        json!({"map":{"clock_time":clock},"player":{"last_hits":hits,"gpm":gpm}})
    }

    #[test]
    fn farm_uses_actual_observed_match_seconds_and_ignores_pause_duplicates() {
        let mut tracker = FarmTracker::default();
        // An observation starts mid-match. The initial 10 LH are not credited to this window.
        for n in 0..=22 {
            tracker.observe(1, &sample(300 + n * 10, 10 + n as u64, 300 + n as u64));
        }
        for _ in 0..120 {
            tracker.observe(1, &sample(520, 32, 322));
        }
        let pace = tracker.pace();
        assert_eq!(pace.window_secs, 180);
        assert_eq!(pace.cs_per_min, Some(6.0));
        assert_eq!(pace.gpm_change, Some(18.0));
        assert_eq!(tracker.samples.len(), 19);
        // Resume, jump, rewind and switch matches. Each requires new observations.
        tracker.observe(1, &sample(521, 33, 325));
        assert_eq!(tracker.pace().window_secs, 171);
        tracker.observe(1, &sample(590, 42, 340));
        assert_eq!(tracker.pace().cs_per_min, None);
        tracker.observe(1, &sample(580, 30, 300));
        assert_eq!(tracker.pace().window_secs, 0);
        tracker.observe(2, &sample(600, 54, 365));
        assert_eq!(tracker.pace().gpm, Some(365.0));
        assert_eq!(tracker.pace().window_secs, 0);
    }

    #[test]
    fn recovery_rates_require_continuous_game_time_and_reject_bursts_and_spending() {
        let packet = |clock: i64, mp: i64| {
            json!({"map":{"clock_time":clock},
            "hero":{"alive":true,"mana":mp,"max_mana":600,"health":400+clock,"max_health":1000},
            "player":{"gpm":325,"xpm":400}})
        };
        let mut tracker = PlayerTracker::default();
        for time in [0, 3, 6] {
            assert_eq!(
                tracker.observe(1, &packet(time, 100 + 2 * time)).mana_regen,
                None
            );
        }
        let measured = tracker.observe(1, &packet(9, 118));
        assert_eq!(measured.mana_regen, Some(2.0));
        assert_eq!(measured.hp_regen, Some(1.0));
        assert!(measured.mana_regen_estimated && measured.hp_regen_estimated);
        assert_eq!((measured.gpm, measured.xpm), (Some(325.0), Some(400.0)));
        for _ in 0..25 {
            assert_eq!(
                tracker.observe(1, &packet(9, 118)).mana_regen,
                measured.mana_regen
            );
        }
        assert_eq!(tracker.observe(1, &packet(10, 211)).mana_regen, Some(2.0));
        assert_eq!(tracker.observe(1, &packet(11, 3)).mana_regen, Some(2.0));
        assert_eq!(tracker.observe(1, &packet(40, 40)).mana_regen, None);
        assert_eq!(tracker.observe(2, &packet(49, 58)).mana_regen, None);
        let mut actual = packet(50, 58);
        actual["hero"]["mana_regen"] = json!(3.5);
        let supplied = tracker.observe(2, &actual);
        assert_eq!(supplied.mana_regen, Some(3.5));
        assert!(!supplied.mana_regen_estimated);
        let carried = tracker.observe(2, &packet(51, 10));
        assert_eq!(carried.mana_regen, Some(3.5));
        assert!(carried.mana_regen_estimated);
    }

    #[test]
    fn recent_regen_survives_a_cast_but_expires_without_confirming_observations() {
        let mut meter = ResourceTrend::default();
        for t in 0..=10 {
            for mp in [100 + 2 * t, 101 + 2 * t] {
                meter.observe(t as f64, Some(mp as f64), Some(1000.0), None);
            }
        }
        for t in 11..=55 {
            assert_eq!(
                meter.observe(t as f64, Some(1000.), Some(1000.), None),
                Some(2.0)
            );
        }
        assert_eq!(meter.observe(56., Some(1000.), Some(1000.), None), None);
    }

    #[test]
    fn learns_and_updates_both_rates_during_combat() {
        let mut tracker = PlayerTracker::default();
        let (mut hp, mut mp) = (400, 200);
        for t in 0..=50 {
            let mp_rate = if t < 24 { 3 } else { 6 };
            let packet = |hp, mp| {
                json!({"map":{"clock_time":t},
                "hero":{"name":"silencer","has_debuff":t % 2 == 0,"alive":true,
                    "health":hp,"max_health":1200,"mana":mp,"max_mana":700 + 10*(t/7)}})
            };
            hp += 5;
            mp += mp_rate;
            if t % 6 == 2 {
                mp += 70;
            }
            if t % 5 == 0 {
                hp += 40;
            }
            tracker.observe(1, &packet(hp, mp));
            if t % 4 == 0 {
                hp -= 26;
            }
            if t % 3 == 0 {
                mp -= 36;
            }
            let m = tracker.observe(1, &packet(hp, mp));
            if t >= 17 {
                assert_eq!(m.hp_regen, Some(5.0));
                if t < 24 || t >= 45 {
                    assert_eq!(m.mana_regen, Some(mp_rate as f64));
                }
            }
        }
        let dead = json!({"map":{"clock_time":51},"hero":{"name":"silencer","alive":false}});
        assert_eq!(tracker.observe(1, &dead).hp_regen, None);
    }

    #[test]
    fn group_range_compares_observed_positions() {
        let local = json!({"hero":{"xpos":-500,"ypos":-500}});
        assert_eq!(
            group_location(&local, &json!({"position":{"x":-750,"y":-500}})).0,
            GroupRange::Nearby
        );
        assert_eq!(
            group_location(&local, &json!({"position":{"x":5000,"y":4000}})).0,
            GroupRange::Distant
        );
        assert_eq!(group_location(&local, &json!({})).0, GroupRange::Unknown);
    }
}
