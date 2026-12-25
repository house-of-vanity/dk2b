//! Shared renderer for editor, native HUD, archive HUD and Vulkan paint bridge.
//! A plugin owns its settings schema, inspector and rendering; containers own children.
use super::overlay_contract::{self as contract, Contract, Evaluation, Output, Scalar, Truth};
use super::{
    overlay_document::{Node, Window},
    *,
};
use crate::phosphor::glyph;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// egui supports only one level of sublayers. Keep transformed blocks flat;
/// their transforms already include every logical ancestor.
pub(super) fn paint_root(ui: &egui::Ui) -> egui::LayerId {
    ui.ctx().memory(|m| {
        let mut layer = ui.layer_id();
        for _ in 0..32 {
            let Some(parent) = m.areas().parent_layer(layer) else {
                break;
            };
            if parent == layer {
                break;
            }
            layer = parent;
        }
        layer
    })
}

pub(super) trait BlockPlugin: Sync {
    fn key(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn icon(&self) -> &'static str {
        "arrows-out"
    }
    fn category(&self) -> &'static str {
        "Layout blocks"
    }
    fn description(&self) -> &'static str {
        self.title()
    }
    fn defaults(&self) -> Value {
        json!({})
    }
    fn container(&self) -> bool {
        false
    }
    fn contract(&self) -> Contract {
        contract::contract(self.key())
    }
    fn evaluate(
        &self,
        snapshot: Option<&UiSnapshot>,
        settings: &Value,
        inputs: &BTreeMap<String, Option<Scalar>>,
    ) -> Output {
        contract::evaluate_builtin(self.key(), snapshot, settings, inputs)
    }
    fn preferred_width(&self, _available: f32) -> Option<f32> {
        None
    }
    fn preferred_width_for(&self, _settings: &Value, available: f32) -> Option<f32> {
        self.preferred_width(available)
    }
    /// Opt in only when the block actually adapts to a user-assigned row width.
    fn supports_width(&self) -> bool {
        false
    }
    fn ai_tasks(&self, _node: &Node) -> Vec<crate::model::OverlayTask> {
        vec![]
    }
    fn validate(&self, settings: &Value) -> Result<(), String> {
        if settings.is_object() {
            Ok(())
        } else {
            Err("Block settings must be an object".into())
        }
    }
    fn inspect(&self, _ui: &mut egui::Ui, _settings: &mut Value) {}
    fn render(&self, ui: &mut egui::Ui, node: &Node, cx: &mut RenderContext<'_>);
}

pub(super) struct RenderContext<'a> {
    pub app: &'a mut BuddyApp,
    pub snapshot: Option<std::sync::Arc<UiSnapshot>>,
    pub pause: &'a mut pause_review::PauseReview,
    pub state: &'a mut BTreeMap<String, bool>,
    pub namespace: String,
    pub interactive: bool,
    pub playback: bool,
    pub preview: bool,
    pub editing: bool,
    pub compact: bool,
    pub expanded: bool,
    pub fraction: f32,
    pub note_corner: Option<egui::Pos2>,
    pub rects: Vec<(String, egui::Rect)>,
    pub layers: Vec<egui::LayerId>,
    pub root_layer: Option<egui::LayerId>,
    pub intrinsic: BTreeMap<String, egui::Vec2>,
    pub origins: BTreeMap<String, egui::Pos2>,
    pub layout_rects: BTreeMap<String, egui::Rect>,
    pub data: Evaluation,
}

