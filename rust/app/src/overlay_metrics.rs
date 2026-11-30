//! Local overlay calculations. Time windows use the Dota match clock.
mod lanes;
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

#[derive(Default)]
struct ResourceTrend {
    samples: VecDeque<(f64, f64)>,
    cap: Option<f64>,
    previous: Option<(f64, f64)>,
    measured: Option<(f64, f64)>,
}

impl ResourceTrend {
    fn observe(&mut self, clock: f64, amount: Option<f64>, cap: Option<f64>) -> Option<f64> {
        let (Some(amount), Some(cap)) = (amount, cap) else {
            *self = Self::default();
            return None;
        };
        if self.cap != Some(cap)
            || self
                .previous
                .is_some_and(|(t, _)| clock < t || clock - t > 12.0)
        {
            *self = Self::default();
        }
        self.cap = Some(cap);
        if let Some((time, value)) = self.previous {
            if amount < value {
                // A cast or hit spends points, but does not invalidate a recently
                // measured passive rate. Start a new measurement window.
                self.samples.clear();
            } else if self
                .measured
                .is_some_and(|(_, r)| amount - value > r * (clock - time + 1.0) + 2.0)
            {
                // An external restore or changed rate broke the old observation.
                self.samples.clear();
                self.measured = None;
            }
        }
        self.previous = Some((clock, amount));
        self.measured = self.measured.filter(|(time, _)| clock - time <= 16.0);
        if amount >= cap || amount < 0.0 {
            self.samples.clear();
            return self.measured.map(|(_, rate)| rate);
        }
        // Dota may emit several rising integer values during one clock second.
        // Compare the first sample of each second instead of treating these as jumps.
        if self
            .samples
            .back()
            .is_some_and(|(t, _)| clock.floor() == t.floor())
        {
            return self.measured.map(|(_, rate)| rate);
        }
        self.samples.push_back((clock, amount));
        while self.samples.front().is_some_and(|(t, _)| clock - t > 30.0) {
            self.samples.pop_front();
        }
        let &(start, value) = self.samples.front()?;
        let span = clock - start;
        if span >= 8.0 && self.samples.len() >= 4 && amount > value {
            let rate = (amount - value) / span;
            // Integer resource values and the one-second game timer introduce
            // rounding and phase error. A non-linear heal must not set the rate.
            if self
                .samples
                .iter()
                .all(|(t, v)| (v - (value + rate * (t - start))).abs() <= 1.25 + rate * 0.55)
            {
                self.measured = Some((clock, rate));
            }
        }
        self.measured.map(|(_, rate)| rate)
    }
}

#[derive(Default)]
pub struct PlayerTracker {
    provenance: Option<u64>,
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
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        for field in [
            "name",
            "level",
            "has_debuff",
            "permanent_buffs",
            "regen_rune",
            "clarity",
            "healing_salve",
        ] {
            raw["hero"][field].hash(&mut hasher);
        }
        for slot in [
            "slot0", "slot1", "slot2", "slot3", "slot4", "slot5", "neutral0",
        ] {
            raw["items"][slot]["name"].as_str().hash(&mut hasher);
        }
        let provenance = hasher.finish();
        if self.match_id != Some(match_id) || self.provenance != Some(provenance) {
            self.reset();
            self.match_id = Some(match_id);
            self.provenance = Some(provenance);
        }
        let mut result = PlayerMetrics {
            gpm: number(&raw["player"]["gpm"]),
            xpm: number(&raw["player"]["xpm"]),
            ..Default::default()
        };
        let hero = &raw["hero"];
        let Some(clock) = raw["map"]["clock_time"]
            .as_f64()
            .filter(|n| n.is_finite() && hero["alive"] != false)
        else {
            self.reset();
            return result;
        };
        let mp = self
            .mana
            .observe(clock, number(&hero["mana"]), number(&hero["max_mana"]));
        let hp = self
            .health
            .observe(clock, number(&hero["health"]), number(&hero["max_health"]));
        result.mana_regen = number(&hero["mana_regen"]).or(mp);
        result.hp_regen = number(&hero["health_regen"]).or(hp);
        result.hp_regen_estimated = hp.is_some() && number(&hero["health_regen"]).is_none();
        result.mana_regen_estimated = mp.is_some() && number(&hero["mana_regen"]).is_none();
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
        assert_eq!(tracker.observe(1, &packet(10, 211)).mana_regen, None);
        assert_eq!(tracker.observe(1, &packet(11, 3)).mana_regen, None);
        assert_eq!(tracker.observe(1, &packet(40, 40)).mana_regen, None);
        assert_eq!(tracker.observe(2, &packet(49, 58)).mana_regen, None);
        let mut actual = packet(50, 58);
        actual["hero"]["mana_regen"] = json!(3.5);
        let supplied = tracker.observe(2, &actual);
        assert_eq!(supplied.mana_regen, Some(3.5));
        assert!(!supplied.mana_regen_estimated);
    }

    #[test]
    fn recent_regen_survives_a_cast_but_expires_without_confirming_observations() {
        let mut meter = ResourceTrend::default();
        for t in 0..=10 {
            for mp in [100 + 2 * t, 101 + 2 * t] {
                meter.observe(t as f64, Some(mp as f64), Some(1000.0));
            }
        }
        assert_eq!(meter.observe(11., Some(30.), Some(1000.)), Some(2.0));
        assert_eq!(meter.observe(20., Some(28.), Some(1000.)), Some(2.0));
        assert_eq!(meter.observe(27., Some(24.), Some(1000.)), None);
        for t in 28..=39 {
            meter.observe(t as f64, Some((24 + 2 * (t - 27)) as f64), Some(1000.));
        }
        assert_eq!(meter.observe(40., Some(50.), Some(1000.)), Some(2.0));
        assert_eq!(meter.observe(41., Some(52.), Some(1100.)), None);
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
