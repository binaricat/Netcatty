// Netcatty: expose native image hits without searching serialized Markdown.
use super::*;
use crate::inline::InlineAtom;
use gpui_kit::base::text::editor_host::ImageNode;

impl BlockEditorState {
    /// Resolve the selected image from the current leaf, including after
    /// scrolling or reflow. A mouse-down coordinate can go stale mid-drag.
    pub fn selected_image(&self) -> Option<(BlockSelection, Bounds<Pixels>, &ImageNode)> {
        let BlockSelection::Text { anchor, head } = self.selection() else {
            return None;
        };
        if self.is_readonly()
            || anchor.block != head.block
            || anchor.offset.abs_diff(head.offset) != '\u{fffc}'.len_utf8()
        {
            return None;
        }
        let offset = anchor.offset.min(head.offset);
        // The editor host places the leading caret on the left edge of
        // the atom. Step inside to avoid picking an adjacent image.
        let at = self.frame.borrow().leaf(anchor.block)?.caret_point(offset)
            + gpui::point(gpui::px(0.1), gpui::px(0.1));
        let (hit, bounds, image) = self.image_at(at)?;
        let BlockSelection::Text { anchor: start, .. } = hit else {
            return None;
        };
        (start.block == anchor.block && start.offset == offset)
            .then(|| (self.selection().clone(), bounds, image))
    }

    /// The exact atom and painted bounds under a pointer, in window coordinates.
    /// Distinct occurrences of the same URL have distinct byte ranges.
    pub fn image_at(
        &self,
        at: Point<Pixels>,
    ) -> Option<(BlockSelection, Bounds<Pixels>, &ImageNode)> {
        if self.image_policy == crate::ImagePolicy::Placeholder {
            return None;
        }
        let frame = self.frame.borrow();
        let block = frame.hit_test(at)?.block;
        let leaf = frame.leaf(block)?;
        let range = leaf.atom_at(at)?;
        let (_, atom) = self
            .model
            .doc
            .inline(block)?
            .atoms()
            .iter()
            .find(|(start, _)| *start == range.start)?;
        let image = match atom {
            InlineAtom::Image(image) => image,
            InlineAtom::Custom(node) => node.data::<ImageNode>()?,
        };
        // Locate all four edges inside the measured leaf. Caret bounds
        // alone are ambiguous when the following run wraps to another line.
        let bounds = leaf.bounds();
        let edge = |mut inside: Pixels, mut outside: Pixels, vertical: bool| {
            for _ in 0..18 {
                if (outside - inside).abs() < gpui::px(0.01) {
                    break;
                }
                let mid = (inside + outside) / 2.;
                let pt = if vertical {
                    gpui::point(at.x, mid)
                } else {
                    gpui::point(mid, at.y)
                };
                if leaf.atom_at(pt).as_ref() == Some(&range) {
                    inside = mid;
                } else {
                    outside = mid;
                }
            }
            inside
        };
        let rect = Bounds::from_corners(
            gpui::point(
                edge(at.x, bounds.left(), false),
                edge(at.y, bounds.top(), true),
            ),
            gpui::point(
                edge(at.x, bounds.right(), false),
                edge(at.y, bounds.bottom(), true),
            ),
        );
        let selection = BlockSelection::Text {
            anchor: BlockPosition::new(block, range.start),
            head: BlockPosition::new(block, range.end),
        };
        Some((selection, rect, image))
    }
}
