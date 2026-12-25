//! Shared serializable widget tree. Each game owns its block keys, scenes and data.
pub mod settings;
pub mod shell;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Bool(bool),
    Number(f64),
    Text(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignalRef {
    Game { port: String },
    Block { node: String, port: String },
}
impl Default for SignalRef {
    fn default() -> Self {
        Self::Game {
            port: "connected".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Equal,
    NotEqual,
    Greater,
    AtLeast,
    Less,
    AtMost,
    Known,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    All {
        rules: Vec<Condition>,
    },
    Any {
        rules: Vec<Condition>,
    },
    Not {
        rule: Box<Condition>,
    },
    Compare {
        source: SignalRef,
        op: Operator,
        value: Scalar,
    },
}
impl Default for Condition {
    fn default() -> Self {
        Self::Compare {
            source: Default::default(),
            op: Operator::Equal,
            value: Scalar::Bool(true),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// Logical render size before a uniform corner scale. Absent in legacy layouts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_size: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub placement: Option<Placement>,
    pub id: String,
    pub plugin: String,
    pub enabled: bool,
    pub settings: Value,
    pub children: Vec<Node>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, SignalRef>,
    #[serde(default)]
    pub condition: Option<Condition>,
    #[serde(default)]
    pub reserve_space: bool,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub grow: bool,
}

impl Node {
    pub fn new(id: &str, plugin: &str, settings: Value) -> Self {
        Self {
            placement: None,
            id: id.into(),
            plugin: plugin.into(),
            enabled: true,
            settings,
            children: vec![],
            name: String::new(),
            inputs: Default::default(),
            condition: None,
            reserve_space: false,
            width: None,
            grow: false,
        }
    }
    pub fn find_mut(&mut self, id: &str) -> Option<&mut Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|n| n.find_mut(id))
    }
    pub fn find(&self, id: &str) -> Option<&Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|n| n.find(id))
    }
    pub fn fresh_ids(&mut self) {
        fn assign(node: &mut Node, ids: &mut BTreeMap<String, String>) {
            let old = node.id.clone();
            node.id = uuid::Uuid::new_v4().to_string();
            ids.insert(old, node.id.clone());
            for child in &mut node.children {
                assign(child, ids);
            }
        }
        fn source(source: &mut SignalRef, ids: &BTreeMap<String, String>) {
            if let SignalRef::Block { node, .. } = source {
                if let Some(next) = ids.get(node) {
                    *node = next.clone();
                }
            }
        }
        fn condition(rule: &mut Condition, ids: &BTreeMap<String, String>) {
            match rule {
                Condition::All { rules } | Condition::Any { rules } => {
                    for rule in rules {
                        condition(rule, ids);
                    }
                }
                Condition::Not { rule } => condition(rule, ids),
                Condition::Compare {
                    source: binding, ..
                } => source(binding, ids),
            }
        }
        fn rewrite(node: &mut Node, ids: &BTreeMap<String, String>) {
            for binding in node.inputs.values_mut() {
                source(binding, ids);
            }
            if let Some(rule) = &mut node.condition {
                condition(rule, ids);
            }
            for child in &mut node.children {
                rewrite(child, ids);
            }
        }
        let mut ids = BTreeMap::new();
        assign(self, &mut ids);
        rewrite(self, &ids);
    }
}

pub fn find(nodes: &[Node], id: &str) -> Option<Node> {
    nodes.iter().find_map(|n| n.find(id)).cloned()
}
pub fn find_mut<'a>(nodes: &'a mut [Node], id: &str) -> Option<&'a mut Node> {
    nodes.iter_mut().find_map(|n| n.find_mut(id))
}

/// Move an entire subtree without changing its IDs. Removing first prevents cycles.
pub fn remove(nodes: &mut Vec<Node>, id: &str) -> Option<Node> {
    if let Some(index) = nodes.iter().position(|n| n.id == id) {
        return Some(nodes.remove(index));
    }
    nodes.iter_mut().find_map(|n| remove(&mut n.children, id))
}

pub fn reorder(nodes: &mut [Node], id: &str, delta: isize) {
    if let Some(index) = nodes.iter().position(|n| n.id == id) {
        let target = index.saturating_add_signed(delta).min(nodes.len() - 1);
        if target > index {
            nodes[index..=target].rotate_left(1);
        } else if target < index {
            nodes[target..=index].rotate_right(1);
        }
    } else {
        for node in nodes {
            reorder(&mut node.children, id, delta);
        }
    }
}
