//! Persisted overlay authoring format. Window IDs do not depend on native viewports.
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION: u32 = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub version: u32,
    pub active: String,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub name: String,
    /// None preserves the existing spell-count-based automatic width.
    pub width: Option<f32>,
    pub scenes: BTreeMap<String, Vec<Node>>,
    #[serde(default = "super::overlay_view_rules::defaults")]
    pub view_rules: BTreeMap<String, super::overlay_view_rules::ViewRule>,
}

pub use buddy_widgets::{Node, Placement, find, find_mut, remove, reorder};

impl Default for Workspace {
    fn default() -> Self {
        let mut recommendations = Node::new(
            "recommendations",
            "collapse",
            json!({
                "title":"Recommendations", "expanded":false, "recommendations":true
            }),
        );
        recommendations
            .children
            .push(Node::new("purchases", "recommendations", json!({})));
        let mut footer = Node::new(
            "footer",
            "row",
            json!({"gap":0.,"height":20.,"divider":true}),
        );
        footer.name = "Status bar".into();
        let mut spacer = Node::new("footer_space", "spacer", json!({"height":0.}));
        spacer.grow = true;
        footer.children = vec![
            Node::new("farm", "farm", json!({})),
            spacer,
            Node::new("report_button", "report_button", json!({})),
            Node::new("draft_button", "draft_button", json!({})),
            Node::new("refresh", "refresh", json!({})),
            Node::new("connection", "connection", json!({})),
        ];
        let scenes = BTreeMap::from([
            (
                "match".into(),
                vec![
                    Node::new(
                        "players",
                        "players",
                        json!({"bars":true,"compact_numbers":false,"source":"all"}),
                    ),
                    recommendations,
                    footer,
                ],
            ),
            ("party".into(), vec![Node::new("party", "party", json!({}))]),
            ("draft".into(), vec![Node::new("draft", "draft", json!({}))]),
            ("pause".into(), vec![Node::new("pause", "pause", json!({}))]),
        ]);
        Self {
            version: VERSION,
            active: "default".into(),
            profiles: vec![Profile {
                id: "default".into(),
                name: "Default".into(),
                windows: vec![Window {
                    id: "main".into(),
                    name: "Main overlay".into(),
                    width: None,
                    scenes,
                    view_rules: super::overlay_view_rules::defaults(),
                }],
            }],
        }
    }
}

