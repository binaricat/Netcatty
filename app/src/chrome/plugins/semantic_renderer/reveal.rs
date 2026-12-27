//! Follow Tab once, from the focused element out through its scroll parents.
//! Only the destination and its ancestors are measured, on that frame only.
use super::*;
use std::sync::Arc;

pub(super) type Pending = Rc<RefCell<Option<WeakFocusHandle>>>;
#[derive(Clone)]
pub(super) struct Target {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    id: Arc<str>,
    editable: bool,
}
pub(super) type AfterLayout = Box<dyn FnOnce(Bounds<Pixels>, &mut Window)>;

#[derive(Default)]
pub(super) struct Request {
    pub pending: Pending,
    destination: RefCell<Option<Target>>,
}

impl Request {
    pub fn observe(&self, node: &Node, focus: &FocusHandle, w: &Window) {
        if focus.is_focused(w)
            && self
                .pending
                .borrow_mut()
                .take()
                .and_then(|weak| weak.upgrade())
                .as_ref()
                == Some(focus)
        {
            self.destination.replace(Some(Target {
                id: node.id.clone(),
                editable: matches!(node.kind.as_str(), "Input" | "Textarea"),
                bounds: Default::default(),
            }));
        }
    }

    pub fn found(&self) -> bool {
        self.destination.borrow().is_some()
    }

    pub fn target(&self) -> Option<Target> {
        self.destination.borrow().clone()
    }

    pub fn measure(&self, node: &Node) -> Option<AfterLayout> {
        let target = self.target().filter(|target| target.id == node.id)?;
        Some(Box::new(move |bounds, _| target.bounds.set(Some(bounds))))
    }
}

fn shift(near: Pixels, far: Pixels, start: Pixels, end: Pixels) -> Pixels {
    if near < start && far > end {
        px(0.)
    } else if near < start {
        (start - near).min((end - far).max(px(0.)))
    } else if far > end {
        (end - far).max(start - near)
    } else {
        px(0.)
    }
}

fn adjustment(b: Bounds<Pixels>, view: Bounds<Pixels>) -> Point<Pixels> {
    point(
        shift(b.left(), b.right(), view.left(), view.right()),
        shift(b.top(), b.bottom(), view.top(), view.bottom()),
    )
}

pub(super) fn viewport(target: Target, handle: ScrollHandle, x: bool, y: bool) -> AfterLayout {
    Box::new(move |_, window| {
        let Some(mut bounds) = target.bounds.get() else {
            return;
        };
        let delta = adjustment(bounds, handle.bounds());
        let offset = handle.offset();
        let limit = handle.max_offset();
        let next = point(
            if x {
                (offset.x + delta.x).clamp(-limit.x, px(0.))
            } else {
                offset.x
            },
            if y {
                (offset.y + delta.y).clamp(-limit.y, px(0.))
            } else {
                offset.y
            },
        );
        if next != offset {
            handle.set_offset(next);
            bounds.origin += next - offset;
            target.bounds.set(Some(bounds));
            window.refresh();
        }
    })
}

// Unlike ScrollArea, overflow:hidden clips descendants without exposing a
// wheel target or scrollbars. A grandchild may extend beyond a child whose
// own box fits, so a ScrollHandle's direct-child extent is insufficient.
#[derive(Default)]
pub(super) struct Clips(RefCell<HashMap<Arc<str>, Position>>);

struct Position {
    offset: Point<Pixels>,
    size: Size<Pixels>,
    destination: Arc<str>,
}

impl Clips {
    pub fn prune(&self, tree: &SemanticView) {
        self.0.borrow_mut().retain(|id, position| {
            tree.node(id).is_some_and(|node| clipped(&node.props))
                && tree.node(&position.destination).is_some()
        });
    }

    pub fn offset(&self, id: &str) -> Point<Pixels> {
        self.0
            .borrow()
            .get(id)
            .map(|v| v.offset)
            .unwrap_or_default()
    }
}

pub fn clipped(p: &Value) -> bool {
    (p["layout"]["clip"] == true && p["layout"]["focusScroll"] == true) || p["overflow"] == "hidden"
}

pub(super) fn hidden(geometry: Rc<Geometry>, id: Arc<str>, target: Option<Target>) -> AfterLayout {
    Box::new(move |view, w| {
        let mut offsets = geometry.clips.0.borrow_mut();
        let (old, size) = offsets
            .get(&id)
            .map(|v| (v.offset, v.size))
            .unwrap_or((Point::default(), view.size));
        let mut next = if size == view.size {
            old
        } else {
            Point::default()
        };
        if let Some(target) = &target {
            if let Some(mut bounds) = target.bounds.get() {
                let mut delta = adjustment(bounds, view);
                // Keep a partially visible button stable while its centre
                // is reachable. Text fields need both edges for the caret.
                if !target.editable
                    && bounds.center().x >= view.left()
                    && bounds.center().x < view.right()
                {
                    delta.x = px(0.);
                } else if bounds.right() <= view.left() {
                    // When reversing past an entire viewport, include the
                    // leading gutter instead of leaving the first item flush.
                    delta.x = view.center().x - bounds.center().x;
                }
                next = (old + delta).min(&Point::default());
                bounds.origin += next - old;
                target.bounds.set(Some(bounds));
            }
        }
        if next != old {
            if next == Point::default() {
                offsets.remove(&id);
            } else if let Some(target) = target {
                offsets.insert(
                    id,
                    Position {
                        offset: next,
                        size: view.size,
                        destination: target.id,
                    },
                );
            }
            geometry.request_frame(w);
        }
    })
}