impl RenderContext<'_> {
    fn command(&mut self, command: Option<ClientCommand>) {
        if !self.preview
            && !self.playback
            && let Some(command) = command
        {
            self.app.send(command);
        }
    }
    fn nodes(&mut self, ui: &mut egui::Ui, nodes: &[Node]) {
        let origin = ui.next_widget_position();
        for node in nodes.iter().filter(|n| n.enabled) {
            if !self.editing
                && node
                    .condition
                    .as_ref()
                    .is_some_and(|condition| self.data.test(condition) != Truth::True)
            {
                if node.reserve_space {
                    let key = egui::Id::new((&self.namespace, &node.id, "reserved_height"));
                    ui.allocate_space(egui::vec2(
                        ui.available_width(),
                        ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.),
                    ));
                }
                continue;
            }
            self.origins.insert(node.id.clone(), origin);
            if let Some(placement) = &node.placement {
                let rect = egui::Rect::from_min_size(
                    origin + egui::vec2(placement.position[0], placement.position[1]),
                    egui::vec2(placement.size[0], placement.size[1]),
                );
                let natural_key = egui::Id::new((&self.namespace, &node.id, "natural_size"));
                let base = placement
                    .content_size
                    .or_else(|| ui.data(|d| d.get_temp::<[f32; 2]>(natural_key)))
                    .unwrap_or(placement.size);
                let base = if node.plugin == "roshan" {
                    let size = super::overlay_roshan::size(&node.settings);
                    [size.x, size.y]
                } else {
                    base
                };
                let scale = (rect.width() / base[0])
                    .min(rect.height() / base[1])
                    .max(0.01);
                let mut local = egui::emath::TSTransform::new(rect.min.to_vec2(), scale);
                let root = self.root_layer.unwrap_or(ui.layer_id());
                let layer = egui::LayerId::new(
                    ui.layer_id().order,
                    root.id
                        .with((&self.namespace, "block_slot", self.layers.len())),
                );
                ui.ctx().set_sublayer(root, layer);
                ui.ctx().set_transform_layer(
                    layer,
                    ui.ctx()
                        .layer_transform_to_global(ui.layer_id())
                        .unwrap_or_default()
                        * local,
                );
                self.layers.push(layer);
                let start = self.rects.len();
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .layer_id(layer)
                        .id_salt((&node.id, "positioned"))
                        .max_rect(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(base[0], base[1]),
                        )),
                );
                child.set_clip_rect(local.inverse() * ui.clip_rect());
                child.set_width(base[0]);
                let mut placed = node.clone();
                placed.placement = None;
                placed.width = None;
                placed.grow = false;
                {
                    let _density = crate::overlay_scale::LayerDensity::scaled(child.ctx(), scale);
                    self.nodes(&mut child, std::slice::from_ref(&placed));
                }
                let natural = if node.plugin == "roshan" {
                    super::overlay_roshan::size(&node.settings)
                } else {
                    placement
                        .content_size
                        .map(|size| egui::vec2(size[0], size[1]))
                        .unwrap_or(egui::vec2(
                            base[0].max(child.min_rect().width()),
                            child.min_rect().height().max(1.),
                        ))
                };
                self.intrinsic.insert(node.id.clone(), natural);
                ui.data_mut(|d| d.insert_temp(natural_key, [natural.x, natural.y]));
                local.scaling = (rect.width() / natural.x)
                    .min(rect.height() / natural.y)
                    .max(0.01);
                ui.ctx().set_transform_layer(
                    layer,
                    ui.ctx()
                        .layer_transform_to_global(ui.layer_id())
                        .unwrap_or_default()
                        * local,
                );
                let rect = egui::Rect::from_min_size(rect.min, natural * local.scaling);
                for (id, bounds) in &mut self.rects[start..] {
                    *bounds = local * *bounds;
                    if let Some(origin) = self.origins.get_mut(id) {
                        *origin = local * *origin;
                    }
                    if let Some(layout) = self.layout_rects.get_mut(id) {
                        *layout = local * *layout;
                    }
                }
                self.origins.insert(node.id.clone(), origin);
                self.layout_rects.insert(node.id.clone(), rect);
                if let Some((_, bounds)) =
                    self.rects.iter_mut().rev().find(|(id, _)| id == &node.id)
                {
                    *bounds = rect.intersect(ui.clip_rect());
                }
                ui.advance_cursor_after_rect(rect);
                continue;
            }
            let Some(plugin) = plugin(&node.plugin) else {
                continue;
            };
            let mut top = ui.next_widget_position();
            let available_width = ui.available_width();
            let width = node
                .width
                .filter(|_| plugin.supports_width())
                .or_else(|| (node.grow && plugin.supports_width()).then_some(available_width))
                .or_else(|| plugin.preferred_width_for(&node.settings, available_width))
                .unwrap_or(available_width)
                .clamp(8., available_width.max(8.));
            top.x += (available_width - width).max(0.)
                * align_factor(label(&node.settings, "layout_align_x", "start"));
            // Stable IDs isolate timers, focus and scroll between profiles and blocks.
            let id = egui::Id::new((&self.namespace, &node.id));
            ui.push_id(id, |ui| {
                if self.editing
                    && node
                        .condition
                        .as_ref()
                        .is_some_and(|condition| self.data.test(condition) != Truth::True)
                {
                    ui.multiply_opacity(0.35);
                }
                let fixed = node
                    .width
                    .filter(|_| plugin.supports_width())
                    .map(|w| w.clamp(8., ui.available_width().max(8.)));
                if let Some(width) = fixed.filter(|w| *w < ui.available_width() - 0.1) {
                    let available = ui.available_width();
                    let factor = align_factor(label(&node.settings, "layout_align_x", "start"));
                    let origin =
                        ui.next_widget_position() + egui::vec2((available - width) * factor, 0.);
                    let mut child =
                        ui.new_child(egui::UiBuilder::new().id_salt("fixed_width").max_rect(
                            egui::Rect::from_min_size(origin, egui::vec2(width, 10000.)),
                        ));
                    child.set_width(width);
                    plugin.render(&mut child, node, self);
                    ui.allocate_space(egui::vec2(available, child.min_rect().height()));
                } else {
                    plugin.render(ui, node, self);
                }
                if self.editing && plugin.container() && node.children.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 26.),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rect, 3., Color32::from_white_alpha(6));
                    ui.painter().rect_stroke(
                        rect,
                        3.,
                        egui::Stroke::new(0.7_f32, MUTED.gamma_multiply(0.5)),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        tr(ui, "Drop blocks here"),
                        egui::FontId::proportional(9.),
                        MUTED,
                    );
                }
            });
            let bottom = ui.next_widget_position().y - ui.spacing().item_spacing.y;
            ui.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new((&self.namespace, &node.id, "reserved_height")),
                    (bottom - top.y).max(0.),
                )
            });
            let bounds =
                egui::Rect::from_min_size(top, egui::vec2(width, (bottom - top.y).max(1.)));
            self.layout_rects.insert(node.id.clone(), bounds);
            self.rects
                .push((node.id.clone(), bounds.intersect(ui.clip_rect())));
        }
    }
}

