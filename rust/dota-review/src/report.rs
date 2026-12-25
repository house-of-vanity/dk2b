//! Review index computed from the same observation accumulators as the native recorder.
use crate::{
    GraphSample,
    activity::{ActivityAnalytics, ActivityState},
    deaths::{DeathAnalytics, Scan},
    graph_sample,
    recommendations::{RecommendationHistory, history},
};
use dk2b_report_types::{ArchiveTimeline, LocalCombatKind, Packet, Report};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub const INDEX_VERSION: u32 = 2;
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ReviewIndex {
    pub version: u32,
    pub activity: ActivityAnalytics,
    pub deaths: DeathAnalytics,
    pub graphs: Vec<GraphSample>,
    pub recommendations: RecommendationHistory,
}
pub struct Builder {
    activity: ActivityState,
    deaths: Scan,
    graphs: BTreeMap<i64, GraphSample>,
    first: f64,
    step: f64,
}
impl Builder {
    pub fn new(report: &Report) -> Self {
        let first = report
            .packets
            .iter()
            .filter_map(|p| p.clock)
            .filter(|v| v.is_finite())
            .fold(f64::INFINITY, f64::min);
        let last = report
            .packets
            .iter()
            .filter_map(|p| p.clock)
            .filter(|v| v.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        Self {
            activity: Default::default(),
            deaths: Default::default(),
            graphs: Default::default(),
            first: if first.is_finite() { first } else { 0. },
            step: ((last - first) / 180.).ceil().max(15.),
        }
    }
    pub fn observe(&mut self, packet: &Packet) {
        let Ok(raw) = packet.state() else {
            self.activity.break_continuity();
            self.deaths.break_continuity();
            return;
        };
        self.deaths
            .observe(packet.session_id, packet.received_ms, packet.clock, &raw);
        if let Some(clock) = packet.clock.filter(|v| v.is_finite()) {
            self.activity.observe(packet.session_id, clock, &raw);
            self.graphs.insert(
                ((clock - self.first) / self.step).floor() as i64,
                graph_sample(clock, &raw),
            );
        } else {
            self.activity.break_continuity();
        }
    }
    pub fn finish(self, report: &Report) -> ReviewIndex {
        let timeline: ArchiveTimeline =
            serde_json::from_value(report.timeline.clone()).unwrap_or_default();
        let times = timeline
            .events
            .iter()
            .filter(|e| e.kind == LocalCombatKind::Death && e.clock.is_finite())
            .map(|e| e.clock)
            .collect();
        ReviewIndex {
            version: INDEX_VERSION,
            activity: self.activity.data,
            deaths: self.deaths.result(times),
            graphs: self.graphs.into_values().collect(),
            recommendations: history(&report.plans),
        }
    }
}
pub fn index(report: &Report) -> ReviewIndex {
    let mut builder = Builder::new(report);
    for packet in &report.packets {
        builder.observe(packet);
    }
    builder.finish(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn legacy_dota_archive_builds_shared_review_without_fake_facts() {
        let report:Report=serde_json::from_value(json!({
            "version":1,"id":"00000000-0000-0000-0000-000000000001","agent_version":"test","comment":"review","created_ms":0,
            "summary":{"dota_match_id":"1","hero":"sniper","mode":"","result":"","first_seen":0,"last_seen":1000},
            "cursor":{"packet_id":2,"requested_clock":32.},
            "packets":[{"id":1,"session_id":1,"received_ms":0,"clock":30.,"raw":{"hero":{"name":"npc_dota_hero_sniper","alive":true,"xpos":1,"ypos":0},"player":{"gold":100,"gpm":450},"items":{"slot0":{"name":"item_boots"}}}},
                {"id":2,"session_id":1,"received_ms":2000,"clock":32.,"raw":{"hero":{"name":"npc_dota_hero_sniper","alive":true,"xpos":2,"ypos":0},"player":{"gold":110,"gpm":455},"items":{"slot0":{"name":"item_boots"},"slot1":{"name":"item_blink"}}}}],
            "plans":[],"teammates":[],"chat":null,"timeline":{"events":[],"notes":[],"tavern":[]}
        })).unwrap();
        assert_eq!(report.game_id, "dota2");
        let index = index(&report);
        assert_eq!(index.graphs[0].gold, Some(110.));
        assert_eq!(index.activity.items[0].item, "blink");
        assert_eq!(
            index
                .activity
                .presence
                .iter()
                .map(|p| p.seconds)
                .sum::<f64>(),
            2.
        );
        assert!(index.deaths.deaths.is_empty());
    }
}
