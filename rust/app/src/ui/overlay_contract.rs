//! Pure data contracts. Evaluation never depends on whether a view is painted.
//! Slow/AI work belongs to shared snapshot producers, never to the paint pass.
use super::{
    overlay_composer,
    overlay_document::{Node, Window},
};
use crate::model::{PurchaseOption, UiSnapshot};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub use buddy_widgets::{Scalar, Condition, Operator, SignalRef};
#[derive(Clone, Copy)]
pub enum PortType {
    Bool,
    Number,
    Text,
    Enum(&'static [&'static str]),
    Any,
}
#[derive(Clone, Copy)]
pub struct Port {
    pub key: &'static str,
    pub title: &'static str,
    pub kind: PortType,
}
pub struct Contract {
    pub inputs: &'static [Port],
    pub outputs: &'static [Port],
}
const STATUS: Port = Port {
    key: "status",
    title: "Data status",
    kind: PortType::Enum(&["ready", "updating", "unavailable", "stale", "error"]),
};
const EMPTY: &[Port] = &[];
const BASIC: &[Port] = &[STATUS];
pub const GAME: &[Port] = &[
    Port {
        key: "connected",
        title: "Dota connected",
        kind: PortType::Bool,
    },
    Port {
        key: "paused",
        title: "Paused",
        kind: PortType::Bool,
    },
    Port {
        key: "alive",
        title: "Hero alive",
        kind: PortType::Bool,
    },
    Port {
        key: "clock",
        title: "Game time",
        kind: PortType::Number,
    },
    Port {
        key: "health_ratio",
        title: "HP fraction",
        kind: PortType::Number,
    },
    Port {
        key: "mana_ratio",
        title: "Mana fraction",
        kind: PortType::Number,
    },
    Port {
        key: "gold",
        title: "Gold",
        kind: PortType::Number,
    },
    Port {
        key: "health",
        title: "HP",
        kind: PortType::Number,
    },
    Port {
        key: "mana",
        title: "Mana",
        kind: PortType::Number,
    },
    Port {
        key: "kills",
        title: "Kills",
        kind: PortType::Number,
    },
    Port {
        key: "deaths",
        title: "Deaths",
        kind: PortType::Number,
    },
    Port {
        key: "assists",
        title: "Assists",
        kind: PortType::Number,
    },
    Port {
        key: "level",
        title: "Hero level",
        kind: PortType::Number,
    },
    Port {
        key: "phase",
        title: "Game phase",
        kind: PortType::Text,
    },
];
pub fn contract(key: &str) -> Contract {
    let outputs = match key {
        "players" => &[
            STATUS,
            Port {
                key: "count",
                title: "Player count",
                kind: PortType::Number,
            },
        ][..],
        "farm" => &[
            STATUS,
            Port {
                key: "gpm",
                title: "GPM",
                kind: PortType::Number,
            },
            Port {
                key: "xpm",
                title: "XPM",
                kind: PortType::Number,
            },
        ][..],
        "recommendations" => &[
            STATUS,
            Port {
                key: "count",
                title: "Item count",
                kind: PortType::Number,
            },
            Port {
                key: "item",
                title: "First item",
                kind: PortType::Text,
            },
            Port {
                key: "goal",
                title: "Recommendation goal",
                kind: PortType::Enum(&[
                    "current",
                    "self",
                    "physical_defense",
                    "magic_defense",
                    "farm",
                    "attack_damage",
                    "spell_damage",
                    "pickoff",
                    "survive",
                    "save_allies",
                    "mobility",
                    "initiate",
                    "control",
                    "push",
                    "protect_channel",
                ]),
            },
        ][..],
        "roshan" => &[
            STATUS,
            Port {
                key: "expected_location",
                title: "Expected Roshan pit",
                kind: PortType::Enum(&["upper_pit", "lower_pit"]),
            },
            Port {
                key: "alive",
                title: "Roshan alive",
                kind: PortType::Bool,
            },
            Port {
                key: "phase",
                title: "Roshan phase",
                kind: PortType::Enum(&["alive", "respawning", "respawn_possible"]),
            },
            Port {
                key: "seconds",
                title: "Roshan phase countdown",
                kind: PortType::Number,
            },
            Port {
                key: "source",
                title: "Roshan data source",
                kind: PortType::Enum(&["observation", "game_state", "schedule"]),
            },
            Port {
                key: "location",
                title: "Roshan location",
                kind: PortType::Enum(&[
                    "upper_pit",
                    "lower_pit",
                    "moving_upper",
                    "moving_lower",
                    "dead",
                ]),
            },
        ][..],
        "signal" => &[
            STATUS,
            Port {
                key: "value",
                title: "Value",
                kind: PortType::Any,
            },
        ][..],
        "combat_combo" => &[
            STATUS,
            Port {
                key: "count",
                title: "Spell count",
                kind: PortType::Number,
            },
            Port {
                key: "first_spell",
                title: "First spell",
                kind: PortType::Text,
            },
        ][..],
        _ => BASIC,
    };
    Contract {
        inputs: if key == "signal" {
            &[Port {
                key: "value",
                title: "Value",
                kind: PortType::Any,
            }]
        } else {
            EMPTY
        },
        outputs,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Truth {
    True,
    False,
    Unknown,
}
impl Truth {
    fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recommendation {
    pub items: Vec<PurchaseOption>,
    pub goal: String,
    pub limit: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Output {
    pub fields: BTreeMap<String, Scalar>,
    pub recommendation: Option<Recommendation>,
}
impl Output {
    fn status(status: &str) -> Self {
        Self {
            fields: BTreeMap::from([("status".into(), Scalar::Text(status.into()))]),
            recommendation: None,
        }
    }
}

#[derive(Default, Clone)]
pub struct Evaluation {
    pub game: BTreeMap<String, Scalar>,
    pub blocks: BTreeMap<String, Arc<Output>>,
    pub evaluations: usize,
}
impl Evaluation {
    pub fn new(window: &Window, snapshot: Option<&UiSnapshot>) -> Self {
        let mut result = Self {
            game: game(snapshot),
            ..Default::default()
        };
        let mut nodes = BTreeMap::new();
        fn collect<'a>(list: &'a [Node], out: &mut BTreeMap<&'a str, &'a Node>) {
            for n in list {
                out.insert(&n.id, n);
                collect(&n.children, out);
            }
        }
        for list in window.scenes.values() {
            collect(list, &mut nodes);
        }
        let mut cache = BTreeMap::<String, Arc<Output>>::new();
        let mut visiting = BTreeSet::new();
        for id in nodes.keys() {
            result.evaluate(id, &nodes, snapshot, &mut cache, &mut visiting);
        }
        result
    }
    fn evaluate(
        &mut self,
        id: &str,
        nodes: &BTreeMap<&str, &Node>,
        snapshot: Option<&UiSnapshot>,
        cache: &mut BTreeMap<String, Arc<Output>>,
        visiting: &mut BTreeSet<String>,
    ) {
        if self.blocks.contains_key(id) || !visiting.insert(id.into()) {
            return;
        }
        let Some(node) = nodes.get(id) else { return };
        for binding in node.inputs.values() {
            if let SignalRef::Block { node: upstream, .. } = binding {
                self.evaluate(upstream, nodes, snapshot, cache, visiting);
            }
        }
        let inputs: BTreeMap<_, _> = node
            .inputs
            .iter()
            .map(|(key, source)| (key.clone(), self.read(source).cloned()))
            .collect();
        let cache_key =
            serde_json::to_string(&(&node.plugin, &node.settings, &inputs)).unwrap_or_default();
        let output = cache
            .entry(cache_key)
            .or_insert_with(|| {
                self.evaluations += 1;
                Arc::new(
                    overlay_composer::plugin(&node.plugin)
                        .map(|p| p.evaluate(snapshot, &node.settings, &inputs))
                        .unwrap_or_default(),
                )
            })
            .clone();
        self.blocks.insert(id.into(), output);
        visiting.remove(id);
    }
    pub fn read(&self, source: &SignalRef) -> Option<&Scalar> {
        match source {
            SignalRef::Game { port } => self.game.get(port),
            SignalRef::Block { node, port } => self.blocks.get(node)?.fields.get(port),
        }
    }
    pub fn test(&self, condition: &Condition) -> Truth {
        match condition {
            Condition::All { rules } => {
                let results: Vec<_> = rules.iter().map(|r| self.test(r)).collect();
                if results.contains(&Truth::False) {
                    Truth::False
                } else if results.contains(&Truth::Unknown) {
                    Truth::Unknown
                } else {
                    Truth::True
                }
            }
            Condition::Any { rules } => {
                let results: Vec<_> = rules.iter().map(|r| self.test(r)).collect();
                if results.contains(&Truth::True) {
                    Truth::True
                } else if results.contains(&Truth::Unknown) {
                    Truth::Unknown
                } else {
                    Truth::False
                }
            }
            Condition::Not { rule } => self.test(rule).not(),
            Condition::Compare { source, op, value } => {
                let actual = self.read(source);
                let answer = match op {
                    Operator::Known => actual.is_some(),
                    Operator::Unknown => actual.is_none(),
                    _ => {
                        let Some(actual) = actual else {
                            return Truth::Unknown;
                        };
                        match op {
                            Operator::Equal => actual == value,
                            Operator::NotEqual => actual != value,
                            _ => {
                                let (Scalar::Number(a), Scalar::Number(b)) = (actual, value) else {
                                    return Truth::Unknown;
                                };
                                match op {
                                    Operator::Greater => a > b,
                                    Operator::AtLeast => a >= b,
                                    Operator::Less => a < b,
                                    Operator::AtMost => a <= b,
                                    _ => false,
                                }
                            }
                        }
                    }
                };
                if answer { Truth::True } else { Truth::False }
            }
        }
    }
}

fn game(snapshot: Option<&UiSnapshot>) -> BTreeMap<String, Scalar> {
    let mut fields = BTreeMap::new();
    let Some(snapshot) = snapshot else {
        return fields;
    };
    let Some(raw) = snapshot.live.as_ref() else {
        return fields;
    };
    let fresh = snapshot
        .health
        .last_received
        .is_some_and(|t| crate::model::now_ms().saturating_sub(t) < 10_000);
    fields.insert("connected".into(), Scalar::Bool(fresh));
    // Unknown and stale observations are not silently promoted to live facts.
    if !fresh {
        return fields;
    }
    for (key, value) in [
        ("paused", raw["map"]["paused"].as_bool()),
        ("alive", raw["hero"]["alive"].as_bool()),
    ] {
        if let Some(value) = value {
            fields.insert(key.into(), Scalar::Bool(value));
        }
    }
    for (key, value) in [
        ("clock", raw["map"]["clock_time"].as_f64()),
        ("gold", raw["player"]["gold"].as_f64()),
        ("level", raw["hero"]["level"].as_f64()),
        ("health", raw["hero"]["health"].as_f64()),
        ("mana", raw["hero"]["mana"].as_f64()),
        ("kills", raw["player"]["kills"].as_f64()),
        ("deaths", raw["player"]["deaths"].as_f64()),
        ("assists", raw["player"]["assists"].as_f64()),
        ("health_ratio", ratio(&raw["hero"], "health", "max_health")),
        ("mana_ratio", ratio(&raw["hero"], "mana", "max_mana")),
    ] {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            fields.insert(key.into(), Scalar::Number(value));
        }
    }
    if let Some(phase) = raw["map"]["game_state"].as_str() {
        fields.insert("phase".into(), Scalar::Text(phase.into()));
    }
    fields
}
fn ratio(value: &Value, key: &str, max: &str) -> Option<f64> {
    let max = value[max].as_f64()?;
    if max <= 0. {
        return None;
    }
    Some((value[key].as_f64()? / max).clamp(0., 1.))
}

pub fn evaluate_builtin(
    key: &str,
    snapshot: Option<&UiSnapshot>,
    settings: &Value,
    inputs: &BTreeMap<String, Option<Scalar>>,
) -> Output {
    let Some(snapshot) = snapshot else {
        return Output::status("unavailable");
    };
    let mut output = Output::status("ready");
    match key {
        "players" => {
            let source = settings["source"].as_str().unwrap_or("all");
            let local = usize::from(snapshot.live_match_id.is_some() && snapshot.live.is_some());
            let count = match source {
                "local" => local,
                "team" => snapshot.teammates.len(),
                _ => local + snapshot.teammates.len(),
            };
            output
                .fields
                .insert("count".into(), Scalar::Number(count as f64));
        }
        "farm" => {
            for (key, value) in [
                ("gpm", snapshot.metrics.gpm.or(snapshot.farm.gpm)),
                ("xpm", snapshot.metrics.xpm),
            ] {
                if let Some(value) = value {
                    output.fields.insert(key.into(), Scalar::Number(value));
                }
            }
        }
        "recommendations" => {
            let goal = settings["goal"].as_str().unwrap_or("current");
            let limit = settings["count"].as_u64().unwrap_or(4).clamp(1, 4) as usize;
            let plan = snapshot.overlay_plan.as_ref().filter(|p| {
                snapshot
                    .live
                    .as_ref()
                    .and_then(|r| r["hero"]["name"].as_str())
                    .is_some_and(|hero| {
                        hero.trim_start_matches("npc_dota_hero_")
                            == p.hero.trim_start_matches("npc_dota_hero_")
                    })
            });
            let purchases = plan.and_then(|p| {
                if goal == "current" || p.selected_intent == goal {
                    Some(&p.purchases)
                } else {
                    p.intents
                        .iter()
                        .find(|i| i.purpose.is_some_and(|p| p.key() == goal) || i.id == goal)
                        .map(|i| &i.purchases)
                }
            });
            let items: Vec<_> = purchases
                .into_iter()
                .flatten()
                .filter(|p| {
                    snapshot.live.as_ref().is_none_or(|raw| {
                        !crate::purchase_progress::owns_recommendation(raw, &p.item)
                    })
                })
                .take(limit)
                .cloned()
                .collect();
            let status = if plan.is_some_and(|p| {
                p.error.is_some()
                    || p.task_errors.contains_key(&format!(
                        "items:{}",
                        if goal == "current" {
                            p.selected_intent.as_str()
                        } else {
                            goal
                        }
                    ))
            }) {
                "error"
            } else if plan.is_some_and(|p| p.generating) {
                "updating"
            } else if purchases.is_none() {
                "unavailable"
            } else {
                "ready"
            };
            output = Output::status(status);
            output
                .fields
                .insert("count".into(), Scalar::Number(items.len() as f64));
            output
                .fields
                .insert("goal".into(), Scalar::Text(goal.into()));
            if let Some(first) = items.first() {
                output
                    .fields
                    .insert("item".into(), Scalar::Text(first.item.clone()));
            }
            output.recommendation = Some(Recommendation {
                items,
                goal: goal.into(),
                limit,
            });
        }
        "roshan" => {
            // Extension contract: only explicit, timestamped observations. Never infer
            // unseen Roshan movement from game time or an LLM's prior knowledge.
            let observation = snapshot
                .live
                .as_ref()
                .and_then(|raw| raw.get("dk2b_roshan"));
            let fresh = observation
                .and_then(|v| v["observed_at_ms"].as_i64())
                .is_some_and(|t| (0..10_000).contains(&crate::model::now_ms().saturating_sub(t)));
            let location = observation
                .and_then(|v| v["location"].as_str())
                .filter(|v| {
                    [
                        "upper_pit",
                        "lower_pit",
                        "moving_upper",
                        "moving_lower",
                        "dead",
                    ]
                    .contains(v)
                });
            output = Output::status(if !fresh && location.is_some() {
                "stale"
            } else if location.is_none() {
                "unavailable"
            } else {
                "ready"
            });
            if fresh && let Some(location) = location {
                output
                    .fields
                    .insert("location".into(), Scalar::Text(location.into()));
                output
                    .fields
                    .insert("source".into(), Scalar::Text("observation".into()));
            }
            if let Some(raw) = snapshot.live.as_ref() {
                // Public GSI does not guarantee Roshan coordinates. Keep the
                // schedule separate from an observed location, including in conditions.
                if raw["map"]["game_state"].as_str()
                    == Some("DOTA_GAMERULES_STATE_GAME_IN_PROGRESS")
                    && raw["map"]["customgamename"]
                        .as_str()
                        .is_none_or(str::is_empty)
                    && let Some(clock) = raw["map"]["clock_time"]
                        .as_f64()
                        .filter(|v| v.is_finite() && *v >= 0.)
                {
                    // Valve 7.41: starts top, changes pits with the natural cycle
                    // after 15:00. Never derive this from provider.version (GSI API).
                    let upper_day = settings["pit_rules"].as_str() != Some("7.38-7.40");
                    let upper = if clock < 900. {
                        upper_day
                    } else {
                        (clock.rem_euclid(600.) < 300.) == upper_day
                    };
                    output.fields.insert(
                        "expected_location".into(),
                        Scalar::Text(if upper { "upper_pit" } else { "lower_pit" }.into()),
                    );
                    if !output.fields.contains_key("source") {
                        output
                            .fields
                            .insert("source".into(), Scalar::Text("schedule".into()));
                        if output.fields["status"] != Scalar::Text("stale".into()) {
                            output
                                .fields
                                .insert("status".into(), Scalar::Text("ready".into()));
                        }
                    }
                }
                let state = raw["map"]["roshan_state"]
                    .as_str()
                    .map(str::to_ascii_lowercase);
                let phase = match state.as_deref() {
                    Some("alive") => Some("alive"),
                    Some("respawn_base") => Some("respawning"),
                    Some("respawn_variable") => Some("respawn_possible"),
                    _ => match raw["roshan"]["alive"].as_bool() {
                        Some(true) => Some("alive"),
                        Some(false) => Some("respawning"),
                        _ => None,
                    },
                };
                if let Some(phase) = phase {
                    output
                        .fields
                        .insert("phase".into(), Scalar::Text(phase.into()));
                    if phase != "respawn_possible" {
                        output
                            .fields
                            .insert("alive".into(), Scalar::Bool(phase == "alive"));
                    }
                    if phase == "respawning" {
                        output
                            .fields
                            .insert("location".into(), Scalar::Text("dead".into()));
                    }
                    output
                        .fields
                        .insert("source".into(), Scalar::Text("game_state".into()));
                    output
                        .fields
                        .insert("status".into(), Scalar::Text("ready".into()));
                    if let Some(seconds) = raw["map"]["roshan_state_end_seconds"]
                        .as_f64()
                        .or_else(|| raw["roshan"]["phase_time_remaining"].as_f64())
                        .filter(|v| v.is_finite() && *v >= 0.)
                    {
                        output
                            .fields
                            .insert("seconds".into(), Scalar::Number(seconds));
                    }
                }
            }
        }
        "signal" => {
            output = Output::status("unavailable");
            if let Some(Some(value)) = inputs.get("value") {
                output = Output::status("ready");
                output.fields.insert("value".into(), value.clone());
            }
        }
        "combat_combo" => {
            let plan = snapshot.overlay_plan.as_ref();
            let combo = plan.map(|p| p.combo.as_slice()).unwrap_or_default();
            output = Output::status(if plan.is_some_and(|p| p.generating) {
                "updating"
            } else if plan.is_some_and(|p| p.task_errors.contains_key("combat_combo")) {
                "error"
            } else if combo.is_empty() {
                "unavailable"
            } else {
                "ready"
            });
            output
                .fields
                .insert("count".into(), Scalar::Number(combo.len() as f64));
            if let Some(first) = combo.first() {
                output
                    .fields
                    .insert("first_spell".into(), Scalar::Text(first.clone()));
            }
        }
        _ => {}
    }
    output
}

pub fn port_type(window: &Window, source: &SignalRef) -> Option<PortType> {
    match source {
        SignalRef::Game { port } => GAME.iter().find(|p| p.key == port).map(|p| p.kind),
        SignalRef::Block { node, port } => window
            .scenes
            .values()
            .find_map(|list| super::overlay_document::find(list, node))
            .and_then(|n| overlay_composer::plugin(&n.plugin))
            .and_then(|p| {
                p.contract()
                    .outputs
                    .iter()
                    .find(|p| p.key == port)
                    .map(|p| p.kind)
            }),
    }
}

pub fn validate(window: &Window) -> Result<(), String> {
    fn collect<'a>(nodes: &'a [Node], out: &mut BTreeMap<&'a str, &'a Node>) {
        for n in nodes {
            out.insert(&n.id, n);
            collect(&n.children, out);
        }
    }
    fn condition(
        rule: &Condition,
        window: &Window,
        depth: usize,
        count: &mut usize,
    ) -> Result<(), String> {
        *count += 1;
        if depth > 6 || *count > 64 {
            return Err("Condition limit exceeded".into());
        }
        match rule {
            Condition::All { rules } | Condition::Any { rules } => {
                if rules.is_empty() {
                    return Err("Empty condition group".into());
                }
                for r in rules {
                    condition(r, window, depth + 1, count)?;
                }
            }
            Condition::Not { rule } => condition(rule, window, depth + 1, count)?,
            Condition::Compare { source, op, value } => {
                let kind = port_type(window, source).ok_or("Missing condition source")?;
                if matches!(op, Operator::Known | Operator::Unknown) {
                    return Ok(());
                }
                if !matches!(op, Operator::Equal | Operator::NotEqual)
                    && !matches!(kind, PortType::Number | PortType::Any)
                {
                    return Err("Numeric operator requires a numeric port".into());
                }
                let valid = match (kind, value) {
                    (PortType::Bool, Scalar::Bool(_)) => true,
                    (PortType::Number, Scalar::Number(n)) => n.is_finite(),
                    (PortType::Text, Scalar::Text(_)) => true,
                    (PortType::Enum(options), Scalar::Text(v)) => options.contains(&v.as_str()),
                    (PortType::Any, _) => true,
                    _ => false,
                };
                if !valid {
                    return Err("Condition value has the wrong type".into());
                }
            }
        }
        Ok(())
    }
    fn visit<'a>(
        id: &'a str,
        nodes: &BTreeMap<&'a str, &'a Node>,
        visiting: &mut BTreeSet<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        if done.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id) {
            return Err("Cyclic block inputs".into());
        }
        for source in nodes[id].inputs.values() {
            if let SignalRef::Block { node, .. } = source {
                visit(node, nodes, visiting, done)?;
            }
        }
        visiting.remove(id);
        done.insert(id);
        Ok(())
    }
    let mut nodes = BTreeMap::new();
    for list in window.scenes.values() {
        collect(list, &mut nodes);
    }
    for node in nodes.values() {
        let plugin = overlay_composer::plugin(&node.plugin).ok_or("Unknown plugin")?;
        for (input, source) in &node.inputs {
            let expected = plugin
                .contract()
                .inputs
                .iter()
                .find(|p| p.key == input)
                .map(|p| p.kind)
                .ok_or("Unknown block input")?;
            let actual = port_type(window, source).ok_or("Missing block input source")?;
            if !matches!(expected, PortType::Any)
                && std::mem::discriminant(&actual) != std::mem::discriminant(&expected)
            {
                return Err("Block input type mismatch".into());
            }
        }
        if let Some(rule) = &node.condition {
            condition(rule, window, 0, &mut 0)?;
        }
    }
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    for id in nodes.keys() {
        visit(id, &nodes, &mut visiting, &mut done)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn roshan_live_gsi_without_demo_extension_has_a_separate_expected_pit() {
        use super::*;
        use serde_json::json;
        let mut snapshot = UiSnapshot {
            live: Some(
                json!({"map":{"clock_time":157,"daytime":true,"nightstalker_night":false,"paused":true,"customgamename":"","game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"}}),
            ),
            ..Default::default()
        };
        for (clock, pit) in [
            (157, "upper_pit"),
            (899, "upper_pit"),
            (900, "lower_pit"),
            (1199, "lower_pit"),
            (1200, "upper_pit"),
        ] {
            snapshot.live.as_mut().unwrap()["map"]["clock_time"] = clock.into();
            let output = evaluate_builtin("roshan", Some(&snapshot), &json!({}), &BTreeMap::new());
            assert_eq!(output.fields["expected_location"], Scalar::Text(pit.into()));
            assert_eq!(output.fields["source"], Scalar::Text("schedule".into()));
            assert!(!output.fields.contains_key("location"));
            assert!(!output.fields.contains_key("alive"));
        }
        let raw = snapshot.live.as_mut().unwrap();
        raw["map"]["roshan_state"] = "respawn_base".into();
        raw["map"]["roshan_state_end_seconds"] = 120.into();
        let dead = evaluate_builtin("roshan", Some(&snapshot), &json!({}), &BTreeMap::new());
        assert_eq!(dead.fields["location"], Scalar::Text("dead".into()));
        assert_eq!(dead.fields["alive"], Scalar::Bool(false));
        assert_eq!(dead.fields["seconds"], Scalar::Number(120.));
        snapshot.live.as_mut().unwrap()["map"]["roshan_state"] = "respawn_variable".into();
        let possible = evaluate_builtin("roshan", Some(&snapshot), &json!({}), &BTreeMap::new());
        assert!(!possible.fields.contains_key("alive"));
        assert!(!possible.fields.contains_key("location"));
        snapshot.live.as_mut().unwrap()["map"]["game_state"] =
            "DOTA_GAMERULES_STATE_POST_GAME".into();
        snapshot.live.as_mut().unwrap()["map"]
            .as_object_mut()
            .unwrap()
            .remove("roshan_state");
        let ended = evaluate_builtin("roshan", Some(&snapshot), &json!({}), &BTreeMap::new());
        assert!(!ended.fields.contains_key("expected_location"));
    }
    use super::*;
    use serde_json::json;
    #[test]
    fn hidden_producers_publish_before_conditions_and_identical_instances_share_work() {
        let mut workspace = super::super::overlay_document::Workspace::default();
        let window = &mut workspace.profiles[0].windows[0];
        let mut container = Node::new("gate", "condition", json!({}));
        let reference = SignalRef::Block {
            node: "roshan".into(),
            port: "location".into(),
        };
        container.condition = Some(Condition::Compare {
            source: reference.clone(),
            op: Operator::Equal,
            value: Scalar::Text("upper_pit".into()),
        });
        container
            .children
            .push(Node::new("roshan", "roshan", json!({})));
        container
            .children
            .push(Node::new("copy", "roshan", json!({})));
        window.scenes.get_mut("match").unwrap().push(container);
        let mut snapshot = super::super::overlay_editor::sample_snapshot();
        snapshot.live.as_mut().unwrap()["dk2b_roshan"] =
            json!({"location":"upper_pit","observed_at_ms":crate::model::now_ms()});
        let evaluated = Evaluation::new(window, Some(&snapshot));
        assert!(Arc::ptr_eq(
            &evaluated.blocks["roshan"],
            &evaluated.blocks["copy"]
        ));
        let condition = window.scenes["match"]
            .last()
            .unwrap()
            .condition
            .as_ref()
            .unwrap();
        assert_eq!(evaluated.test(condition), Truth::True);
        snapshot.live.as_mut().unwrap()["dk2b_roshan"]["observed_at_ms"] = 0.into();
        let stale = Evaluation::new(window, Some(&snapshot));
        assert_eq!(stale.test(condition), Truth::Unknown);
        assert_eq!(
            stale.test(&Condition::Not {
                rule: Box::new(condition.clone())
            }),
            Truth::Unknown
        );
        assert_eq!(
            stale.test(&Condition::Compare {
                source: reference,
                op: Operator::Unknown,
                value: Scalar::Bool(true)
            }),
            Truth::True
        );
        assert!(workspace.validate().is_ok());
    }
    #[test]
    fn typed_bindings_reject_cycles_and_duplicate_subtrees_remap_internal_references() {
        let mut workspace = super::super::overlay_document::Workspace::default();
        let window = &mut workspace.profiles[0].windows[0];
        let mut group = Node::new("group", "column", json!({}));
        let mut a = Node::new("a", "signal", json!({}));
        a.inputs.insert(
            "value".into(),
            SignalRef::Game {
                port: "gold".into(),
            },
        );
        let mut b = Node::new("b", "signal", json!({}));
        b.inputs.insert(
            "value".into(),
            SignalRef::Block {
                node: "a".into(),
                port: "value".into(),
            },
        );
        group.children = vec![a, b];
        let mut copy = group.clone();
        copy.fresh_ids();
        assert_eq!(
            copy.children[1].inputs["value"],
            SignalRef::Block {
                node: copy.children[0].id.clone(),
                port: "value".into()
            }
        );
        let nodes = window.scenes.get_mut("match").unwrap();
        nodes.push(group);
        nodes.push(copy);
        assert!(workspace.validate().is_ok());
        let window = &mut workspace.profiles[0].windows[0];
        super::super::overlay_document::find_mut(window.scenes.get_mut("match").unwrap(), "a")
            .unwrap()
            .inputs
            .insert(
                "value".into(),
                SignalRef::Block {
                    node: "b".into(),
                    port: "value".into(),
                },
            );
        assert!(workspace.validate().unwrap_err().contains("Cyclic"));
    }
}