pub(super) fn render(ui: &mut egui::Ui, window: &Window, scene: &str, cx: &mut RenderContext<'_>) {
    cx.root_layer = Some(paint_root(ui));
    if scene == "match" {
        ui.spacing_mut().item_spacing = egui::vec2(1., 1.);
    }
    if let Some(nodes) = window.scenes.get(scene) {
        cx.nodes(ui, nodes);
    }
}

/// A producer remains visible when any enabled instance is outside collapsed ancestry.
pub(super) fn recommendations_visible(
    window: &Window,
    scene: &str,
    state: &BTreeMap<String, bool>,
    namespace: &str,
) -> bool {
    fn visible(nodes: &[Node], state: &BTreeMap<String, bool>, namespace: &str) -> bool {
        nodes.iter().filter(|n| n.enabled).any(|node| {
            if node.plugin == "collapse"
                && !state
                    .get(&format!("{namespace}/{}", node.id))
                    .copied()
                    .unwrap_or(flag(&node.settings, "expanded", true))
            {
                return false;
            }
            node.plugin == "recommendations" || visible(&node.children, state, namespace)
        })
    }
    window
        .scenes
        .get(scene)
        .is_some_and(|nodes| visible(nodes, state, namespace))
}

struct Builtin(&'static str, &'static str);
static PLUGINS: &[&dyn BlockPlugin] = &[
    &Builtin("players", "Players"),
    &Builtin("collapse", "Collapsible block"),
    &Builtin("recommendations", "Item suggestions"),
    &Builtin("farm", "GPM / XPM"),
    &Builtin("draft_button", "Draft button"),
    &Builtin("refresh", "Refresh button"),
    &Builtin("report_button", "Report button"),
    &Builtin("connection", "Connection status"),
    &Builtin("roshan", "Roshan status"),
    &Builtin("signal", "Data value"),
    &Builtin("condition", "Conditional block"),
    &Builtin("combat_combo", "Combat sequence"),
    &Builtin("canvas", "Free layout"),
    &Builtin("column", "Column"),
    &Builtin("row", "Row"),
    &Builtin("text", "Text"),
    &Builtin("spacer", "Spacer"),
    &Builtin("party", "Party"),
    &Builtin("draft", "Draft"),
    &Builtin("pause", "Pause review"),
];
pub(super) fn plugins() -> impl Iterator<Item = &'static dyn BlockPlugin> {
    PLUGINS.iter().copied()
}
pub(super) fn plugin(key: &str) -> Option<&'static dyn BlockPlugin> {
    plugins().find(|p| p.key() == key)
}

fn flag(settings: &Value, key: &str, default: bool) -> bool {
    settings[key].as_bool().unwrap_or(default)
}
fn label<'a>(settings: &'a Value, key: &str, default: &'a str) -> &'a str {
    settings[key].as_str().unwrap_or(default)
}
fn checkbox(ui: &mut egui::Ui, settings: &mut Value, key: &str, title: &str, default: bool) {
    let mut value = flag(settings, key, default);
    if ui.checkbox(&mut value, tr(ui, title)).changed() {
        settings[key] = value.into();
    }
}

