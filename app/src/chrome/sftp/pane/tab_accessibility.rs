//! GPUI Div has no HasPopup or Disabled setters. Attach the two properties
//! to the actual interactive node, keeping a single focus stop and hit area.
use super::*;

pub(super) enum TabControl {
    Trigger(Stateful<Div>),
    DisabledItem(Stateful<Div>),
}

impl std::ops::Deref for TabControl {
    type Target = Stateful<Div>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Trigger(element) | Self::DisabledItem(element) => element,
        }
    }
}

impl std::ops::DerefMut for TabControl {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Trigger(element) | Self::DisabledItem(element) => element,
        }
    }
}

impl Element for TabControl {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&**self)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        (**self).source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        (**self).a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        (**self).write_a11y_info(node);
        match self {
            Self::Trigger(_) => node.set_has_popup(accesskit::HasPopup::Menu),
            Self::DisabledItem(_) => node.set_disabled(),
        }
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (**self).request_layout(id, inspector, w, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        w: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        (**self).prepaint(id, inspector, bounds, state, w, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        paint: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        (**self).paint(id, inspector, bounds, state, paint, w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn sftp_tab_accessibility_exposes_menu_trigger_and_unavailable_copy() {
        let tab = TabControl::Trigger(
            div()
                .id("tab")
                .role(Role::Tab)
                .aria_label("lab")
                .aria_selected(true),
        );
        let mut node = accesskit::Node::new(tab.a11y_role().unwrap());
        tab.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some("lab"));
        assert_eq!(node.is_selected(), Some(true));
        assert_eq!(node.has_popup(), Some(accesskit::HasPopup::Menu));
        let item = TabControl::DisabledItem(div().id("copy").role(Role::MenuItem));
        let mut node = accesskit::Node::new(item.a11y_role().unwrap());
        item.write_a11y_info(&mut node);
        assert!(node.is_disabled());
    }
}
