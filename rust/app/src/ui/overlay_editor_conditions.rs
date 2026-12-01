use super::{
    overlay_contract::{self as contract, Condition, Operator, PortType, Scalar, SignalRef},
    overlay_document::{Node, Window},
    *,
};

pub(super) fn source_picker(ui: &mut egui::Ui, window: &Window, source: &mut SignalRef) -> bool {
    let before = source.clone();
    let l = lang(ui);
    let mut nodes = vec![];
    fn collect(nodes: &[Node], out: &mut Vec<Node>) {
        for n in nodes {
            out.push(n.clone());
            collect(&n.children, out);
        }
    }
    for list in window.scenes.values() {
        collect(list, &mut nodes);
    }
    let mut owner = match source {
        SignalRef::Game { .. } => String::new(),
        SignalRef::Block { node, .. } => node.clone(),
    };
    let title = if owner.is_empty() {
        l.text("Game state").to_owned()
    } else {
        nodes
            .iter()
            .find(|n| n.id == owner)
            .map(|n| block_title(n, l))
            .unwrap_or_else(|| l.text("Missing source").into())
    };
    let width = ui.available_width();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("source_owner")
            .width((width * 0.42 - 4.).max(80.))
            .truncate()
            .selected_text(title)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut owner, String::new(), l.text("Game state"));
                for node in &nodes {
                    ui.selectable_value(&mut owner, node.id.clone(), block_title(node, l));
                }
            });
        let ports = if owner.is_empty() {
            contract::GAME
        } else {
            nodes
                .iter()
                .find(|n| n.id == owner)
                .and_then(|n| super::overlay_composer::plugin(&n.plugin))
                .map(|p| p.contract().outputs)
                .unwrap_or_default()
        };
        let mut port = match source {
            SignalRef::Game { port } | SignalRef::Block { port, .. } => port.clone(),
        };
        if owner
            != match source {
                SignalRef::Game { .. } => "",
                SignalRef::Block { node, .. } => node,
            }
            || !ports.iter().any(|p| p.key == port)
        {
            port = ports.first().map_or("", |p| p.key).into();
        }
        egui::ComboBox::from_id_salt("source_port")
            .width(ui.available_width() - 2.)
            .truncate()
            .selected_text(
                ports
                    .iter()
                    .find(|p| p.key == port)
                    .map_or(port.as_str(), |p| l.text(p.title)),
            )
            .show_ui(ui, |ui| {
                for field in ports {
                    ui.selectable_value(&mut port, field.key.into(), l.text(field.title));
                }
            });
        *source = if owner.is_empty() {
            SignalRef::Game { port }
        } else {
            SignalRef::Block { node: owner, port }
        };
    });
    *source != before
}

pub(super) fn block_title(node: &Node, l: Language) -> String {
    let title = if !node.name.is_empty() {
        node.name.as_str()
    } else {
        node.settings["title"].as_str().unwrap_or_else(|| {
            super::overlay_composer::plugin(&node.plugin).map_or("", |p| p.title())
        })
    };
    format!("{} · {}", l.text(title), &node.id[..node.id.len().min(6)])
}