impl BlockPlugin for Builtin {
    fn icon(&self) -> &'static str {
        match self.0 {
            "players" | "party" => "users",
            "recommendations" => "coins",
            "farm" => "timer",
            "draft" | "draft_button" => "game-controller",
            "report_button" => "warning-circle",
            "refresh" => "arrow-clockwise",
            "connection" => "plug",
            "roshan" => "skull",
            "signal" => "database",
            "condition" => "eye",
            "combat_combo" => "lightning",
            "column" => "arrow-up",
            "row" => "arrows-out",
            "collapse" => "arrows-in",
            "text" => "book-open",
            "spacer" => "minus",
            "pause" => "clock-counter-clockwise",
            _ => "arrows-out",
        }
    }
    fn category(&self) -> &'static str {
        match self.0 {
            "recommendations" | "combat_combo" => "AI suggestions",
            "party" | "draft" | "pause" => "Match screens",
            "players" | "farm" | "draft_button" | "report_button" | "refresh" | "connection"
            | "roshan" | "signal" => "Game blocks",
            _ => "Layout blocks",
        }
    }
    fn description(&self) -> &'static str {
        match self.0 {
            "row" => "Place blocks side by side.",
            "column" => "Stack blocks vertically.",
            "collapse" => "A titled section you can fold.",
            "condition" => "Show its contents when a rule is true.",
            "players" => "Hero, resources, abilities and readiness in one aligned row.",
            "recommendations" => "Item suggestions for a chosen goal. Uses AI.",
            "combat_combo" => "Recommended spell order. Uses AI.",
            "farm" => "Gold and experience per minute.",
            "draft_button" => "Open the hero picker from a small button.",
            "refresh" => "Refresh all active recommendation tasks.",
            "connection" => "Live game connection indicator.",
            "roshan" => "Observed Roshan location, available to conditions.",
            "signal" => "Display a game field or another block's output.",
            "text" => "Your own caption or note.",
            "spacer" => "Leave space between blocks.",
            "party" => "Your party and online contacts.",
            "draft" => "Hero picks for both teams.",
            "pause" => "Match summary while the game is paused.",
            _ => self.1,
        }
    }
    fn key(&self) -> &'static str {
        self.0
    }
    fn title(&self) -> &'static str {
        self.1
    }
    fn ai_tasks(&self, node: &Node) -> Vec<crate::model::OverlayTask> {
        if self.0 == "combat_combo" {
            return vec![crate::model::OverlayTask::CombatCombo];
        }
        if self.0 != "recommendations" {
            return vec![];
        }
        let goal = label(&node.settings, "goal", "current");
        vec![crate::model::OverlayTask::Items {
            goal: crate::model::BuildPurpose::ALL
                .iter()
                .copied()
                .find(|p| p.key() == goal),
            limit: node.settings["count"].as_u64().unwrap_or(4).clamp(1, 4) as u8,
        }]
    }
    fn container(&self) -> bool {
        matches!(
            self.0,
            "canvas" | "collapse" | "column" | "row" | "condition"
        )
    }
    fn preferred_width(&self, available: f32) -> Option<f32> {
        match self.0 {
            "farm" => Some(
                if available
                    < 80. + crate::model::BuildPurpose::SHOP_FOCUSES.len() as f32 * 15. + 30.
                {
                    41.
                } else {
                    80.
                },
            ),
            "draft_button" => Some(18.),
            "refresh" => Some(18.),
            "report_button" => Some(18.),
            "connection" => Some(11.),
            "roshan" => Some(96_f32.min(available)),
            _ => None,
        }
    }
    fn preferred_width_for(&self, settings: &Value, available: f32) -> Option<f32> {
        if self.0 == "roshan" {
            Some(super::overlay_roshan::size(settings).x.min(available))
        } else {
            self.preferred_width(available)
        }
    }
    fn supports_width(&self) -> bool {
        matches!(
            self.0,
            "text"
                | "farm"
                | "spacer"
                | "signal"
                | "canvas"
                | "column"
                | "row"
                | "collapse"
                | "condition"
                | "recommendations"
        )
    }
    fn defaults(&self) -> Value {
        match self.0 {
            "players" => json!({"bars":true,"compact_numbers":false,"source":"all"}),
            "roshan" => json!({"appearance":"wide"}),
            "collapse" => json!({"title":"Section","expanded":true}),
            "text" => json!({"text":"Text"}),
            "spacer" => json!({"height":8.}),
            "row" => json!({"gap":1.}),
            "recommendations" => json!({"goal":"current","count":4}),
            _ => json!({}),
        }
    }
    fn validate(&self, settings: &Value) -> Result<(), String> {
        if !settings.is_object() {
            return Err("Block settings must be an object".into());
        }
        for key in [
            "bars",
            "compact_numbers",
            "dense",
            "expanded",
            "recommendations",
            "divider",
        ] {
            if settings.get(key).is_some_and(|v| !v.is_boolean()) {
                return Err(format!("{key} must be a boolean"));
            }
        }
        for key in ["title", "text", "source", "goal"] {
            if settings
                .get(key)
                .is_some_and(|v| v.as_str().is_none_or(|s| s.len() > 4096))
            {
                return Err(format!("Invalid {key}"));
            }
        }
        if self.0 == "players"
            && !["all", "local", "team"].contains(&label(settings, "source", "all"))
        {
            return Err("Unknown player source".into());
        }
        if self.0 == "recommendations" {
            let goal = label(settings, "goal", "current");
            if goal != "current"
                && !crate::model::BuildPurpose::ALL
                    .iter()
                    .any(|p| p.key() == goal)
            {
                return Err("Unknown recommendation goal".into());
            }
            if settings
                .get("count")
                .is_some_and(|v| v.as_u64().is_none_or(|n| !(1..=4).contains(&n)))
            {
                return Err("Expected 1–4 items".into());
            }
        }
        if let Some(height) = settings.get("height") {
            let maximum = if self.0 == "canvas" { 2400. } else { 200. };
            if height
                .as_f64()
                .is_none_or(|h| !h.is_finite() || !(0. ..=maximum).contains(&h))
            {
                return Err("Invalid spacer height".into());
            }
        }
        Ok(())
    }
    fn inspect(&self, ui: &mut egui::Ui, settings: &mut Value) {
        let l = lang(ui);
        if matches!(self.0, "players" | "recommendations") {
            checkbox(ui, settings, "dense", "Compact display", false);
        }
        match self.0 {
            "players" => {
                ui.horizontal(|ui| {
                    checkbox(ui, settings, "bars", "Resource bars", true);
                    checkbox(ui, settings, "compact_numbers", "Compact numbers", false);
                });
                let mut source = label(settings, "source", "all").to_owned();
                ui.horizontal(|ui| {
                    ui.label(l.text("Player source"));
                    egui::ComboBox::from_id_salt("player_source")
                        .width(ui.available_width() - 4.)
                        .truncate()
                        .selected_text(l.text(match source.as_str() {
                            "local" => "You",
                            "team" => "Teammates",
                            _ => "All players",
                        }))
                        .show_ui(ui, |ui| {
                            for (value, title) in [
                                ("all", "All players"),
                                ("local", "You"),
                                ("team", "Teammates"),
                            ] {
                                ui.selectable_value(&mut source, value.into(), l.text(title));
                            }
                        });
                });
                settings["source"] = source.into();
            }
            "collapse" => {
                let mut title = label(settings, "title", "Section").to_owned();
                ui.horizontal(|ui| {
                    ui.label(l.text("Heading"));
                    ui.add(
                        egui::TextEdit::singleline(&mut title)
                            .desired_width(ui.available_width())
                            .char_limit(120),
                    );
                });
                settings["title"] = title.into();
                checkbox(ui, settings, "expanded", "Initially expanded", true);
            }
            "recommendations" => {
                let mut goal = label(settings, "goal", "current").to_owned();
                ui.horizontal(|ui| {
                    ui.label(l.text("Recommendation goal"));
                    egui::ComboBox::from_id_salt("goal")
                        .width(ui.available_width() - 4.)
                        .truncate()
                        .selected_text(l.text(goal_title(&goal)))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut goal,
                                "current".into(),
                                l.text("Current direction"),
                            );
                            for purpose in crate::model::BuildPurpose::ALL {
                                ui.selectable_value(
                                    &mut goal,
                                    purpose.key().into(),
                                    purpose.label(l),
                                )
                                .on_hover_text(purpose.description(l));
                            }
                        });
                });
                settings["goal"] = goal.into();
                let mut count = settings["count"].as_u64().unwrap_or(4);
                ui.horizontal(|ui| {
                    ui.label(l.text("Item count"));
                    ui.add(egui::DragValue::new(&mut count).range(1..=4));
                });
                settings["count"] = count.into();
            }
            "canvas" => {
                let mut height = node_height(settings);
                ui.add(
                    egui::DragValue::new(&mut height)
                        .range(40. ..=2400.)
                        .prefix(l.text("Height"))
                        .suffix(" px"),
                );
                settings["height"] = height.into();
            }
            "row" => {
                let mut gap = settings["gap"].as_f64().unwrap_or(1.);
                ui.horizontal(|ui| {
                    ui.label(l.text("Spacing"));
                    ui.add(egui::DragValue::new(&mut gap).range(0. ..=32.));
                    checkbox(ui, settings, "divider", "Divider", false);
                });
                settings["gap"] = gap.into();
                alignment_picker(ui, settings, "layout_align_y", "Vertical alignment", false);
            }
            "roshan" => {
                let mut appearance = label(settings, "appearance", "wide").to_owned();
                let previous_appearance = appearance.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.label(l.text("Appearance"));
                    for (key, title) in [("icon", "Icon"), ("square", "Square"), ("wide", "Wide")] {
                        ui.selectable_value(&mut appearance, key.into(), l.text(title));
                    }
                });
                if appearance != previous_appearance {
                    settings["appearance"] = appearance.into();
                }
                let mut rules = label(settings, "pit_rules", "7.41+").to_owned();
                let previous = rules.clone();
                ui.horizontal(|ui| {
                    ui.label(l.text("Pit rules"));
                    egui::ComboBox::from_id_salt("roshan_rules")
                        .selected_text(&rules)
                        .show_ui(ui, |ui| {
                            for value in ["7.41+", "7.38-7.40"] {
                                ui.selectable_value(&mut rules, value.into(), value);
                            }
                        });
                });
                if rules != previous {
                    settings["pit_rules"] = rules.into();
                }
            }
            "text" => {
                let mut text = label(settings, "text", "Text").to_owned();
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .desired_width(ui.available_width())
                        .char_limit(4096),
                );
                settings["text"] = text.into();
            }
            "spacer" => {
                let mut height = settings["height"].as_f64().unwrap_or(8.);
                ui.add(egui::Slider::new(&mut height, 0. ..=200.).text(l.text("Height")));
                settings["height"] = height.into();
            }
            _ => {}
        }
    }
    fn render(&self, ui: &mut egui::Ui, node: &Node, cx: &mut RenderContext<'_>) {
        use crate::overlay_dashboard as dashboard;
        match self.0 {
            "players" => {
                if let Some(snapshot) = &cx.snapshot {
                    if let Some(raw) = snapshot.live.as_ref() {
                        dashboard::show_configured_players(
                            ui,
                            snapshot,
                            raw,
                            &mut cx.app.icons,
                            &cx.app.chat_text,
                            cx.compact,
                            dashboard::PlayerOptions {
                                bars: flag(&node.settings, "bars", true),
                                compact_numbers: flag(&node.settings, "compact_numbers", false),
                                fit_spells: flag(&node.settings, "dense", false),
                                source: label(&node.settings, "source", "all"),
                            },
                        );
                    }
                } else {
                    ui.allocate_ui(egui::vec2(ui.available_width(), 90.), |ui| {
                        ui.label(tr(ui, "Connecting…"));
                    });
                }
            }
            "recommendations" => {
                if let Some(snapshot) = &cx.snapshot {
                    if let Some(data) = cx
                        .data
                        .blocks
                        .get(&node.id)
                        .and_then(|o| o.recommendation.as_ref())
                    {
                        let command = dashboard::recommendations(
                            ui,
                            snapshot,
                            &mut cx.app.icons,
                            &cx.app.chat_text,
                            cx.interactive && !cx.preview,
                            flag(&node.settings, "dense", false),
                            data,
                        );
                        cx.command(command);
                    }
                } else {
                    ui.allocate_space(egui::vec2(ui.available_width(), 44.));
                }
            }
            "farm" => {
                if let Some(snapshot) = &cx.snapshot {
                    dashboard::farm_summary(ui, snapshot);
                } else {
                    ui.allocate_space(egui::vec2(ui.available_width(), 20.));
                }
            }
            "report_button" => cx
                .app
                .dev_note_block(ui, cx.preview || cx.playback, cx.interactive),
            "draft_button" => {
                cx.note_corner = Some(dashboard::draft_button(ui, cx.interactive && !cx.preview));
            }
            "refresh" => {
                if let Some(snapshot) = &cx.snapshot {
                    let command =
                        dashboard::refresh(ui, snapshot, cx.interactive && !cx.preview, true);
                    cx.command(command);
                }
            }
            "connection" => {
                if let Some(snapshot) = &cx.snapshot {
                    dashboard::connection(ui, snapshot);
                    if cx.interactive && !cx.preview && !cx.playback {
                        if let Some(response) = ui.ctx().read_response(ui.id().with("connection")) {
                            response
                                .on_hover_text(tr(ui, "Right-click to switch overlay profile"))
                                .context_menu(|ui| cx.app.overlay_profile_menu(ui));
                        }
                    }
                }
            }
            "collapse" => {
                let state_key = format!("{}/{}", cx.namespace, node.id);
                let mut expanded =
                    *cx.state
                        .get(&state_key)
                        .unwrap_or(&flag(&node.settings, "expanded", true));
                let title = label(&node.settings, "title", "Section");
                dashboard::collapse_header(ui, tr(ui, title), cx.interactive, &mut expanded);
                cx.state.insert(state_key, expanded);
                let fraction =
                    ui.ctx()
                        .animate_bool_with_time(ui.id().with("shop_open"), expanded, 0.14);
                if flag(&node.settings, "recommendations", false) {
                    cx.expanded = expanded;
                    cx.fraction = fraction;
                }
                if !expanded && fraction <= 0.001 && !cx.editing {
                    return;
                }
                let height_key = ui.id().with("body_height");
                let height = ui.data(|d| d.get_temp::<f32>(height_key)).unwrap_or(44.);
                let origin = ui.next_widget_position();
                let mut child = ui.new_child(egui::UiBuilder::new().id_salt("body").max_rect(
                    egui::Rect::from_min_size(origin, egui::vec2(ui.available_width(), 10000.)),
                ));
                child.set_clip_rect(ui.clip_rect().intersect(egui::Rect::from_min_size(
                    origin,
                    egui::vec2(ui.available_width(), height * fraction),
                )));
                if !expanded {
                    child.disable();
                }
                // Closing animation still measures the body but cannot trigger actions.
                let interactive = cx.interactive;
                cx.interactive &= expanded;
                cx.nodes(&mut child, &node.children);
                cx.interactive = interactive;
                let measured = child.min_rect().height();
                ui.data_mut(|d| d.insert_temp(height_key, measured));
                ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), measured * fraction),
                    egui::Sense::hover(),
                );
            }
            "canvas" => {
                let origin = ui.next_widget_position();
                let size = egui::vec2(ui.available_width(), node_height(&node.settings));
                let rect = egui::Rect::from_min_size(origin, size);
                let mut child =
                    ui.new_child(egui::UiBuilder::new().id_salt("free_canvas").max_rect(rect));
                child.set_width(size.x);
                child.set_clip_rect(ui.clip_rect().intersect(rect));
                cx.nodes(&mut child, &node.children);
                ui.allocate_exact_size(size, egui::Sense::hover());
            }
            "column" | "condition" => cx.nodes(ui, &node.children),
            "row" => {
                let children: Vec<_> = node
                    .children
                    .iter()
                    .filter(|n| {
                        n.enabled
                            && (cx.editing
                                || n.condition
                                    .as_ref()
                                    .is_none_or(|c| cx.data.test(c) == Truth::True))
                    })
                    .collect();
                let available = ui.available_width();
                let gap = node.settings["gap"].as_f64().unwrap_or(1.).clamp(0., 32.) as f32;
                let preferred: Vec<_> = children
                    .iter()
                    .map(|n| {
                        let resizable = plugin(&n.plugin).is_some_and(|p| p.supports_width());
                        if n.grow && resizable {
                            None
                        } else {
                            n.width.filter(|_| resizable).or_else(|| {
                                plugin(&n.plugin)
                                    .and_then(|p| p.preferred_width_for(&n.settings, available))
                            })
                        }
                    })
                    .collect();
                let fixed: f32 = preferred.iter().flatten().sum();
                let flexible = preferred.iter().filter(|w| w.is_none()).count().max(1);
                let share = ((available - fixed - gap * children.len().saturating_sub(1) as f32)
                    / flexible as f32)
                    .max(1.);
                let origin = ui.next_widget_position();
                let height = node.settings["height"].as_f64().unwrap_or(0.) as f32;
                if flag(&node.settings, "divider", false) && cx.fraction > 0.01 {
                    ui.painter().hline(
                        origin.x..=origin.x + available,
                        origin.y,
                        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(30)),
                    );
                }
                let aligned = label(&node.settings, "layout_align_y", "start") != "start"
                    || children.iter().any(|n| {
                        n.settings["layout_align_y"]
                            .as_str()
                            .is_some_and(|s| s != "inherit" && s != "start")
                    });
                if aligned {
                    let widths: Vec<_> = preferred.iter().map(|w| w.unwrap_or(share)).collect();
                    let heights: Vec<f32> = children
                        .iter()
                        .zip(&widths)
                        .map(|(n, w)| {
                            ui.data(|d| {
                                d.get_temp(egui::Id::new((
                                    &cx.namespace,
                                    &node.id,
                                    &n.id,
                                    w.to_bits(),
                                    "row_height",
                                )))
                            })
                            .unwrap_or(20.)
                        })
                        .collect();
                    let row_height = heights.iter().copied().fold(height, f32::max);
                    let mut x = origin.x;
                    let mut measured_max = height;
                    for ((child, width), cached) in children.iter().zip(widths).zip(heights) {
                        let alignment = child.settings["layout_align_y"]
                            .as_str()
                            .filter(|s| *s != "inherit")
                            .unwrap_or(label(&node.settings, "layout_align_y", "start"));
                        let y = origin.y + (row_height - cached).max(0.) * align_factor(alignment);
                        let mut child_ui =
                            ui.new_child(egui::UiBuilder::new().id_salt(&child.id).max_rect(
                                egui::Rect::from_min_size(
                                    egui::pos2(x, y),
                                    egui::vec2(width, 10000.),
                                ),
                            ));
                        child_ui.set_width(width);
                        cx.nodes(&mut child_ui, std::slice::from_ref(*child));
                        let measured = child_ui.min_rect().height();
                        measured_max = measured_max.max(measured);
                        ui.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new((
                                    &cx.namespace,
                                    &node.id,
                                    &child.id,
                                    width.to_bits(),
                                    "row_height",
                                )),
                                measured,
                            )
                        });
                        if (measured - cached).abs() > 0.1 {
                            ui.ctx().request_discard("overlay row size changed");
                        }
                        x += width + gap;
                    }
                    ui.allocate_space(egui::vec2(available, row_height.max(measured_max)));
                } else {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.horizontal_top(|ui| {
                            for (child, width) in children.into_iter().zip(preferred) {
                                let width = width.unwrap_or(share);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, height),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(width);
                                        cx.nodes(ui, std::slice::from_ref(child));
                                    },
                                );
                            }
                        });
                    });
                }
            }
            "roshan" => super::overlay_roshan::draw(
                ui,
                cx.data.blocks.get(&node.id).map(AsRef::as_ref),
                &node.settings,
                cx.snapshot.as_deref(),
            ),
            "signal" => {
                let port = "value";
                let value = cx
                    .data
                    .blocks
                    .get(&node.id)
                    .and_then(|o| o.fields.get(port));
                let text = match value {
                    Some(Scalar::Bool(v)) => if *v { "true" } else { "false" }.into(),
                    Some(Scalar::Number(v)) => format!("{v:.0}"),
                    Some(Scalar::Text(v)) => lang(ui).text(v).to_owned(),
                    None => "—".into(),
                };
                ui.label(text);
            }
            "combat_combo" => {
                let combo = cx
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.overlay_plan.as_ref())
                    .map(|p| p.combo.as_slice())
                    .unwrap_or_default();
                ui.allocate_ui(egui::vec2(ui.available_width(), 22.), |ui| {
                    ui.horizontal(|ui| {
                        if let Some(error) = cx
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.overlay_plan.as_ref())
                            .and_then(|p| p.task_errors.get("combat_combo"))
                        {
                            ui.label(glyph("warning-circle")).on_hover_text(format!(
                                "{}\n{error}",
                                tr(ui, "AI block temporarily paused. Refresh to retry.")
                            ));
                        } else if combo.is_empty() {
                            ui.weak("—");
                        }
                        for spell in combo.iter().take(4) {
                            if let Some(texture) = cx.app.icons.get(ui.ctx(), "abilities", spell) {
                                let size = crate::icons::fitted_rect(
                                    egui::Rect::from_min_size(
                                        egui::Pos2::ZERO,
                                        egui::vec2(20., 20.),
                                    ),
                                    texture.size_vec2(),
                                )
                                .size();
                                let response = ui.image((texture.id(), size));
                                cx.app.chat_text.attach_tooltip(
                                    &response,
                                    response.rect,
                                    "abilities",
                                    spell,
                                    None,
                                );
                            } else {
                                ui.label(glyph("lightning")).on_hover_text(spell);
                            }
                        }
                    });
                });
            }
            "text" => {
                ui.label(tr(ui, label(&node.settings, "text", "Text")));
            }
            "spacer" => {
                ui.allocate_space(egui::vec2(
                    ui.available_width(),
                    (node.settings["height"].as_f64().unwrap_or(8.) as f32).max(if cx.editing {
                        20.
                    } else {
                        0.
                    }),
                ));
            }
            "party" => cx.app.party_view(ui, cx.snapshot.as_deref()),
            "draft" => cx.app.draft_view(
                ui,
                cx.snapshot.as_deref(),
                cx.interactive && !cx.playback && !cx.preview,
            ),
            "pause" => {
                cx.pause
                    .draw(ui, cx.interactive && !cx.preview, &mut cx.app.icons);
            }
            _ => {}
        }
    }
}

