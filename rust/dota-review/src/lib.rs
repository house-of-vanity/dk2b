//! Portable Dota review components: no game process, filesystem, or database.
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub mod graphs;
pub mod dashboard;
pub mod kill_feed;
pub mod combat_strip;
pub mod theme;
pub mod i18n {
    pub use dk2b_locales::Language;
    pub fn lang(ui: &egui::Ui) -> Language {
        ui.ctx()
            .data(|d| {
                d.get_temp::<&'static dk2b_locales::Locale>(egui::Id::new("dk2b_locale"))
                    .map(|l| l.language())
                    .or_else(|| d.get_temp::<Language>(egui::Id::new("reference-language")))
            })
            .unwrap_or_default()
    }
    pub fn tr<'a>(ui: &egui::Ui, key: &'a str) -> &'a str {
        lang(ui).text(key)
    }
}
mod model {
    pub use crate::GraphSample;
    pub use dk2b_report_types::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind};
}
pub fn clock_label(seconds: f64) -> String {
    let secs = (seconds.trunc() as i64).unsigned_abs();
    format!(
        "{}{}:{:02}",
        if seconds < 0.0 { "−" } else { "" },
        secs / 60,
        secs % 60
    )
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphSample {
    pub radiant_kills: Option<f64>,
    pub dire_kills: Option<f64>,
    pub radiant_net_worth: Option<f64>,
    pub dire_net_worth: Option<f64>,
    pub clock: f64,
    pub gpm: Option<f64>,
    pub xpm: Option<f64>,
    pub gold: Option<f64>,
    pub team_gold_lead: Option<f64>,
    pub kill_lead: Option<f64>,
}

pub fn player_slot(player: &Value, team: Option<&str>) -> Option<u64> {
    if let Some(index) = player["team_slot"].as_u64().filter(|n| *n < 5) {
        match team {
            Some("radiant") => return Some(index),
            Some("dire") => return Some(5 + index),
            _ => {}
        }
    }
    match (player["player_slot"].as_u64()?, team) {
        (slot @ 128..=132, Some("dire")) => Some(slot - 128 + 5),
        // Plain participant IDs can be interleaved between the two teams.
        // Older agents sent only this ID. Never let it displace an assigned hero.
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|v| v.is_finite() && *v >= 0.)
}
fn total(raw: &Value, side: &str) -> Option<f64> {
    let team = raw["player"][side].as_object()?;
    let mut slots = [None; 5];
    let name = if side == "team2" { "radiant" } else { "dire" };
    for p in team.values() {
        if p["team_name"].as_str().is_some_and(|t| t != name) {
            continue;
        }
        let i = crate::player_slot(p, Some(name)).map(|i| (i % 5) as usize)?;
        if slots[i].is_some() {
            return None;
        }
        slots[i] = number(&p["net_worth"]);
    }
    slots.into_iter().try_fold(0., |sum, v| Some(sum + v?))
}
// At the horn Dota reports cumulative income divided by near-zero elapsed
// match time. The raw rate is not useful until enough game time has elapsed.
const RATE_START: f64 = 30.;
pub fn graph_sample(clock: f64, raw: &Value) -> GraphSample {
    let radiant_net_worth = total(raw, "team2");
    let dire_net_worth = total(raw, "team3");
    let radiant_kills = number(&raw["map"]["radiant_score"]);
    let dire_kills = number(&raw["map"]["dire_score"]);
    GraphSample {
        clock,
        gpm: (clock >= RATE_START)
            .then(|| number(&raw["player"]["gpm"]))
            .flatten(),
        xpm: (clock >= RATE_START)
            .then(|| number(&raw["player"]["xpm"]))
            .flatten(),
        gold: number(&raw["player"]["gold"]).or_else(|| {
            Some(
                number(&raw["player"]["gold_reliable"])?
                    + number(&raw["player"]["gold_unreliable"])?,
            )
        }),
        radiant_net_worth,
        dire_net_worth,
        radiant_kills,
        dire_kills,
        team_gold_lead: radiant_net_worth.zip(dire_net_worth).map(|(a, b)| a - b),
        kill_lead: radiant_kills.zip(dire_kills).map(|(a, b)| a - b),
    }
}
pub mod activity;
pub mod offline_stats;
pub mod advanced_stats;
pub mod vision_actions;
pub mod replay_tracks;
pub mod deaths;
mod entities;
pub mod icons;
pub mod inventory;
pub mod lanes;
pub mod phosphor;
pub mod readiness;
pub mod recommendation_log;
pub mod recommendations;
pub mod review_activity;
pub mod review_map;
pub mod timeline;
pub mod timeline_analytics;
mod desktop {
    pub use crate::theme::surface;
}
use i18n::{lang, tr};
const GREEN: egui::Color32 = egui::Color32::from_rgb(104, 221, 170);
const MUTED: egui::Color32 = egui::Color32::from_rgb(154, 169, 186);
pub use entities::hero_title;
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
pub mod hero_identity;
pub mod hud;
pub mod report;
pub mod scoreboard;
