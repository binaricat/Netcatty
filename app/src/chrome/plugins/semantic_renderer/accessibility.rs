//! Attach metadata to the existing element. No keyboard routing, focus stops,
//! modal behavior, or accessible actions are selected by a plugin role.
use super::*;

fn role(name: &str) -> Option<Role> {
    Some(match name {
        "alert" => Role::Alert,
        "alertdialog" => Role::AlertDialog,
        "application" => Role::Application,
        "button" => Role::Button,
        "dialog" => Role::Dialog,
        "group" => Role::Group,
        "heading" => Role::Heading,
        "listbox" => Role::ListBox,
        "menu" => Role::Menu,
        "menuitem" => Role::MenuItem,
        "navigation" => Role::Navigation,
        "option" => Role::ListBoxOption,
        "region" => Role::Region,
        "status" => Role::Status,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        _ => return None,
    })
}

// Only an element with a role and an ID participates in the GPUI tree.
pub(super) fn describe(mut el: Stateful<Div>, layout: &Value, default: Role) -> Stateful<Div> {
    el = el.role(role(string(layout, "role")).unwrap_or(default));
    if let Some(name) = layout["ariaLabel"].as_str() {
        el = el.aria_label(name.to_owned());
    }
    if let Some(selected) = layout["ariaSelected"].as_bool() {
        el = el.aria_selected(selected);
    }
    if let Some(expanded) = layout["ariaExpanded"].as_bool() {
        el = el.aria_expanded(expanded);
    }
    if let Some(pressed) = layout["ariaPressed"].as_bool() {
        el = el.aria_toggled(pressed.into());
    } else if layout["ariaPressed"] == "mixed" {
        el = el.aria_toggled(Toggled::Mixed);
    }
    el
}

pub(super) fn named(layout: &Value) -> bool {
    layout["role"].is_string() || layout["ariaLabel"].is_string()
}

pub(super) fn container(el: Div, layout: &Value, key: SharedString) -> AnyElement {
    let el = describe(el.id(key), layout, Role::Group);
    if el.a11y_role() == Some(Role::Heading) {
        return accessible(el, None, Some(heading_level(layout)));
    }
    finish(el)
}

// HTML and ARIA use one-based levels. AccessKit starts at zero.
// An explicit role="heading" without a level uses ARIA's default of two.
fn heading_level(layout: &Value) -> usize {
    let level = layout["headingLevel"]
        .as_u64()
        .filter(|v| (1..=6).contains(v));
    (level.unwrap_or(2) - 1) as usize
}

pub(super) fn finish(el: Stateful<Div>) -> AnyElement {
    if el.a11y_role() == Some(Role::Status) {
        return accessible(el, None, None);
    }
    #[cfg(any(test, feature = "ui-tests"))]
    let el = el.test_support();
    el.into_any_element()
}

fn popup_type(props: &Value) -> Option<accesskit::HasPopup> {
    use accesskit::HasPopup;
    Some(match string(props, "ariaHasPopup") {
        "menu" => HasPopup::Menu,
        "listbox" => HasPopup::Listbox,
        "tree" => HasPopup::Tree,
        "grid" => HasPopup::Grid,
        "dialog" => HasPopup::Dialog,
        _ => return None,
    })
}

pub(super) fn button(el: Stateful<Div>, props: &Value) -> AnyElement {
    let Some(popup) = popup_type(props) else {
        return finish(el);
    };
    accessible(el, Some(popup), None)
}

fn accessible(
    inner: Stateful<Div>,
    popup: Option<accesskit::HasPopup>,
    level: Option<usize>,
) -> AnyElement {
    let element = AccessibleElement {
        inner,
        popup,
        level,
    };
    #[cfg(test)]
    let element = element.test_support();
    element.into_any_element()
}

// Div has no setters for AccessKit's HasPopup, Level and Live. Delegate the original element
// directly so the accessibility node, focus path and hitbox all keep one ID.
struct AccessibleElement {
    inner: Stateful<Div>,
    popup: Option<accesskit::HasPopup>,
    level: Option<usize>,
}

#[cfg(test)]
impl InteractiveElement for AccessibleElement {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

impl Element for AccessibleElement {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.inner.write_a11y_info(node);
        if let Some(level) = self.level {
            node.set_level(level);
        }
        if let Some(popup) = self.popup {
            node.set_has_popup(popup);
        }
        // Status changes are non-interrupting. Keep the existing element ID
        // so an unchanged label is not re-announced on every frame.
        if node.role() == Role::Status {
            node.set_live(accesskit::Live::Polite);
            node.set_live_atomic();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        state: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        Element::a11y_synthetic_children(&mut self.inner, state, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, w, cx)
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
        self.inner.prepaint(id, inspector, bounds, state, w, cx)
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
        self.inner.paint(id, inspector, bounds, state, paint, w, cx);
    }
}

#[cfg(test)]
mod tests;
