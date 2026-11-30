use crate::overlay_metrics::world_position;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trend {
    Closing,
    Opening,
}

#[derive(Default)]
pub struct Samples(VecDeque<(i64, f64)>);

impl Samples {
    pub fn observe(
        &mut self,
        clock: f64,
        local: &Value,
        peer_clock: f64,
        peer: &Value,
    ) -> Option<Trend> {
        let pair = world_position(local).zip(world_position(peer));
        let Some(((x, y), (a, b))) = pair.filter(|_| {
            local["hero"]["alive"] == true
                && peer["hero"]["alive"] == true
                && local["map"]["paused"] != true
                && (clock - peer_clock).abs() <= 3.
        }) else {
            self.0.clear();
            return None;
        };
        self.push(clock.floor() as i64, (x - a).hypot(y - b))
    }

    fn push(&mut self, tick: i64, distance: f64) -> Option<Trend> {
        if let Some(&(last, _)) = self.0.back() {
            if tick < last || tick - last > 3 {
                self.0.clear();
            } else if tick == last {
                self.0.pop_back();
            }
        }
        self.0.retain(|(t, _)| tick - t <= 6);
        self.0.push_back((tick, distance));
        if self.0.len() < 4 || tick - self.0.front()?.0 < 4 {
            return None;
        }
        // A median slope ignores a single backwards step around a tree.
        let mut slopes = Vec::with_capacity(21);
        for (i, &(start, from)) in self.0.iter().enumerate() {
            for &(end, to) in self.0.iter().skip(i + 1) {
                if end - start >= 2 {
                    slopes.push((to - from) / (end - start) as f64);
                }
            }
        }
        slopes.sort_unstable_by(f64::total_cmp);
        let middle = slopes.len() / 2;
        let speed = (slopes[middle] + slopes[(slopes.len() - 1) / 2]) * 0.5;
        if speed < -25. {
            Some(Trend::Closing)
        } else if speed > 25. {
            Some(Trend::Opening)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_trend_ignores_detours_jitter_duplicate_ticks_and_discontinuities() {
        let classify = |values: &[f64]| {
            let mut series = Samples::default();
            values
                .iter()
                .enumerate()
                .fold(None, |_, (i, d)| series.push(i as i64, *d))
        };
        assert_eq!(
            classify(&[1400., 1200., 1020., 1090., 840., 710.]),
            Some(Trend::Closing)
        );
        assert_eq!(
            classify(&[710., 840., 1090., 1020., 1200., 1400.]),
            Some(Trend::Opening)
        );
        assert_eq!(classify(&[995., 1020., 990., 1010., 1000.]), None);
        let mut samples = Samples::default();
        for i in 0..6 {
            samples.push(i, 500. + i as f64 * 100.);
        }
        assert_eq!(samples.push(5, 1000.), Some(Trend::Opening));
        assert_eq!(samples.push(20, 250.), None);
        assert_eq!(samples.push(3, 1600.), None);
    }
}