impl Workspace {
    pub fn ai_tasks(&self) -> Vec<crate::model::OverlayTask> {
        use super::overlay_contract::{Condition, SignalRef};
        fn index<'a>(list: &'a [Node], map: &mut BTreeMap<&'a str, &'a Node>) {
            for node in list {
                map.insert(&node.id, node);
                index(&node.children, map);
            }
        }
        fn producer(
            node: &Node,
            map: &BTreeMap<&str, &Node>,
            seen: &mut BTreeSet<String>,
            out: &mut Vec<crate::model::OverlayTask>,
        ) {
            if !seen.insert(node.id.clone()) {
                return;
            }
            if let Some(plugin) = super::overlay_composer::plugin(&node.plugin) {
                out.extend(plugin.ai_tasks(node));
            }
            for source in node.inputs.values() {
                if let SignalRef::Block { node, .. } = source {
                    if let Some(node) = map.get(node.as_str()) {
                        producer(node, map, seen, out);
                    }
                }
            }
        }
        fn references(
            rule: &Condition,
            map: &BTreeMap<&str, &Node>,
            seen: &mut BTreeSet<String>,
            out: &mut Vec<crate::model::OverlayTask>,
        ) {
            match rule {
                Condition::All { rules } | Condition::Any { rules } => {
                    for rule in rules {
                        references(rule, map, seen, out);
                    }
                }
                Condition::Not { rule } => references(rule, map, seen, out),
                Condition::Compare {
                    source: SignalRef::Block { node, .. },
                    ..
                } => {
                    if let Some(node) = map.get(node.as_str()) {
                        producer(node, map, seen, out);
                    }
                }
                _ => {}
            }
        }
        fn collect(
            nodes: &[Node],
            map: &BTreeMap<&str, &Node>,
            seen: &mut BTreeSet<String>,
            out: &mut Vec<crate::model::OverlayTask>,
        ) {
            for node in nodes.iter().filter(|n| n.enabled) {
                producer(node, map, seen, out);
                if let Some(rule) = &node.condition {
                    references(rule, map, seen, out);
                }
                // Collapsed/conditional views retain producers needed to reveal themselves.
                collect(&node.children, map, seen, out);
            }
        }
        let mut tasks = vec![];
        let mut map = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for nodes in self.active_window().scenes.values() {
            index(nodes, &mut map);
        }
        for nodes in self.active_window().scenes.values() {
            collect(nodes, &map, &mut seen, &mut tasks);
        }
        crate::model::OverlayTask::normalize(tasks)
    }
    pub fn upgrade_legacy(&mut self) {
        fn upgrade(nodes: &mut [Node]) {
            for node in nodes {
                if node.plugin == "footer" {
                    let mut replacement = Workspace::default()
                        .profiles
                        .remove(0)
                        .windows
                        .remove(0)
                        .scenes
                        .remove("match")
                        .unwrap()
                        .remove(2);
                    replacement.fresh_ids();
                    replacement.id = node.id.clone();
                    replacement.enabled = node.enabled;
                    if !node.name.is_empty() {
                        replacement.name = node.name.clone();
                    }
                    replacement.condition = node.condition.clone();
                    replacement.reserve_space = node.reserve_space;
                    replacement.width = node.width;
                    replacement.grow = node.grow;
                    *node = replacement;
                }
                if super::overlay_composer::plugin(&node.plugin)
                    .is_some_and(|p| !p.supports_width())
                {
                    node.width = None;
                    node.grow = false;
                }
                upgrade(&mut node.children);
            }
        }
        let migrate_report = self.version == 1;
        let migrate_version = matches!(self.version, 1 | 2);
        for profile in &mut self.profiles {
            for window in &mut profile.windows {
                if migrate_report {
                    if let Some(nodes) = window.scenes.get_mut("match") {
                        if let Some(footer) =
                            find_mut(nodes, "footer").filter(|n| n.plugin == "row")
                        {
                            if !footer.children.iter().any(|n| n.plugin == "report_button") {
                                let index = footer
                                    .children
                                    .iter()
                                    .position(|n| n.plugin == "draft_button")
                                    .unwrap_or(footer.children.len());
                                footer.children.insert(
                                    index,
                                    Node::new(
                                        &uuid::Uuid::new_v4().to_string(),
                                        "report_button",
                                        json!({}),
                                    ),
                                );
                            }
                        }
                    }
                }
                for nodes in window.scenes.values_mut() {
                    upgrade(nodes);
                }
            }
        }
        if migrate_version {
            self.version = VERSION;
        }
    }
    pub fn active_profile(&self) -> &Profile {
        self.profiles
            .iter()
            .find(|p| p.id == self.active)
            .unwrap_or(&self.profiles[0])
    }
    pub fn active_window(&self) -> &Window {
        &self.active_profile().windows[0]
    }
    pub fn initial_state(&self) -> BTreeMap<String, bool> {
        fn collect(nodes: &[Node], namespace: &str, out: &mut BTreeMap<String, bool>) {
            for node in nodes {
                if node.plugin == "collapse" {
                    out.insert(
                        format!("{namespace}/{}", node.id),
                        node.settings["expanded"].as_bool().unwrap_or(true),
                    );
                }
                collect(&node.children, namespace, out);
            }
        }
        let mut state = BTreeMap::new();
        for profile in &self.profiles {
            for window in &profile.windows {
                let namespace = format!("{}/{}", profile.id, window.id);
                for nodes in window.scenes.values() {
                    collect(nodes, &namespace, &mut state);
                }
            }
        }
        state
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err("Unsupported overlay document version".into());
        }
        if self.profiles.is_empty() || self.profiles.len() > 32 {
            return Err("Expected 1–32 profiles".into());
        }
        let mut profile_ids = BTreeSet::new();
        for profile in &self.profiles {
            if profile.id.is_empty() || !profile_ids.insert(&profile.id) {
                return Err("Duplicate profile ID".into());
            }
            if profile.windows.is_empty() || profile.windows.len() > 16 {
                return Err("Expected 1–16 windows".into());
            }
            let mut ids = BTreeSet::new();
            for window in &profile.windows {
                if window.id.is_empty() || !ids.insert(&window.id) {
                    return Err("Duplicate window ID".into());
                }
                if window
                    .width
                    .is_some_and(|w| !w.is_finite() || !(180. ..=1200.).contains(&w))
                {
                    return Err("Overlay width must be 180–1200".into());
                }
                let mut nodes = BTreeSet::new();
                let mut count = 0;
                if window.scenes.is_empty() || window.scenes.len() > 32 {
                    return Err("Expected 1–32 views".into());
                }
                for (id, rule) in &window.view_rules {
                    if !window.scenes.contains_key(id)
                        || rule.name.trim().is_empty()
                        || rule.name.len() > 128
                        || !(-1000..=1000).contains(&rule.priority)
                    {
                        return Err("Invalid view settings".into());
                    }
                }
                for scene in window.scenes.values() {
                    validate_nodes(scene, 0, &mut count, &mut nodes)?;
                }
                super::overlay_contract::validate(window)?;
            }
        }
        if !profile_ids.contains(&self.active) {
            return Err("Active profile is missing".into());
        }
        Ok(())
    }
}

fn validate_nodes<'a>(
    nodes: &'a [Node],
    depth: usize,
    count: &mut usize,
    ids: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if depth > 12 {
        return Err("Overlay nesting limit exceeded".into());
    }
    for node in nodes {
        *count += 1;
        if *count > 256 {
            return Err("Overlay node limit exceeded".into());
        }
        if node.id.is_empty() || !ids.insert(&node.id) {
            return Err("Duplicate block ID".into());
        }
        if node
            .width
            .is_some_and(|w| !w.is_finite() || !(8. ..=1200.).contains(&w))
        {
            return Err("Invalid block width".into());
        }
        if node.placement.as_ref().is_some_and(|p| {
            p.position
                .iter()
                .any(|v| !v.is_finite() || *v < 0. || *v > 4000.)
                || p.size
                    .iter()
                    .any(|v| !v.is_finite() || *v < 1. || *v > 4000.)
                || p.content_size.is_some_and(|size| {
                    size.iter().any(|v| !v.is_finite() || *v < 1. || *v > 4000.)
                })
        }) {
            return Err("Invalid block placement".into());
        }
        if node.name.len() > 512 {
            return Err("Block name is too long".into());
        }
        let Some(plugin) = super::overlay_composer::plugin(&node.plugin) else {
            return Err(format!("Unknown block: {}", node.plugin));
        };
        plugin.validate(&node.settings)?;
        if !plugin.container() && !node.children.is_empty() {
            return Err("Leaf blocks cannot contain children".into());
        }
        validate_nodes(&node.children, depth + 1, count, ids)?;
    }
    Ok(())
}
