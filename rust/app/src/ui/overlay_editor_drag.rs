//! Tree reparenting remains available alongside free canvas placement.
use super::{Node, composer, doc};
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    Into(Option<String>),
    Beside { target: String, after: bool },
}
pub(super) fn tree_target(
    nodes: &[Node],
    source: &str,
    target: &Node,
    after: bool,
    inside: bool,
) -> Option<Placement> {
    let subtree = doc::find(nodes, source)?;
    if subtree.find(&target.id).is_some() {
        return None;
    }
    if inside && composer::plugin(&target.plugin).is_some_and(|p| p.container()) {
        Some(Placement::Into(Some(target.id.clone())))
    } else {
        Some(Placement::Beside {
            target: target.id.clone(),
            after,
        })
    }
}
