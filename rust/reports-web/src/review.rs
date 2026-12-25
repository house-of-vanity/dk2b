use dk2b_report_types::{Cursor, Packet, PeerObservation, Report};
use serde_json::Value;

pub struct Review {
    #[cfg(all(feature = "ravenswatch", target_arch = "wasm32"))]
    pub raven: Option<ravenswatch_buddy::plugin::ReportViewer>,
    offline_tracks: Option<dota_review::replay_tracks::Tracks>,
    pub report: Report,
    pub offline_stats: Option<dota_review::offline_stats::OfflineStats>,
    pub offline_chat: Option<dk2b_report_types::ReplayChat>,
    pub cursor: Cursor,
    /// The ids are ordered by game time, then by capture order during a pause.
    times: Vec<(f64, i64)>,
    pub frame: Option<(Value, Vec<PeerObservation>)>,
    pub frame_cursor: Option<Cursor>,
    pub formatted: Option<String>,
    pub failed_frame: bool,
    pub loading: Option<Cursor>,
    pub heroes: [Option<String>; 10],
    pub index: Option<dota_review::report::ReviewIndex>,
    pub index_error: Option<String>,
    pub timeline: dk2b_report_types::ArchiveTimeline,
}

impl Review {
    pub fn new(report: Report) -> Result<Self, String> {
        if !crate::plugins::supports(&report.game_id) {
            return Err(format!("Unsupported report game: {}", report.game_id));
        }
        if report.selected().is_none() {
            return Err("The selected packet is missing from this report".into());
        }
        let mut times: Vec<_> = report
            .packets
            .iter()
            .filter_map(|packet| Some((packet.clock?, packet.id)))
            .collect();
        times.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Ok(Self {
            #[cfg(all(feature = "ravenswatch", target_arch = "wasm32"))]
            raven: None,
            // The sender's consent covers both Buddy AI and replay game chat.
            offline_chat: report
                .chat
                .as_ref()
                .and_then(|_| report.timeline.get("offline_chat"))
                .and_then(|v| {
                    serde_json::from_value::<dk2b_report_types::ReplayChat>(v.clone()).ok()
                })
                .filter(|chat| chat.validate()),
            offline_tracks: report
                .timeline
                .get("offline_tracks")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            offline_stats: report
                .timeline
                .get("offline_stats")
                .and_then(|v| {
                    serde_json::from_value::<dota_review::offline_stats::OfflineStats>(v.clone())
                        .ok()
                })
                .filter(|s| s.has_data()),
            heroes: report
                .timeline
                .get("heroes")
                .and_then(|heroes| serde_json::from_value(heroes.clone()).ok())
                .unwrap_or_default(),
            timeline: serde_json::from_value(report.timeline.clone()).unwrap_or_default(),
            cursor: report.cursor,
            report,
            times,
            index: None,
            index_error: None,
            frame: None,
            frame_cursor: None,
            formatted: None,
            loading: None,
            failed_frame: false,
        })
    }

    pub fn combat(&self) -> dota_review::scoreboard::Combat {
        let empty = Value::Null;
        let raw = self.frame.as_ref().map(|(raw, _)| raw).unwrap_or(&empty);
        dota_review::scoreboard::Combat {
            heroes: self.heroes.clone(),
            party_names: serde_json::from_value::<[Option<String>; 10]>(
                self.report.timeline["party_names"].clone(),
            )
            .unwrap_or_default()
            .map(|name| {
                name.map(|n| {
                    if n.is_empty() {
                        self.report.nickname.clone()
                    } else {
                        n
                    }
                })
            }),
            kills: serde_json::from_value(self.report.timeline["kills"].clone()).unwrap_or_else(
                |_| {
                    let local = dota_review::player_slot(
                        &raw["player"],
                        raw["player"]["team_name"].as_str(),
                    )
                    .map(|n| n as u8);
                    self.timeline
                        .events
                        .iter()
                        .filter_map(|e| {
                            let actor = local?;
                            let other = e
                                .other_slot
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| *n < 10);
                            Some(dota_review::scoreboard::HeroKill {
                                clock: e.clock,
                                killer: if e.kind == dk2b_report_types::LocalCombatKind::Kill {
                                    Some(actor)
                                } else {
                                    other
                                },
                                victim: if e.kind == dk2b_report_types::LocalCombatKind::Death {
                                    Some(actor)
                                } else {
                                    other
                                },
                            })
                        })
                        .collect()
                },
            ),
        }
    }

    pub fn packet(&self) -> &Packet {
        self.report
            .packet(self.cursor.packet_id)
            .expect("cursor must refer to this report")
    }

    pub fn clock(&self) -> Option<f64> {
        #[cfg(all(feature = "ravenswatch", target_arch = "wasm32"))]
        if let Some(raven) = &self.raven { return Some(raven.clock()); }
        self.cursor.requested_clock.or(self.packet().clock)
    }

    pub fn bounds(&self) -> Option<(f64, f64)> {
        Some((self.times.first()?.0, self.times.last()?.0))
    }

    pub fn seek(&mut self, clock: f64) {
        if !self.times.is_empty() {
            let pos = self
                .times
                .partition_point(|p| p.0 <= clock)
                .saturating_sub(1);
            self.set_cursor(Cursor {
                packet_id: self.times[pos].1,
                requested_clock: Some(clock),
            });
        }
    }

    pub fn step(&mut self, delta: isize) {
        if let Ok(index) = self
            .report
            .packets
            .binary_search_by_key(&self.cursor.packet_id, |p| p.id)
        {
            let packet = &self.report.packets[index
                .saturating_add_signed(delta)
                .min(self.report.packets.len() - 1)];
            self.set_cursor(Cursor {
                packet_id: packet.id,
                requested_clock: packet.clock,
            });
        }
    }

    pub fn displayed_cursor(&self) -> Cursor {
        self.frame_cursor.unwrap_or(self.cursor)
    }

    pub fn displayed_clock(&self) -> Option<f64> {
        let cursor = self.displayed_cursor();
        cursor
            .requested_clock
            .or_else(|| self.report.packet(cursor.packet_id).and_then(|p| p.clock))
    }

    pub fn needs_frame(&self) -> bool {
        !crate::plugins::full_view(&self.report.game_id) && self.frame_cursor != Some(self.cursor) && self.loading.is_none() && !self.failed_frame
    }

    pub fn accept_frame(&mut self, cursor: Cursor, mut value: (Value, Vec<PeerObservation>)) {
        if self.cursor == cursor {
            if let Some(tracks) = &self.offline_tracks {
                let clock = cursor
                    .requested_clock
                    .or_else(|| self.report.packet(cursor.packet_id).and_then(|p| p.clock));
                dota_review::replay_tracks::apply_recent(&mut value.0, tracks, clock);
            }
            self.frame = Some(value);
            self.frame_cursor = Some(cursor);
            self.formatted = None;
        }
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        if self.cursor != cursor {
            // Keep the entire last complete dashboard visible until its replacement arrives.
            self.failed_frame = false;
        }
        self.cursor = cursor;
    }
}

