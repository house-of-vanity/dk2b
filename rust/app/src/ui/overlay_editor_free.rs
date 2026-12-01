use super::*;
use egui::{Pos2, Rect, Vec2};
#[derive(Clone)]
pub(super) struct Drag {
    pub nodes: Vec<Node>,
    pub source: String,
    pub origin: Pos2,
    pub grab: Vec2,
    pub size: Vec2,
}
impl Drag {
    pub fn begin(
        nodes: &[Node],
        rects: &[(String, Rect)],
        origins: &BTreeMap<String, Pos2>,
        source: &str,
        point: Pos2,
        bounds: Rect,
        new_node: Option<Node>,
    ) -> Option<Self> {
        let map: BTreeMap<_, _> = rects.iter().cloned().collect();
        let source_rect = *map.get(source)?;
        let root_origin = nodes
            .first()
            .and_then(|n| origins.get(&n.id))
            .copied()
            .unwrap_or(bounds.min);
        let existing = nodes.len() == 1 && nodes[0].plugin == "canvas";
        let origin = if existing {
            map.get(&nodes[0].id).map(|r| r.min).unwrap_or(root_origin)
        } else {
            root_origin
        };
        let mut children = if existing {
            nodes[0].children.clone()
        } else {
            nodes.to_vec()
        };
        fn freeze(
            nodes: &mut [Node],
            map: &BTreeMap<String, Rect>,
            origins: &BTreeMap<String, Pos2>,
            origin: Pos2,
        ) {
            for node in nodes {
                let Some(rect) = map.get(&node.id) else {
                    continue;
                };
                let child_origin = if node.plugin == "collapse" {
                    node.children
                        .first()
                        .and_then(|n| origins.get(&n.id))
                        .copied()
                        .unwrap_or(rect.min + egui::vec2(0., 13.))
                } else {
                    rect.min
                };
                freeze(&mut node.children, map, origins, child_origin);
                if matches!(node.plugin.as_str(), "row" | "column") {
                    node.plugin = "canvas".into();
                    node.settings["height"] = rect.height().max(40.).into();
                }
                node.placement = Some(doc::Placement {
                    position: [
                        (rect.left() - origin.x).max(0.),
                        (rect.top() - origin.y).max(0.),
                    ],
                    size: [rect.width().max(1.), rect.height().max(1.)],
                });
                node.width = None;
                node.grow = false;
            }
        }
        freeze(&mut children, &map, origins, origin);
        let moved = if let Some(node) = new_node {
            node
        } else {
            doc::remove(&mut children, source)?
        };
        children.push(moved);
        let mut canvas = if existing {
            nodes[0].clone()
        } else {
            Node::new(
                &uuid::Uuid::new_v4().to_string(),
                "canvas",
                serde_json::json!({"height":bounds.height().max(40.)}),
            )
        };
        canvas.children = children;
        let grab = if source_rect.contains(point) {
            point - source_rect.min
        } else {
            source_rect.size() / 2.
        };
        Some(Self {
            nodes: vec![canvas],
            source: source.into(),
            origin,
            grab,
            size: source_rect.size().min(bounds.size()),
        })
    }
    pub fn update(
        &mut self,
        point: Pos2,
        rects: &[(String, Rect)],
        bounds: Rect,
        threshold: f32,
        shift: bool,
    ) -> Vec<(bool, f32)> {
        let Some(source) = doc::find(&self.nodes, &self.source) else {
            return vec![];
        };
        let others: Vec<_> = rects
            .iter()
            .filter(|(id, _)| source.find(id).is_none() && id != &self.nodes[0].id)
            .map(|(_, r)| *r)
            .collect();
        let desired = Rect::from_min_size(point - self.grab, self.size);
        let (position, guides) = snap(desired, bounds, &others, threshold, shift);
        if let Some(node) = doc::find_mut(&mut self.nodes, &self.source) {
            node.placement = Some(doc::Placement {
                position: [
                    (position.x - self.origin.x).max(0.),
                    (position.y - self.origin.y).max(0.),
                ],
                size: [self.size.x.max(1.), self.size.y.max(1.)],
            });
        }
        guides
    }
}
/// Closest edge/center wins independently per axis; threshold is in screen pixels.
pub(super) fn snap(
    rect: Rect,
    bounds: Rect,
    others: &[Rect],
    threshold: f32,
    shift: bool,
) -> (Pos2, Vec<(bool, f32)>) {
    let mut position = rect.min;
    let mut guides = vec![];
    for horizontal in [true, false] {
        let (min, max, center, size) = if horizontal {
            (bounds.left(), bounds.right(), rect.center().x, rect.width())
        } else {
            (
                bounds.top(),
                bounds.bottom(),
                rect.center().y,
                rect.height(),
            )
        };
        let current = if horizontal { rect.left() } else { rect.top() };
        let mut lines = vec![min, min + 8., (min + max) / 2., max - 8., max];
        for other in others {
            if horizontal {
                lines.extend([other.left(), other.center().x, other.right()]);
            } else {
                lines.extend([other.top(), other.center().y, other.bottom()]);
            }
        }
        let anchors = [current, center, current + size];
        let mut best: Option<(f32, f32)> = None;
        for line in lines {
            for anchor in anchors {
                let delta = line - anchor;
                if delta.abs() <= threshold && best.is_none_or(|(old, _)| delta.abs() < old.abs()) {
                    best = Some((delta, line));
                }
            }
        }
        let delta = best.map_or(0., |(delta, line)| {
            guides.push((horizontal, line));
            if shift { 0. } else { delta }
        });
        let value = (current + delta).clamp(min, (max - size).max(min));
        if horizontal {
            position.x = value;
        } else {
            position.y = value;
        }
    }
    (position, guides)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_centers_padding_and_shift_use_the_same_visible_guides() {
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(200., 200.));
        let rect = Rect::from_min_size(egui::pos2(17., 57.), egui::vec2(20., 20.));
        let other = Rect::from_min_size(egui::pos2(20., 60.), egui::vec2(20., 20.));
        let (snapped, guides) = snap(rect, bounds, &[other], 6., false);
        assert_eq!(snapped, other.min);
        assert_eq!(guides.len(), 2);
        let (free, shift_guides) = snap(rect, bounds, &[other], 6., true);
        assert_eq!(free, rect.min);
        assert_eq!(shift_guides, guides);
        let (padding, _) = snap(
            Rect::from_min_size(egui::pos2(10., 10.), rect.size()),
            bounds,
            &[],
            4.,
            false,
        );
        assert_eq!(padding, egui::pos2(8., 8.));
        let (center, _) = snap(
            Rect::from_min_size(egui::pos2(89., 89.), rect.size()),
            bounds,
            &[],
            4.,
            false,
        );
        assert_eq!(center, egui::pos2(90., 90.));
    }
}
