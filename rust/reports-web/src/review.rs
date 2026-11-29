use dk2b_report_types::{Cursor, Packet, PeerObservation, Report};
use serde_json::Value;

pub struct Review {
    pub report: Report,
    pub cursor: Cursor,
    /// The ids are ordered by game time, then by capture order during a pause.
    times: Vec<(f64, i64)>,
    pub frame: Option<(Value, Vec<PeerObservation>)>,
    pub formatted: Option<String>,
    pub failed_frame: bool,
    pub loading: Option<Cursor>,
    pub timeline: dk2b_report_types::ArchiveTimeline,
}

impl Review {
    pub fn new(report: Report) -> Result<Self, String> {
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
            timeline: serde_json::from_value(report.timeline.clone()).unwrap_or_default(),
            cursor: report.cursor,
            report,
            times,
            frame: None,
            formatted: None,
            loading: None,
            failed_frame: false,
        })
    }

    pub fn packet(&self) -> &Packet {
        self.report
            .packet(self.cursor.packet_id)
            .expect("cursor must refer to this report")
    }

    pub fn clock(&self) -> Option<f64> {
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

    #[cfg(test)]
    pub fn slider(&mut self, ui: &mut egui::Ui, low: f64, high: f64) -> egui::Response {
        let mut clock = self.clock().unwrap_or(low);
        ui.spacing_mut().slider_width = (ui.available_width() - 1.).max(1.);
        let response = ui.add_enabled(
            high > low,
            egui::Slider::new(&mut clock, low..=high)
                .show_value(false)
                // Imported fractional anchors must survive rendering, including on a pause.
                .clamping(egui::SliderClamping::Edits)
                .step_by(1.),
        );
        if response.changed() {
            self.seek(clock);
        }
        response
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

    pub fn set_cursor(&mut self, cursor: Cursor) {
        if self.cursor != cursor {
            self.frame = None;
            self.formatted = None;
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
        assert!(view.timeline.events.is_empty());
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view.slider(ui, 90., 120.));
        });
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
    }
}