pub fn clock_text(time: Option<f64>) -> String {
    time.map_or_else(
        || "—".into(),
        |seconds| {
            let n = (seconds as i64).unsigned_abs();
            format!(
                "{}{}:{:02}",
                if seconds < 0. { "−" } else { "" },
                n / 60,
                n % 60
            )
        },
    )
}

pub fn entity_name(id: &str) -> String {
    let id = id
        .trim_start_matches("npc_dota_hero_")
        .trim_start_matches("item_");
    id.split('_')
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters
                .next()
                .map(|first| format!("{}{}", first.to_uppercase(), letters.as_str()))
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opens_exact_anchor_and_restores_it_after_scrubbing_over_pause() {
        let r = serde_json::from_value(json!({
            "version":1,"agent_version":"test","id":"test","comment":"why","created_ms":0,
            "summary":{"dota_match_id":"42","hero":"weaver","mode":"","result":"","first_seen":0,"last_seen":0},
            "cursor":{"packet_id":18,"requested_clock":104.5},
            "packets":[
                {"id":17,"session_id":1,"clock":90,"received_ms":0,"raw":null},
                {"id":18,"session_id":1,"clock":100,"received_ms":1,"raw":null},
                {"id":19,"session_id":1,"clock":100,"received_ms":2,"raw":null},
                {"id":20,"session_id":1,"clock":120,"received_ms":3,"raw":null}
            ], "plans":[],"teammates":[],"chat":null,"timeline":{}
        })).unwrap();
        let mut view = Review::new(r).unwrap();
        assert!(view.heroes.iter().all(Option::is_none));
        assert!(view.timeline.events.is_empty());
        assert_eq!(view.packet().id, 18);
        assert_eq!(view.clock(), Some(104.5));
        assert_eq!(view.bounds(), Some((90., 120.)));
        view.step(1);
        assert_eq!(view.packet().id, 19);
        view.seek(116.);
        assert_eq!(view.packet().id, 19);
        view.set_cursor(view.report.cursor);
        assert_eq!(view.packet().id, 18);
        assert_eq!(clock_text(Some(-61.)), "−1:01");
        assert_eq!(entity_name("item_power_treads"), "Power Treads");
        assert!(
            view.frame.is_none()
                && view.formatted.is_none()
                && !view.failed_frame
                && view.loading.is_none()
        );
        let anchor = view.cursor;
        view.accept_frame(anchor, (json!({"hero":"weaver"}), vec![]));
        view.formatted = Some("old snapshot".into());
        view.seek(120.);
        assert_eq!(view.displayed_cursor(), anchor);
        assert!(view.needs_frame());
        assert_eq!(view.frame.as_ref().unwrap().0["hero"], "weaver");
        view.accept_frame(anchor, (json!({"hero":"stale"}), vec![]));
        assert_eq!(view.frame.as_ref().unwrap().0["hero"], "weaver");
        view.accept_frame(view.cursor, (json!({"hero":"new"}), vec![]));
        assert!(!view.needs_frame());
        assert_eq!(view.frame.as_ref().unwrap().0["hero"], "new");
        assert!(view.formatted.is_none());
    }
}
