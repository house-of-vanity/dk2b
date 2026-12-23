use super::*;
use egui::{Pos2, Rect, Vec2};

/// Back-to-front paint order, excluding ancestors when their children are hit.
pub(super) fn hit(
    nodes: &[Node],
    rects: &[(String, Rect)],
    point: Pos2,
    cycle: Option<&str>,
) -> Option<(String, Rect)> {
    let candidates: Vec<_> = rects
        .iter()
        .rev()
        .filter(|(_, rect)| rect.is_positive() && rect.contains(point))
        .collect();
    let ids: std::collections::BTreeSet<_> = candidates.iter().map(|(id, _)| id.as_str()).collect();
    let mut ancestors = std::collections::BTreeSet::new();
    fn mark<'a>(
        nodes: &'a [Node],
        ids: &std::collections::BTreeSet<&str>,
        ancestors: &mut std::collections::BTreeSet<&'a str>,
    ) -> bool {
        let mut any = false;
        for node in nodes {
            let child_hit = mark(&node.children, ids, ancestors);
            if child_hit {
                ancestors.insert(node.id.as_str());
            }
            any |= child_hit || ids.contains(node.id.as_str());
        }
        any
    }
    mark(nodes, &ids, &mut ancestors);
    let targets: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|(id, _)| !ancestors.contains(id.as_str()))
        .collect();
    let index = cycle
        .and_then(|selected| targets.iter().position(|(id, _)| id == selected))
        .map_or(0, |i| (i + 1) % targets.len().max(1));
    targets.get(index).map(|(id, rect)| (id.clone(), *rect))
}
pub(super) struct Resize {
    pub nodes: Vec<Node>,
    source: String,
    start: Rect,
    bounds: Rect,
}
impl Resize {
    pub fn begin(
        nodes: &[Node],
        rects: &[(String, Rect)],
        origins: &BTreeMap<String, Pos2>,
        source: &str,
        bounds: Rect,
        natural: Option<Vec2>,
    ) -> Option<Self> {
        let start = rects.iter().find(|(id, _)| id == source)?.1;
        let mut drag = Drag::begin(nodes, rects, origins, source, start.min, bounds, None)?;
        if let Some(size) = natural
            && let Some(p) =
                doc::find_mut(&mut drag.nodes, source).and_then(|n| n.placement.as_mut())
        {
            p.content_size = Some([size.x, size.y]);
        }
        Some(Self {
            nodes: drag.nodes,
            source: source.into(),
            start,
            bounds,
        })
    }
    pub fn update(&mut self, point: Pos2) {
        let size = self.start.size();
        let desired = point - self.start.min;
        let max = ((self.bounds.right() - self.start.left()) / size.x)
            .min((self.bounds.bottom() - self.start.top()) / size.y)
            .max(0.1)
            .min(8.);
        let min = (1. / size.min_elem()).max(0.1).min(max);
        let factor = (desired.dot(size) / size.length_sq()).clamp(min, max);
        if let Some(node) = doc::find_mut(&mut self.nodes, &self.source) {
            let p = node.placement.as_mut().unwrap();
            if p.content_size.is_none() {
                p.content_size = Some(p.size);
            }
            p.size = [(size.x * factor).max(1.), (size.y * factor).max(1.)];
        }
    }
}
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
                if let Some(placement) = &mut node.placement {
                    placement.position = [
                        (rect.left() - origin.x).max(0.),
                        (rect.top() - origin.y).max(0.),
                    ];
                    placement.size = [rect.width().max(1.), rect.height().max(1.)];
                    continue;
                }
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
                    node.settings["height"] = rect.height().max(1.).into();
                }
                node.placement = Some(doc::Placement {
                    position: [
                        (rect.left() - origin.x).max(0.),
                        (rect.top() - origin.y).max(0.),
                    ],
                    size: [rect.width().max(1.), rect.height().max(1.)],
                    content_size: Some([rect.width().max(1.), rect.height().max(1.)]),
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
            let content_size = node.placement.as_ref().and_then(|p| p.content_size);
            node.placement = Some(doc::Placement {
                position: [
                    (position.x - self.origin.x).max(0.),
                    (position.y - self.origin.y).max(0.),
                ],
                size: [self.size.x.max(1.), self.size.y.max(1.)],
                content_size,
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
    fn overlap_hit_order_matches_paint_and_alt_cycles_without_selecting_ancestors() {
        let mut parent = Node::new("parent", "canvas", serde_json::json!({}));
        parent.children = vec![
            Node::new("small", "farm", serde_json::json!({})),
            Node::new("front", "roshan", serde_json::json!({})),
        ];
        let rects = vec![
            (
                "small".into(),
                Rect::from_min_size(Pos2::ZERO, egui::vec2(80., 20.)),
            ),
            (
                "front".into(),
                Rect::from_min_size(Pos2::ZERO, egui::vec2(124., 22.)),
            ),
            (
                "parent".into(),
                Rect::from_min_size(Pos2::ZERO, egui::vec2(200., 100.)),
            ),
        ];
        let point = egui::pos2(10., 10.);
        let nodes = vec![parent];
        assert_eq!(hit(&nodes, &rects, point, None).unwrap().0, "front");
        assert_eq!(
            hit(&nodes, &rects, point, Some("front")).unwrap().0,
            "small"
        );
        assert_eq!(
            hit(&nodes, &rects, point, Some("small")).unwrap().0,
            "front"
        );
    }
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
