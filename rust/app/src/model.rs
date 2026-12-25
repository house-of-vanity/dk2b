use serde::{Deserialize, Serialize};
use serde_json::Value;

mod build_purpose;
pub use build_purpose::BuildPurpose;

pub const PROTOCOL_VERSION: u32 = 15;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartySnapshot {
    /// Round-trip time of the latest successful regular sync, in milliseconds.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sync_ms: std::collections::BTreeMap<String, u64>,
    #[serde(default)]
    pub invisible: bool,
    #[serde(default)]
    pub local_game: Option<NetworkGame>,
    #[serde(default)]
    pub match_members: Vec<PartyPeer>,
    /// Compact player stats for the local HUD only. Presence views use contacts.
    #[serde(default)]
    pub opponent_stats: Vec<NetworkGame>,
    pub endpoint_id: String,
    #[serde(default)]
    pub invite_code: Option<String>,
    #[serde(default)]
    pub invite_expires: u64,
    #[serde(default)]
    pub invite_pending: bool,
    #[serde(default)]
    pub invite_error: Option<String>,
    pub nickname: String,
    #[serde(default)]
    pub avatar_hash: Option<String>,
    pub party_id: Option<String>,
    pub contacts: Vec<PartyPeer>,
    /// Remote members only. This endpoint is described by the fields above.
    pub members: Vec<PartyPeer>,
    pub incoming: Vec<PartyPeer>,
    pub outgoing: Vec<PartyPeer>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyPeer {
    #[serde(default)]
    pub game: Option<NetworkGame>,
    pub endpoint_id: String,
    pub nickname: String,
    #[serde(default)]
    pub avatar_hash: Option<String>,
    pub online: bool,
    pub probe: Option<PartyProbe>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkGame {
    pub match_id: String,
    pub hero: String,
    pub team: String,
    pub mode: String,
    pub clock: i64,
    pub level: Option<i64>,
    pub kills: Option<i64>,
    pub deaths: Option<i64>,
    pub assists: Option<i64>,
    pub last_hits: Option<i64>,
    pub gpm: Option<i64>,
    pub xpm: Option<i64>,
}
impl NetworkGame {
    pub fn from_frame(frame: &crate::team_state::TeamFrame) -> Self {
        let player = &frame.state["player"];
        Self {
            match_id: frame.dota_match_id.clone(),
            hero: frame.state["hero"]["name"]
                .as_str()
                .unwrap_or_default()
                .into(),
            team: frame.team.clone(),
            clock: frame.clock as i64,
            mode: String::new(),
            level: frame.state["hero"]["level"].as_i64(),
            kills: player["kills"].as_i64(),
            deaths: player["deaths"].as_i64(),
            assists: player["assists"].as_i64(),
            last_hits: player["last_hits"].as_i64(),
            gpm: player["gpm"].as_i64(),
            xpm: player["xpm"].as_i64(),
        }
    }
    pub fn valid(&self) -> bool {
        self.match_id.parse::<u64>().is_ok_and(|id| id > 0)
            && self.hero.len() <= 96
            && self.mode.len() <= 64
            && !self
                .hero
                .chars()
                .chain(self.mode.chars())
                .any(char::is_control)
            && matches!(self.team.as_str(), "radiant" | "dire")
            && self.clock.unsigned_abs() <= 1_000_000
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyProbe {
    pub requested_at: i64,
    pub completed_at: Option<i64>,
    pub version: Option<String>,
    pub rtt_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum PartyCommand {
    PublishInviteCode,
    RequestContact(String),
    AcceptContact(String),
    DeclineContact(String),
    SetInvisible(bool),
    AddContact(String),
    ForgetContact(String),
    Invite(String),
    Accept(String),
    Decline(String),
    Leave,
    SetNickname(String),
    Ping(String),
    RotateIdentity,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Health {
    pub recording: bool,
    pub received: u64,
    pub saved: u64,
    pub ignored: u64,
    pub last_received: Option<i64>,
    pub db_path: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchSummary {
    pub id: i64,
    pub dota_match_id: String,
    pub hero: String,
    pub mode: String,
    pub result: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub packets: i64,
    #[serde(default)]
    pub last_game_clock: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchDetail {
    #[serde(default)]
    pub recommendation_history: crate::replay::RecommendationHistory,
    #[serde(default)]
    pub activity: crate::store::ActivityAnalytics,
    #[serde(default)]
    pub death_analytics: crate::store::DeathAnalytics,
    #[serde(default)]
    pub graphs: Vec<GraphSample>,
    /// Retrospective labels for history only. AI reads its pinned GSI packet.
    #[serde(default)]
    pub combat: CombatHistory,
    #[serde(default)]
    pub snapshot_bytes: Option<u64>,
    #[serde(default)]
    pub replay: crate::replay::ReplayData,
    #[serde(default)]
    pub teammates: Vec<crate::team_state::TeamMember>,
    pub summary: MatchSummary,
    /// Selected GSI state. The wire key is retained for older clients that always select the latest packet.
    pub latest: Value,
    #[serde(default)]
    pub packet_id: i64,
    #[serde(default)]
    pub clock: Option<f64>,
    #[serde(default)]
    pub clock_bounds: Option<[f64; 2]>,
    #[serde(default)]
    pub requested_clock: Option<f64>,
    #[serde(default)]
    pub timeline: ArchiveTimeline,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CombatHistory {
    pub heroes: [Option<String>; 10],
    #[serde(default)]
    pub party_slots: [Option<ArchivedParticipant>; 10],
    pub kills: Vec<HeroKill>,
    /// Full recording's last observed sample per verified scoreboard slot.
    /// Do not substitute these values for a historical replay cursor.
    #[serde(default)]
    pub final_stats: [FinalPlayerStats; 10],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinalPlayerStats {
    pub kills: Option<u64>,
    pub deaths: Option<u64>,
    pub assists: Option<u64>,
    pub gpm: Option<u64>,
    pub xpm: Option<u64>,
    /// Explicit cumulative gold only; never GPM * duration or net worth.
    pub total_gold: Option<u64>,
    pub gold_balance: Option<u64>,
    pub observed_clock: Option<f64>,
    pub observed_kills_min: Option<u64>,
    pub observed_deaths_min: Option<u64>,
}

impl FinalPlayerStats {
    /// Reported counter, or a stronger lower bound from the deduplicated log.
    /// The second result indicates that the value is an observed minimum.
    pub fn kda_metric(&self, index: usize) -> (Option<u64>, bool) {
        let (reported, minimum) = match index {
            0 => (self.kills, self.observed_kills_min),
            1 => (self.deaths, self.observed_deaths_min),
            2 => (self.assists, None),
            _ => return (None, false),
        };
        if let Some(n) = minimum.filter(|n| *n > 0 && reported.is_none_or(|r| *n > r)) {
            (Some(n), true)
        } else {
            (reported, false)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ArchivedParticipant {
    Local,
    Peer {
        endpoint_id: String,
        nickname: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeroKill {
    pub clock: f64,
    pub killer: Option<u8>,
    pub victim: Option<u8>,
}

pub use dk2b_report_types::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind, TavernInterval};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReviewCursor {
    pub packet_id: i64,
    pub requested_clock: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportDraft {
    pub report_id: String,
    pub match_id: i64,
    pub cursor: ReviewCursor,
    pub comment: String,
    pub include_chat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Preparing,
    Sending,
    Sent,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportDelivery {
    #[serde(flatten)]
    pub draft: ReportDraft,
    pub endpoint: String,
    pub status: ReportStatus,
    /// Compressed bytes queued to QUIC and total payload size.
    #[serde(default)]
    pub progress: Option<(usize, usize)>,
    #[serde(default)]
    pub waiting_since_ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchSelection {
    pub id: i64,
    pub clock: Option<f64>,
}

impl MatchSelection {
    pub fn command(self) -> ClientCommand {
        match self.clock {
            Some(clock_seconds) => ClientCommand::SeekMatch {
                match_id: self.id,
                clock_seconds,
            },
            None => ClientCommand::SelectMatch(self.id),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UiSnapshot {
    #[serde(default)]
    pub live_recommendations: crate::replay::RecommendationHistory,
    #[serde(default)]
    pub live_activity: crate::store::ActivityAnalytics,
    #[serde(default)]
    pub live_death_analytics: crate::store::DeathAnalytics,
    #[serde(default)]
    pub live_combat: Option<CombatHistory>,
    #[serde(default)]
    pub live_timeline: ArchiveTimeline,
    #[serde(default)]
    pub live_graphs: Vec<GraphSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_stats: Option<crate::overlay_metrics::round::Summary>,
    #[serde(default = "crate::config::default_history_mb")]
    pub history_limit_mb: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_confirmation: Option<(String, usize)>,
    #[serde(default)]
    pub dev_mode: bool,
    #[serde(default)]
    pub report_uploads: std::collections::HashMap<i64, String>,
    #[serde(default)]
    pub report_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_delivery: Option<ReportDelivery>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai_settings_saved: bool,
    #[serde(default)]
    pub metrics: crate::overlay_metrics::PlayerMetrics,
    #[serde(default)]
    pub replay_run: Option<ReplayRun>,
    #[serde(default)]
    pub teammates: Vec<crate::team_state::TeamMember>,
    #[serde(default)]
    pub party: PartySnapshot,
    #[serde(default)]
    pub language: crate::i18n::Language,
    pub health: Health,
    pub live: Option<Value>,
    pub matches: Vec<MatchSummary>,
    pub selected: Option<MatchDetail>,
    pub ai_reply: Option<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub ai_requests: Vec<AiRequest>,
    #[serde(default)]
    pub live_match_id: Option<i64>,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(default)]
    pub farm: crate::overlay_metrics::FarmPace,
    #[serde(default)]
    pub overlay_plan: Option<OverlayPlan>,
    #[serde(default)]
    pub overlay_ai_enabled: bool,
}

/// A standalone push to subscribed local UIs. Never replaces their selected archive or chat.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TeamUpdate {
    pub match_id: Option<i64>,
    pub teammates: Vec<crate::team_state::TeamMember>,
}

#[derive(Serialize, Deserialize)]
pub struct TeamPush {
    pub team_update: TeamUpdate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_stats: Option<crate::overlay_metrics::round::Summary>,
    pub match_id: Option<i64>,
    #[serde(default)]
    pub last_received: Option<i64>,
    pub live: Option<Value>,
    pub metrics: crate::overlay_metrics::PlayerMetrics,
    pub farm: crate::overlay_metrics::FarmPace,
    pub plan: Option<OverlayPlan>,
}

#[derive(Serialize)]
pub struct LivePush<'a> {
    pub live_update: &'a LiveUpdate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplayRun {
    pub request_id: String,
    pub match_id: i64,
    pub cursor: ReviewCursor,
    pub pending: bool,
    pub plan: Option<OverlayPlan>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayPlan {
    #[serde(default)]
    pub task_errors: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub recommendations_started: bool,
    #[serde(default)]
    pub reference: Option<Value>,
    pub hero: String,
    pub combo: Vec<String>,
    pub purchases: Vec<PurchaseOption>,
    #[serde(default)]
    pub intents: Vec<BuildIntent>,
    #[serde(default)]
    pub selected_intent: String,
    pub generating: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseOption {
    pub item: String,
    pub reason: String,
    #[serde(default)]
    pub reason_ru: String,
    #[serde(default)]
    pub reasons: std::collections::BTreeMap<String, String>,
    pub cost: u64,
}

impl PurchaseOption {
    pub fn reason_for(&self, language: crate::i18n::Language) -> &str {
        if let Some(text) = self
            .reasons
            .get(language.code())
            .filter(|s| !s.trim().is_empty())
        {
            return text;
        }
        if language == crate::i18n::Language::Russian && !self.reason_ru.trim().is_empty() {
            return &self.reason_ru;
        }
        language.text(&self.reason)
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    #[test]
    fn legacy_purchase_remains_readable_and_new_reasons_use_registered_codes() {
        let mut pick:PurchaseOption=serde_json::from_value(serde_json::json!({"item":"blink","reason":"Close the gap.","reason_ru":"Сократить дистанцию.","cost":2250})).unwrap();
        assert_eq!(
            pick.reason_for(crate::i18n::Language::Japanese),
            "Close the gap."
        );
        pick.reasons.insert("ja".into(), "距離を詰める。".into());
        let saved = serde_json::to_value(&pick).unwrap();
        let restored: PurchaseOption = serde_json::from_value(saved).unwrap();
        assert_eq!(
            restored.reason_for(crate::i18n::Language::Japanese),
            "距離を詰める。"
        );
        assert_eq!(
            restored.reason_for(crate::i18n::Language::Russian),
            "Сократить дистанцию."
        );
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildIntent {
    pub id: String,
    #[serde(default, deserialize_with = "build_purpose::optional_purpose")]
    pub purpose: Option<BuildPurpose>,
    pub label: String,
    pub label_ru: String,
    pub purchases: Vec<PurchaseOption>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiRequest {
    pub id: String,
    pub match_id: Option<i64>,
    pub question: String,
    pub answer: String,
    pub status: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub anchor_packet_id: Option<i64>,
    #[serde(default)]
    pub requested_clock: Option<f64>,
    #[serde(default)]
    pub anchor_clock: Option<f64>,
    #[serde(default)]
    pub history_end_packet_id: Option<i64>,
    pub retry_of: Option<String>,
    pub progress: String,
    pub finish_reason: Option<String>,
    pub tool_trace: Value,
}
impl AiRequest {
    pub fn active(&self) -> bool {
        matches!(
            self.status.as_str(),
            "queued" | "running" | "streaming" | "tools"
        )
    }
}

pub use dk2b_ai_provider::{AiConfig, AiProvider};

/// Declarative AI demand, independent of presentation and native windows.
/// Identical purposes coalesce; None subscribes to every group exposed by the switcher.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayTask {
    Items {
        goal: Option<BuildPurpose>,
        limit: u8,
    },
    CombatCombo,
}
impl OverlayTask {
    pub fn normalize(tasks: Vec<Self>) -> Vec<Self> {
        let mut items = std::collections::BTreeMap::<Option<BuildPurpose>, u8>::new();
        let mut combo = false;
        for task in tasks {
            match task {
                Self::Items { goal, limit } => {
                    items
                        .entry(goal)
                        .and_modify(|n| *n = (*n).max(limit))
                        .or_insert(limit);
                }
                Self::CombatCombo => combo = true,
            }
        }
        let mut result: Vec<_> = items
            .into_iter()
            .map(|(goal, limit)| Self::Items { goal, limit })
            .collect();
        if combo {
            result.push(Self::CombatCombo);
        }
        result
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "command", content = "data", rename_all = "snake_case")]
pub enum ClientCommand {
    SetOverlayTasks(Vec<OverlayTask>),
    SetRecommendationsVisible(bool),
    SetDraftHero {
        match_id: i64,
        slot: u8,
        hero: Option<String>,
    },
    Refresh,
    SetReportEndpoint(String),
    SetDevMode(bool),
    SetHistoryLimitMb(u32),
    ConfirmDevExit(String),
    CancelDevExit,
    SaveDevNote {
        id: String,
        match_id: i64,
        clock: Option<f64>,
        comment: String,
    },
    DeleteDevNote(String),
    FinishDevNote(String),
    SendReport(ReportDraft),
    SubscribeTeamUpdates,
    SimulateOverlay {
        request_id: String,
        match_id: i64,
        cursor: ReviewCursor,
    },
    Party(PartyCommand),
    SetLanguage(crate::i18n::Language),
    SelectBuildIntent {
        match_id: i64,
        intent_id: String,
    },
    SetRecording(bool),
    RefreshOverlayPlan {
        match_id: i64,
    },
    SelectMatch(i64),
    SeekMatch {
        match_id: i64,
        clock_seconds: f64,
    },
    AskAi {
        question: String,
        #[serde(default)]
        match_id: Option<i64>,
        #[serde(default)]
        request_id: Option<String>,
        #[serde(default)]
        cursor: Option<ReviewCursor>,
    },
    RetryAi {
        request_id: String,
    },
    CancelAi {
        request_id: String,
    },
    SaveAi(AiConfig),
    InstallGsi,
    Shutdown,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

pub fn text_at(value: &Value, pointer: &str) -> String {
    match value.pointer(pointer) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}
