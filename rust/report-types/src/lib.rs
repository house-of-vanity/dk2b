//! Versioned, portable archive of one player's view of one Dota match.
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};

pub const VERSION: u32 = 1;
pub const DOTA_GAME_ID: &str = "dota2";
fn legacy_game_id() -> String {
    DOTA_GAME_ID.into()
}
pub const MAX_COMMENT_BYTES: usize = 8192;

/// Per-reviewer selection. Empty provider uses the receiver's environment defaults.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalystSettings {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveTimeline {
    pub notes: Vec<DevNote>,
    pub events: Vec<LocalCombatEvent>,
    pub tavern: Vec<TavernInterval>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DevNote {
    pub id: String,
    pub match_id: i64,
    pub packet_id: i64,
    pub clock: Option<f64>,
    pub comment: String,
    pub created_ms: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalCombatKind {
    Kill,
    Death,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalCombatEvent {
    pub clock: f64,
    pub kind: LocalCombatKind,
    pub other_slot: Option<i64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TavernInterval {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// Sealed, immutable game facts used for this match. Absent on legacy reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Value>,
    #[serde(default = "legacy_game_id")]
    pub game_id: String,
    pub version: u32,
    pub id: String,
    pub agent_version: String,
    #[serde(default)]
    pub nickname: String,
    pub comment: String,
    pub created_ms: i64,
    pub summary: Summary,
    pub cursor: Cursor,
    pub packets: Vec<Packet>,
    pub plans: Vec<Plan>,
    pub teammates: Vec<PeerObservation>,
    /// None when the player explicitly omitted their conversation.
    pub chat: Option<Vec<ChatTurn>>,
    pub timeline: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub dota_match_id: String,
    pub hero: String,
    pub mode: String,
    pub result: String,
    pub first_seen: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    pub packet_id: i64,
    pub requested_clock: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Packet {
    pub id: i64,
    pub session_id: i64,
    pub received_ms: i64,
    pub clock: Option<f64>,
    /// Real matches can contain hundreds of MB of snapshots. Decode only the
    /// packet being inspected, without building an object tree for every GSI.
    pub raw: Box<RawValue>,
}

impl Packet {
    pub fn state(&self) -> serde_json::Result<Value> {
        serde_json::from_str(self.raw.get())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub packet_id: i64,
    pub clock: Option<f64>,
    pub applied_ms: i64,
    /// An explicitly cleared plan supersedes the previous visible plan.
    pub plan: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerObservation {
    /// Stable within this report. No routing address for contacting this peer.
    pub peer: String,
    pub nickname: String,
    pub clock: f64,
    pub observed_clock: f64,
    pub received_ms: i64,
    pub stale: bool,
    pub state: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTurn {
    pub question: String,
    pub answer: String,
    pub status: String,
    pub packet_id: Option<i64>,
    pub clock: Option<f64>,
    pub created_ms: i64,
}

impl Report {
    pub fn packet(&self, id: i64) -> Option<&Packet> {
        let index = self
            .packets
            .binary_search_by_key(&id, |packet| packet.id)
            .ok()?;
        Some(&self.packets[index])
    }

    pub fn selected(&self) -> Option<&Packet> {
        self.packet(self.cursor.packet_id)
    }

    pub fn plan_at(&self, packet_id: i64, clock: Option<f64>) -> Option<&Value> {
        self.plans
            .iter()
            .rev()
            .find(|change| {
                change.packet_id <= packet_id && change.clock.zip(clock).is_none_or(|(a, b)| a <= b)
            })?
            .plan
            .as_ref()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!("Unsupported report format {}", self.version));
        }
        uuid::Uuid::parse_str(&self.id).map_err(|_| "Invalid report UUID")?;
        if self.comment.trim().is_empty() || self.comment.len() > MAX_COMMENT_BYTES {
            return Err("Invalid report comment".into());
        }
        if self.packets.is_empty()
            || self.packets.windows(2).any(|w| w[0].id >= w[1].id)
            || self.packets.iter().any(|p| {
                p.id <= 0
                    || p.session_id <= 0
                    || !p.clock.is_none_or(f64::is_finite)
                    || !p.raw.get().trim_start().starts_with('{')
            })
        {
            return Err("Expected ordered match packets with unique IDs".into());
        }
        if self.selected().is_none() || !self.cursor.requested_clock.is_none_or(f64::is_finite) {
            return Err("The report cursor does not identify a recorded packet".into());
        }
        if self
            .plans
            .windows(2)
            .any(|w| w[0].packet_id > w[1].packet_id)
            || self.plans.iter().any(|p| {
                self.packet(p.packet_id).is_none()
                    || !p.clock.is_none_or(f64::is_finite)
                    || p.plan.as_ref().is_some_and(|v| !v.is_object())
            })
        {
            return Err("Invalid recorded recommendation".into());
        }
        if self.teammates.iter().any(|p| {
            p.peer.is_empty()
                || !p.clock.is_finite()
                || !p.observed_clock.is_finite()
                || !p.state.is_object()
        }) {
            return Err("Invalid teammate observation".into());
        }
        if self.chat.iter().flatten().any(|turn| {
            turn.packet_id.is_some_and(|id| self.packet(id).is_none())
                || !turn.clock.is_none_or(f64::is_finite)
        }) {
            return Err("Invalid player chat cursor".into());
        }
        Ok(())
    }
}