fn goal_title(goal: &str) -> &str {
    crate::model::BuildPurpose::ALL
        .iter()
        .find(|p| p.key() == goal)
        .map_or("Current direction", |p| p.label(Language::English))
}

fn align_factor(value: &str) -> f32 {
    match value {
        "center" => 0.5,
        "end" => 1.,
        _ => 0.,
    }
}
pub(super) fn alignment_picker(
    ui: &mut egui::Ui,
    settings: &mut Value,
    key: &str,
    title: &str,
    inherit: bool,
) {
    let l = lang(ui);
    let mut value = label(settings, key, if inherit { "inherit" } else { "start" }).to_owned();
    let titles = if key == "layout_align_y" {
        ["Top", "Center", "Bottom"]
    } else {
        ["Left", "Center", "Right"]
    };
    ui.horizontal(|ui| {
        ui.label(l.text(title));
        if inherit {
            ui.selectable_value(&mut value, "inherit".into(), l.text("Inherit"));
        }
        for (index, key) in ["start", "center", "end"].iter().enumerate() {
            ui.selectable_value(&mut value, (*key).into(), l.text(titles[index]));
        }
    });
    settings[key] = value.into();
}

fn node_height(settings: &Value) -> f32 {
    settings["height"].as_f64().unwrap_or(220.).clamp(1., 2400.) as f32
}