pub(super) fn edit(ui: &mut egui::Ui, window: &Window, rule: &mut Condition, depth: usize) {
    let l = lang(ui);
    let mut group_action = None;
    match rule {
        Condition::Compare { source, op, value } => {
            let changed = source_picker(ui, window, source);
            let kind = contract::port_type(window, source).unwrap_or(PortType::Any);
            if changed {
                *op = Operator::Equal;
                *value = match kind {
                    PortType::Bool => Scalar::Bool(true),
                    PortType::Number => Scalar::Number(0.),
                    PortType::Enum(options) => {
                        Scalar::Text(options.first().unwrap_or(&"").to_string())
                    }
                    _ => Scalar::Text(String::new()),
                };
            }
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("operator")
                    .width(100.)
                    .truncate()
                    .selected_text(l.text(operator_title(*op)))
                    .show_ui(ui, |ui| {
                        for operator in [
                            Operator::Equal,
                            Operator::NotEqual,
                            Operator::Greater,
                            Operator::AtLeast,
                            Operator::Less,
                            Operator::AtMost,
                            Operator::Known,
                            Operator::Unknown,
                        ] {
                            if matches!(
                                operator,
                                Operator::Greater
                                    | Operator::AtLeast
                                    | Operator::Less
                                    | Operator::AtMost
                            ) && !matches!(kind, PortType::Number | PortType::Any)
                            {
                                continue;
                            }
                            ui.selectable_value(op, operator, l.text(operator_title(operator)));
                        }
                    });
                if !matches!(op, Operator::Known | Operator::Unknown) {
                    match (kind, value) {
                        (PortType::Enum(options), Scalar::Text(value)) => {
                            egui::ComboBox::from_id_salt("enum_value")
                                .width(130.)
                                .truncate()
                                .selected_text(l.text(value))
                                .show_ui(ui, |ui| {
                                    for option in options {
                                        ui.selectable_value(
                                            value,
                                            option.to_string(),
                                            l.text(option),
                                        );
                                    }
                                });
                        }
                        (_, Scalar::Bool(value)) => {
                            ui.checkbox(value, l.text("Yes"));
                        }
                        (_, Scalar::Number(value)) => {
                            ui.add(egui::DragValue::new(value).speed(0.01));
                        }
                        (_, Scalar::Text(value)) => {
                            ui.add(
                                egui::TextEdit::singleline(value)
                                    .desired_width(120.)
                                    .char_limit(256),
                            );
                        }
                    }
                }
                if depth < 5 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("⋯", |ui| {
                            if ui.button(l.text("All conditions")).clicked() {
                                group_action = Some(0);
                                ui.close();
                            }
                            if ui.button(l.text("Any condition")).clicked() {
                                group_action = Some(1);
                                ui.close();
                            }
                            if ui.button(l.text("Negate")).clicked() {
                                group_action = Some(2);
                                ui.close();
                            }
                        });
                    });
                }
            });
        }
        Condition::All { .. } | Condition::Any { .. } => {
            let mut all = matches!(rule, Condition::All { .. });
            let mut add = false;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut all, true, l.text("All"));
                ui.selectable_value(&mut all, false, l.text("Any"));
                add = ui
                    .small_button("+")
                    .on_hover_text(l.text("Add condition"))
                    .clicked();
            });
            if all != matches!(rule, Condition::All { .. }) {
                let old = std::mem::take(rule);
                let rules = match old {
                    Condition::All { rules } | Condition::Any { rules } => rules,
                    _ => unreachable!(),
                };
                *rule = if all {
                    Condition::All { rules }
                } else {
                    Condition::Any { rules }
                };
            }
            let rules = match rule {
                Condition::All { rules } | Condition::Any { rules } => rules,
                _ => unreachable!(),
            };
            let mut remove = None;
            for (index, child) in rules.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_white_alpha(5))
                        .inner_margin(5)
                        .corner_radius(3)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                let width = (ui.available_width() - 22.).max(80.);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, 0.),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(width);
                                        edit(ui, window, child, depth + 1);
                                    },
                                );
                                if ui.small_button("×").clicked() {
                                    remove = Some(index);
                                }
                            });
                        });
                });
            }
            if let Some(index) = remove {
                rules.remove(index);
            }
            if rules.is_empty() {
                rules.push(Condition::default());
            }
            if rules.len() < 12 && add {
                rules.push(Condition::default());
            }
        }
        Condition::Not { rule: child } => {
            ui.weak(l.text("Negated condition"));
            ui.push_id("not", |ui| edit(ui, window, child, depth + 1));
        }
    }
    if let Some(action) = group_action {
        *rule = match action {
            0 => Condition::All {
                rules: vec![rule.clone()],
            },
            1 => Condition::Any {
                rules: vec![rule.clone()],
            },
            _ => Condition::Not {
                rule: Box::new(rule.clone()),
            },
        };
    }
}

fn operator_title(op: Operator) -> &'static str {
    match op {
        Operator::Equal => "Equals",
        Operator::NotEqual => "Does not equal",
        Operator::Greater => "Greater than",
        Operator::AtLeast => "At least",
        Operator::Less => "Less than",
        Operator::AtMost => "At most",
        Operator::Known => "Is known",
        Operator::Unknown => "Is unknown",
    }
}
