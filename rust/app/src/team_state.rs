//! The portion of a player's GSI that can be shared with agents in the same match.
//! Absence is meaningful: a missing slot, ability or health value must not become zero.
mod archive;
pub mod proximity;
pub use archive::{history_at, history_known_at, initialize, proximity_at, record, record_stale};

// GSI sends a heartbeat every ten seconds. Two missed heartbeats plus jitter
// are enough to treat an ally's last observed cooldown as historical.
pub const STALE_AFTER_MS: i64 = 25_000;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamFrame {
    pub dota_match_id: String,
    pub account_id: String,
    pub team: String,
    pub clock: f64,
    pub state: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamMember {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proximity_trend: Option<proximity::Trend>,
    pub endpoint_id: String,
    pub nickname: String,
    pub frame: TeamFrame,
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamDelta {
    clock: f64,
    patch: Value,
}

const HERO_NUM: &[&str] = &[
    "level",
    "health",
    "max_health",
    "mana",
    "max_mana",
    "respawn_seconds",
    "buyback_cost",
    "buyback_cooldown",
    crate::readiness::death::BUYBACK_LIFE,
];
const HERO_BOOL: &[&str] = &[
    "alive",
    "stunned",
    "silenced",
    "hexed",
    "muted",
    "disarmed",
    "rooted",
    "break",
    "smoked",
    "has_debuff",
    "magicimmune",
    "invulnerable",
    "aghanims_scepter",
    "aghanims_shard",
];
const PLAYER_NUM: &[&str] = &[
    "player_slot",
    "team_slot",
    "kills",
    "deaths",
    "assists",
    "gold",
    "gpm",
    "xpm",
    "net_worth",
    "last_hits",
    "denies",
];
const SLOT_NUM: &[&str] = &[
    "level",
    "cooldown",
    "mana_cost",
    "charges",
    "max_charges",
    "charge_cooldown",
];
const SLOT_BOOL: &[&str] = &[
    "ultimate",
    "passive",
    "can_cast",
    "mana_can_cast",
    "ability_active",
];

fn fields(v: &Value, numbers: &[&str], flags: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    for &key in numbers {
        if v[key].is_number() {
            out.insert(key.into(), v[key].clone());
        }
    }
    for &key in flags {
        if v[key].is_boolean() {
            out.insert(key.into(), v[key].clone());
        }
    }
    out
}

fn entity_name(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        !s.is_empty() && s.len() <= 100 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}

fn slots(raw: &Value, prefixes: &[&str]) -> Option<Value> {
    let mut slots = Map::new();
    for (slot, entry) in raw.as_object()? {
        if !prefixes.iter().any(|p| {
            slot.strip_prefix(p).is_some_and(|s| {
                s.len() <= 2 && !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
            })
        }) {
            continue;
        }
        let Some(name) = entity_name(&entry["name"]).filter(|s| *s != "empty") else {
            continue;
        };
        let mut data = fields(entry, SLOT_NUM, SLOT_BOOL);
        if (slot.starts_with("ability") || name == "item_tpscroll")
            && entry["max_cooldown"].is_number()
        {
            data.insert("max_cooldown".into(), entry["max_cooldown"].clone());
        }
        data.insert("name".into(), json!(name));
        slots.insert(slot.clone(), data.into());
    }
    Some(slots.into())
}

fn project(raw: &Value) -> Value {
    let mut state = Map::new();
    if let Some(edits) = raw.get(crate::draft::EDITS).filter(|v| crate::draft::valid_edits(v)) {
        state.insert(crate::draft::EDITS.into(), edits.clone());
    }
    if raw["drafting"] == true {
        state.insert("drafting".into(), json!(true));
    }
    let mut hero = fields(&raw["hero"], HERO_NUM, HERO_BOOL);
    if let Some(name) = entity_name(&raw["hero"]["name"]) {
        hero.insert("name".into(), json!(name));
    }
    state.insert("hero".into(), hero.into());
    state.insert(
        "player".into(),
        fields(&raw["player"], PLAYER_NUM, &[]).into(),
    );
    if let Some(abilities) = slots(&raw["abilities"], &["ability"]) {
        state.insert("abilities".into(), abilities);
    }
    if let Some(items) = slots(
        &raw["items"],
        &["slot", "stash", "backpack", "teleport", "neutral"],
    ) {
        state.insert("items".into(), items);
    }
    if let Some((x, y)) = raw["position"]["x"]
        .as_f64()
        .zip(raw["position"]["y"].as_f64())
    {
        // Keep the original JSON representation for deterministic equality of integral coordinates.
        if x.is_finite() && y.is_finite() {
            state.insert(
                "position".into(),
                json!({"x":raw["position"]["x"],"y":raw["position"]["y"]}),
            );
        }
    }
    if let Some(intent) = raw["build_intent"].as_str().filter(|s| known_intent(s)) {
        state.insert("build_intent".into(), json!(intent));
    }
    if let Some(lane @ ("top" | "mid" | "bot")) = raw["lane"].as_str() {
        state.insert("lane".into(), json!(lane));
    }
    if let Some(combo) = raw["combo"]
        .as_array()
        .filter(|c| c.len() <= 8 && !c.is_empty() && c.iter().all(|v| entity_name(v).is_some()))
    {
        state.insert("combo".into(), json!(combo));
    }
    if let Some(raw_metrics) = raw.get("metrics")
        && let Ok(metrics) =
            serde_json::from_value::<crate::overlay_metrics::PlayerMetrics>(raw_metrics.clone())
        && [
            metrics.mana_regen,
            metrics.hp_regen,
            metrics.gpm,
            metrics.xpm,
        ]
        .into_iter()
        .flatten()
        .all(|v| v.is_finite() && v >= 0.0)
    {
        state.insert("metrics".into(), metric_fields(&metrics));
    }
    state.into()
}

fn known_intent(key: &str) -> bool {
    crate::model::BuildPurpose::ALL
        .iter()
        .any(|p| p.key() == key)
}

// JSON Merge Patch reserves null for deletions. Unknown rates are absent on
// the wire, so a previously measured rate can reliably become unknown again.
fn metric_fields(metrics: &crate::overlay_metrics::PlayerMetrics) -> Value {
    let mut value = json!(metrics);
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    value
}
fn positive_id(value: &Value) -> Option<String> {
    let n = value
        .as_u64()
        .or_else(|| value.as_str()?.parse::<u64>().ok())?;
    (n > 0).then(|| n.to_string())
}

fn canonical_id(s: &str) -> bool {
    !s.starts_with('0') && s.parse::<u64>().is_ok_and(|n| n > 0 && s == n.to_string())
}

impl TeamFrame {
    pub fn set_readiness(
        &mut self,
        combo: &[String],
        metrics: &crate::overlay_metrics::PlayerMetrics,
    ) {
        if !combo.is_empty() {
            self.state["combo"] = json!(combo);
        } else if let Some(fields) = self.state.as_object_mut() {
            fields.remove("combo");
        }
        self.state["metrics"] = metric_fields(metrics);
    }
    /// Local-only sessions have independently generated IDs on different machines.
    /// Wait for a shared positive Dota match ID before exposing any match telemetry.
    pub fn from_gsi(raw: &Value) -> Option<Self> {
        let dota_match_id = positive_id(&raw["map"]["matchid"])?;
        let account_id = positive_id(&raw["player"]["steamid"])?;
        let team = raw["player"]["team_name"].as_str()?;
        if !matches!(team, "radiant" | "dire") {
            return None;
        }
        let mut state = project(raw);
        // A locked hero can arrive as a numeric ID before the named hero block.
        // Publish the normal wire name immediately so older peers see the pick too.
        if entity_name(&state["hero"]["name"]).and_then(crate::observed_enemies::hero).is_none()
            && let Some(hero) = crate::observed_enemies::player_hero(&raw["hero"])
        {
            state["hero"]["name"] = json!(format!("npc_dota_hero_{hero}"));
        }
        // GSI can include hidden replacement abilities. Keep their raw snapshots
        // locally, and send only visible abilities to the party. Older peers' full
        // snapshots still pass the original wire validation below.
        if let Some(abilities) = state.get_mut("abilities").and_then(Value::as_object_mut) {
            abilities.retain(|slot, _| {
                crate::readiness::spell_timing::visible_ability(&raw["abilities"][slot])
            });
        }
        if let Some(lane) = crate::overlay_metrics::observed_lane(raw) {
            state["lane"] = json!(lane);
        }
        let drafting = matches!(raw["map"]["game_state"].as_str(), Some(
            "DOTA_GAMERULES_STATE_HERO_SELECTION" | "DOTA_GAMERULES_STATE_STRATEGY_TIME"
            | "DOTA_GAMERULES_STATE_TEAM_SHOWCASE"
        ));
        if entity_name(&state["hero"]["name"]).is_none() {
            if !drafting {
                return None;
            }
            state["drafting"] = json!(true);
        }
        if let Some((x, y)) = crate::overlay_metrics::world_position(raw) {
            state["position"] = json!({"x":x,"y":y})
        }
        let clock = raw["map"]["clock_time"].as_f64().or_else(|| drafting.then_some(0.))?;
        Some(Self {
            dota_match_id,
            account_id,
            team: team.to_string(),
            clock,
            state,
        })
    }

    pub fn valid(&self) -> bool {
        canonical_id(&self.dota_match_id)
            && canonical_id(&self.account_id)
            && matches!(self.team.as_str(), "radiant" | "dire")
            && self.clock.is_finite()
            && (entity_name(&self.state["hero"]["name"]).is_some() || self.state["drafting"] == true)
            && self.state == project(&self.state)
    }

    pub fn set_build_intent(&mut self, intent: &str) {
        if known_intent(intent) {
            self.state["build_intent"] = json!(intent);
        } else if let Some(state) = self.state.as_object_mut() {
            state.remove("build_intent");
        }
    }

    pub fn same_player(&self, other: &Self) -> bool {
        self.dota_match_id == other.dota_match_id
            && self.team == other.team
            && self.account_id == other.account_id
    }

    pub fn is_teammate(&self, other: &Self) -> bool {
        self.dota_match_id == other.dota_match_id
            && self.team == other.team
            && self.account_id != other.account_id
    }
}

// Our projection contains only JSON objects and non-null scalars. Merge patch
// therefore represents every transition, including vanished slots or unknown mana.
fn changed(base: &Value, next: &Value) -> Option<Value> {
    if base == next {
        return None;
    }
    let (Some(old), Some(new)) = (base.as_object(), next.as_object()) else {
        return Some(next.clone());
    };
    let mut changes = Map::new();
    for (key, value) in new {
        if let Some(diff) = changed(&base[key], value) {
            changes.insert(key.clone(), diff);
        }
    }
    for key in old.keys().filter(|k| !new.contains_key(*k)) {
        changes.insert(key.clone(), Value::Null);
    }
    Some(changes.into())
}

pub(crate) fn merge(base: &mut Value, patch: &Value) {
    let Some(changes) = patch.as_object() else {
        *base = patch.clone();
        return;
    };
    if !base.is_object() {
        *base = json!({});
    }
    let object = base.as_object_mut().expect("object initialized above");
    for (key, value) in changes {
        if value.is_null() {
            object.remove(key);
        } else {
            merge(object.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

impl TeamDelta {
    pub fn between(base: &TeamFrame, next: &TeamFrame) -> Option<Self> {
        base.same_player(next).then(|| Self {
            clock: next.clock,
            patch: changed(&base.state, &next.state).unwrap_or_else(|| json!({})),
        })
    }
    pub fn apply(&self, base: &TeamFrame) -> Option<TeamFrame> {
        let mut next = base.clone();
        next.clock = self.clock;
        merge(&mut next.state, &self.patch);
        next.valid().then_some(next)
    }
}

#[cfg(test)]
mod tests;
