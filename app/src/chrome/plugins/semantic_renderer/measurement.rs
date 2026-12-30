//! Refs only see their own view's coordinates. Don't keep nodes or event
//! handlers from previous frames alive while waiting for new measurements.
use super::*;

pub(super) type Boxes = HashMap<String, Bounds<Pixels>>;
type Slot = Rc<Cell<Option<Bounds<Pixels>>>>;

#[derive(Default)]
pub(super) struct Frame(RefCell<Vec<(String, Slot)>>);

impl Frame {
    pub(super) fn track(&self, id: &str) -> Slot {
        let slot = Slot::default();
        self.0.borrow_mut().push((id.to_owned(), slot.clone()));
        slot
    }

    fn collect(self, origin: Point<Pixels>, previous: &mut Boxes) -> Vec<Value> {
        let mut next = Boxes::new();
        let mut changed = Vec::new();
        for (id, slot) in self.0.into_inner() {
            let Some(mut bounds) = slot.get() else {
                continue;
            };
            bounds.origin -= origin;
            if previous.get(&id) != Some(&bounds) {
                changed.push(json!({
                    "nodeId":id, "left":bounds.left().as_f32(), "top":bounds.top().as_f32(),
                    "width":bounds.size.width.as_f32(), "height":bounds.size.height.as_f32(),
                }));
            }
            next.insert(id, bounds);
        }
        *previous = next;
        changed
    }

    pub(super) fn finish(
        self,
        geometry: &Rc<Geometry>,
        send: &SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.0.borrow().is_empty() {
            geometry.previous.borrow_mut().clear();
            return;
        }
        let owner = Rc::downgrade(geometry);
        let notify = send.clone();
        window.defer(cx, move |_, cx| {
            let Some(geometry) = owner.upgrade() else {
                return;
            };
            let boxes = self.collect(
                geometry.bounds.get().origin,
                &mut geometry.previous.borrow_mut(),
            );
            if !boxes.is_empty() {
                notify(json!({"type":"measure", "measurements":boxes}), cx);
            }
        });
    }
}

pub(super) fn wheel(el: Div, geometry: Rc<Geometry>, send: SendEvent) -> Div {
    el.on_scroll(move |event, _, cx| {
        let delta = event.delta.pixel_delta(px(16.));
        let at = event.position - geometry.bounds.get().origin;
        let m = event.modifiers;
        // GPUI reports content motion, DOM wheel deltas report scroll direction.
        if send(
            json!({
                "type":"wheel", "x":at.x.as_f32(), "y":at.y.as_f32(),
                "deltaX":-delta.x.as_f32(),"deltaY":-delta.y.as_f32(),"deltaMode":0,
                "ctrlKey":m.control,"altKey":m.alt,"metaKey":m.platform,"shiftKey":m.shift,
            }),
            cx,
        )
        .is_some()
        {
            cx.stop_propagation();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn batch_deduplicates_in_local_coordinates_and_forgets_removed_nodes() {
        let mut last = Boxes::default();
        for x in 0..100 {
            let offset = point(px(x as f32), px(20.));
            let frame = Frame::default();
            frame.track("a").set(Some(Bounds::new(
                offset + point(px(4.), px(-2.)),
                size(px(300.), px(200.)),
            )));
            frame.track("b").set(Some(Bounds::new(
                offset,
                size(px(100. + x as f32), px(60.)),
            )));
            let changes = frame.collect(offset, &mut last);
            if x == 0 {
                assert_eq!(
                    changes[0],
                    json!({"nodeId":"a","left":4.0,"top":-2.0,"width":300.0,"height":200.0})
                );
            } else {
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0]["nodeId"], "b");
            }
            assert_eq!(last.len(), 2);
        }
        assert!(Frame::default()
            .collect(Point::default(), &mut last)
            .is_empty());
        assert!(last.is_empty());
    }
}
