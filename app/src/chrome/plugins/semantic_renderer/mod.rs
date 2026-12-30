//! Native controls for validated host-owned semantic views.
mod accessibility;
mod components;
mod label;
mod controls;
mod images;
mod grid;
mod geometry;
mod drawing;
pub(in crate::chrome) mod passive;
mod interaction;
mod measurement;
mod pointer;
mod popover;
mod scroll;
mod reveal;
mod stacking;
mod transitions;
mod layout;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tooltip_tests;
#[cfg(test)]
mod scroll_focus_tests;
#[cfg(test)]
mod selection_tests;
pub(crate) use images::decode_image;

use super::{
    resolve_plugin_contribution_icon,
    shortcuts::{match_workbench_shortcut, PluginWorkbenchShortcut},
    Z_PLUGIN_POPOVER,
};
use crate::runtime::plugin_host_views::send_semantic;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::plugin_semantic::{Node, SemanticView};
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcCheckbox, NcSelectOption, NcSelectPopover, NcSwitch,
    UiTokens,
};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

type SendEvent = Rc<dyn Fn(Value, &mut App) -> Option<u64>>;
#[derive(Default)]
struct Geometry {
    reveal: reveal::Pending,
    clips: reveal::Clips,
    frame_pending: Cell<bool>,
    transitions: RefCell<transitions::Timeline>,
    bounds: Cell<Bounds<Pixels>>,
    previous: RefCell<measurement::Boxes>,
    anchors: RefCell<HashMap<String, Bounds<Pixels>>>,
}

impl Geometry {
    // Layout, anchors and transitions can all invalidate the same surface
    // before the platform presents a frame. Keep only one outstanding wakeup.
    fn request_frame(self: &Rc<Self>, window: &Window) {
        if self.frame_pending.replace(true) {
            return;
        }
        let view = window.current_view();
        let state = Rc::downgrade(self);
        window.on_next_frame(move |_, cx| {
            if let Some(state) = state.upgrade() {
                state.frame_pending.set(false);
                cx.notify(view);
            }
        });
    }
}

fn string<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn number(v: &Value, k: &str, default: f32) -> f32 {
    v[k].as_f64().map(|n| n as f32).unwrap_or(default)
}
fn listens(node: &Node, event: &str) -> bool {
    node.events.iter().any(|e| e == event)
}
fn handler(view: &str, id: &str, mount: std::rc::Weak<()>) -> SendEvent {
    let id = id.to_owned();
    let view = view.to_owned();
    Rc::new(move |mut event, cx| {
        event["nodeId"] = json!(id);
        send_semantic(&view, &mount, event, cx)
    })
}

pub fn render(
    id: &str,
    tree: &SemanticView,
    t: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mount = crate::runtime::plugin_host_views::mount(id, cx);
    let scope = format!("{id}:{:p}", mount.as_ptr());
    let state = window.use_keyed_state(
        SharedString::from(format!("semantic-anchors-{scope}")),
        cx,
        |_, _| Rc::new(Geometry::default()),
    );
    let geometry = state.read(cx).clone();
    let mut order = interaction::Order::default();
    order.reveal.pending = geometry.reveal.clone();
    let surface = Surface {
        id,
        scope: &scope,
        mount: &mount,
        tree,
        t,
        geometry: geometry.clone(),
        #[cfg(test)]
        checkbox_count: Default::default(),
        selectable_count: Cell::new(0),
        used: RefCell::default(),
        boxes: Default::default(),
        pointer: pointer::Tracking::default(),
        order,
    };
    geometry.transitions.borrow_mut().begin(cx.background_executor().now(), cx.reduce_motion());
    geometry.clips.prune(tree);
    let children = stacking::children(tree, tree.roots(), |id| surface.node(id, false, window, cx));
    geometry.reveal.borrow_mut().take();
    if geometry.transitions.borrow_mut().finish(tree) {
        geometry.request_frame(window);
    }
    let used = surface.used.into_inner();
    geometry
        .anchors
        .borrow_mut()
        .retain(|name, _| used.contains(name.as_str()));
    let key = SharedString::from(format!("plugin-{scope}"));
    let focus = window.use_keyed_state(
        SharedString::from(format!("plugin-focus-{scope}")),
        cx,
        |_, cx| cx.focus_handle(),
    );
    let send = handler(id, "root", mount.clone());
    surface.boxes.finish(&geometry, &send, window, cx);
    let viewport_id = id.to_owned();
    let fills_viewport = tree.roots().len() == 1
        && tree
            .node(&tree.roots()[0])
            .is_some_and(|root| root.props["layout"]["height"] == "100%");
    let mut order = surface.order;
    order.acknowledge(tree.acknowledged());
    let root_focus = focus.read(cx).clone();
    crate::runtime::plugin_host_views::track_workbench(id, root_focus.downgrade(), cx);
    order.set_root(root_focus);
    let root = div()
        .id(key)
        .track_focus(focus.read(cx))
        .relative()
        .when(surface.selectable_count.get() > 0, |el| {
            // The default window copy action trims the text. Keep whitespace
            // intact for snippets the user selected in this view.
            el.on_action(|_: &gpui_kit::base::input::Copy, w, cx| {
                let selected = gpui_kit::base::TextSelection::selected_text(w, cx);
                if selected.is_empty() {
                    cx.propagate();
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                }
            })
        })
        .child(canvas(move |bounds,window,cx| {
            crate::runtime::plugin_host_views::update_viewport(&viewport_id, &mount, bounds.size, cx);
            if geometry.bounds.replace(bounds) != bounds {geometry.request_frame(window);}
        }, |_,_,_,_|{}).absolute().inset_0().size_full())
        .flex()
        .flex_col()
        .flex_1()
        .size_full()
        .min_h_0()
        .min_w_0()
        .when(fills_viewport, |d| d.overflow_hidden())
        .when(!fills_viewport, |d| d.overflow_y_scroll())
        .bg(t.background)
        .text_color(t.foreground)
        .text_size(px(13.))
        .line_height(px(18.))
        .children(children)
        .on_key_down(move |e, _, cx| {
            let k = &e.keystroke;
            let m = &k.modifiers;
            if let Some(shortcut) =
                match_workbench_shortcut(&k.key, m.platform, m.control, m.alt, m.shift, false)
            {
                // The shell already routed these, or a host overlay owns them.
                use PluginWorkbenchShortcut::{ModK, ModS};
                if matches!(shortcut, ModK | ModS) {
                    return;
                }
                send(
                    json!({"type":"widget","widgetEvent":"workbenchShortcut","detail":{"shortcut":shortcut.as_str()}}),
                    cx,
                );
            }
        });
    order.attach(root, &scope, window, cx).into_any_element()
}

struct Surface<'a> {
    #[cfg(test)]
    checkbox_count: std::cell::Cell<usize>,
    selectable_count: Cell<u64>,
    id: &'a str,
    scope: &'a str,
    mount: &'a std::rc::Weak<()>,
    tree: &'a SemanticView,
    t: &'a UiTokens,
    geometry: Rc<Geometry>,
    used: RefCell<HashSet<String>>,
    boxes: measurement::Frame,
    pointer: pointer::Tracking,
    order: interaction::Order,
}

impl Surface<'_> {
    fn label(&self, n: &Node) -> String {
        if n.kind == "text" {
            return n.text.clone();
        }
        n.children
            .iter()
            .filter_map(|id| self.tree.node(id))
            .map(|child| {
                let label = self.label(child);
                if child.kind == "Badge" && !label.is_empty() {
                    format!(" {label}")
                } else {
                    label
                }
            })
            .collect()
    }

    fn has_element_children(&self, n: &Node) -> bool {
        n.children
            .iter()
            .any(|id| self.tree.node(id).is_some_and(|child| child.kind != "text"))
    }

    fn node(&self, id: &str, sharp: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some(node) = self.tree.node(id) else {
            return div().into_any_element();
        };
        let layout = &node.props["layout"];
        let watching = !self.order.reveal.found();
        let element = self.draw_node(node, id, sharp, window, cx);
        let mut measure = if watching { self.order.reveal.measure(node) } else { None };
        if measure.is_none() && matches!(node.kind.as_str(), "Box" | "Stack" | "Grid")
            && reveal::clipped(&node.props)
        {
            let target = if watching { self.order.reveal.target() } else { None };
            if target.is_some() || self.geometry.clips.offset(id) != Point::default() {
                measure = Some(reveal::hidden(self.geometry.clone(), node.id.clone(), target));
            }
        }
        geometry::translate(element, number(layout, "shiftX", 0.), number(layout, "shiftY", 0.), measure)
    }

    fn draw_node(&self, node: &Node, id: &str, sharp: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let painted = self.geometry.transitions.borrow_mut().frame(&node.id, &node.props);
        let p = painted.as_ref().unwrap_or(&node.props);
        let child_sharp = sharp || layout::is_explicit_zero_radius(p);
        let t = self.t;
        let key = SharedString::from(format!("plugin:{}:{id}", self.scope));
        // Only measure subscribed targets. Keep the box local to this frame;
        // a click carries the snapshot without a layout request or an id cache.
        let measured = (listens(node, "click") && p["disabled"] != true)
            .then(|| Rc::new(Cell::new(Bounds::<Pixels>::default())));
        let send = || -> SendEvent {
            let notify = handler(self.id, id, self.mount.clone());
            let Some(rect) = measured.clone() else { return notify };
            let viewport = self.geometry.clone();
            Rc::new(move |mut event, cx| {
                if event["type"] == "click" {
                    let bounds = rect.get();
                    let origin = viewport.bounds.get().origin;
                    event["targetLeft"] = json!((bounds.left() - origin.x).as_f32());
                    event["targetTop"] = json!((bounds.top() - origin.y).as_f32());
                    event["clientWidth"] = json!(bounds.size.width.as_f32());
                    event["clientHeight"] = json!(bounds.size.height.as_f32());
                }
                notify(event, cx)
            })
        };
        let ack = self.tree.acknowledged();
        let children = |w: &mut Window, c: &mut App| {
            let offset = self.geometry.clips.offset(&node.id);
            stacking::children(self.tree, &node.children, |id| {
                let child = self.node(id, child_sharp, w, c);
                if offset == Point::default() { child } else { geometry::offset(child, offset) }
            })
        };
        let _dialog = self.order.enter(node);
        // Keep the intrinsic minimum of text and plain buttons in flex rows.
        // A zero minimum lets a label overlap the badge beside it. Explicit
        // author minima (including zero) are applied by layout() below.
        let intrinsic = node.kind == "Text" && p["truncate"] != true
            || node.kind == "Button" && p["variant"] == "plain";
        let mut base = div().min_h_0().relative().when(!intrinsic, |d| d.min_w_0());
        if node.kind == "Card" {
            base = base.p(px(number(p, "padding", 12.)));
        }
        if p["layout"]["monospace"] == true {
            crate::assets::ensure_mono_fonts_registered(cx);
            base = base.font_family(crate::theme::MONO_FONT_FAMILY);
        } else if node.kind == "Input" && p["controlFont"] == true {
            base = base.font_family(layout::CONTROL_FONT);
        }
        let rounded = pointer::Rounded::new(node);
        if rounded.is_none() && p["layout"]["occlude"] == true {
            base = base.occlude();
        }
        let mut el = geometry::paint(layout::layout(base, p, t), &p["layout"]);
        #[cfg(test)]
        if node.children.is_empty() && p["layout"]["height"] == "100%" {
            if let Some(width) = p["layout"]["width"].as_str().filter(|w| w.ends_with('%')) {
                el = el.debug_selector(|| format!("plugin-fill-{width}"));
            }
        }
        el = self.pointer.bind(el, node, self.tree, &self.geometry, &key, send, window, cx);
        el = self.order.bind(el, node, &key, send, window, cx);
        if let Some(shape) = &rounded {
            el = self.order.rounded_focus(el, node, shape.clone());
        }
        // Only explicit titles may show. Reuse the element's identity and
        // hitbox so a hint never adds a wrapper, focus stop or plugin event.
        if let Some(title) = p["layout"]["tooltip"].as_str() {
            let hint = SharedString::from(title.to_owned());
            let target = el.interactivity();
            target.element_id = Some(key.clone().into());
            target.tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
            });
        }
        let anchor = p["anchorId"].as_str().map(str::to_owned);
        if let Some(name) = &anchor {
            self.used.borrow_mut().insert(name.clone());
        }
        #[cfg(test)]
        if node.kind == "Checkbox" {
            let index = self.checkbox_count.get();
            self.checkbox_count.set(index + 1);
            el = el.debug_selector(|| format!("plugin-checkbox-{index}"));
        }
        #[cfg(test)]
        if node.kind == "Textarea" {
            el = el.debug_selector(|| "plugin-textarea".into());
        }
        #[cfg(test)]
        if listens(node, "measure") {
            el = el.debug_selector(|| "plugin-measured".into());
        }
        if node.kind != "ScrollArea" && listens(node, "wheel") {
            el = measurement::wheel(el, self.geometry.clone(), send());
        }
        let requested = listens(node, "measure").then(|| self.boxes.track(id));
        if anchor.is_some() || measured.is_some() || requested.is_some() {
            let rect = measured.clone();
            let geometry = self.geometry.clone();
            el = el.child(
                canvas(
                    move |bounds, window, _| {
                        if let Some(slot) = &requested {
                            slot.set(Some(bounds));
                        }
                        if let Some(rect) = &rect {
                            rect.set(bounds);
                        }
                        if let Some(name) = &anchor {
                            let mut cache = geometry.anchors.borrow_mut();
                            if cache.insert(name.clone(), bounds) != Some(bounds) {
                                geometry.request_frame(window);
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            );
        }
        // Native controls carry their own names. Naming the outer box as
        // well would announce each field twice and change its identity.
        let layout = &p["layout"];
        let named = matches!(
            node.kind.as_str(),
            "Box" | "Stack" | "Grid" | "Text" | "Badge" | "Image" | "Divider"
        ) && accessibility::named(layout);
        let accessible_key = named.then(|| key.clone());
        let output = match node.kind.as_str() {
            "text" => return node.text.clone().into_any_element(),
            "Box" => el.flex().flex_col().children(children(window, cx)),
            "Stack" => layout::stack(el, p).children(children(window, cx)),
            "Grid" => {
                let gap = px(number(p, "gap", number(&p["layout"], "gap", 0.)));
                let row_gap = px(number(p, "rowGap", gap.as_f32()));
                if let Some(cols) = p["columns"].as_array() {
                    let mut rows = el.flex().flex_col().gap(row_gap);
                    for ids in node.children.chunks(cols.len()) {
                        let row = div().flex().gap(gap).children(ids.iter().zip(cols).map(
                            |(child, w)| {
                                div()
                                    .w(px(w.as_f64().unwrap_or_default() as f32))
                                    .flex_shrink_0()
                                    .child(self.node(child, child_sharp, window, cx))
                            },
                        ));
                        rows = rows.child(row);
                    }
                    rows
                } else if p["minColumnWidth"].is_number() {
                    let occupied = if p["collapseEmpty"] == true {
                        grid::occupied(node.children.iter().filter_map(|id| {
                            self.tree.node(id).map(|child| &child.props["layout"])
                        }))
                    } else {
                        node.children.len()
                    };
                    grid::responsive(el, p, key.clone(), gap, occupied, self.geometry.clone(), window, cx)
                        .children(children(window, cx))
                } else {
                    el.grid()
                        .grid_cols(number(p, "columns", 1.) as u16)
                        .gap_x(gap)
                        .gap_y(row_gap)
                        .children(children(window, cx))
                }
            }
            "ScrollArea" => {
                let watching = !self.order.reveal.found();
                let contents = children(window, cx);
                let destination = if watching { self.order.reveal.target() } else { None };
                return scroll::area(
                    el, key, p, listens(node, "scroll").then(send),
                    listens(node, "wheel").then(|| (self.geometry.clone(), send())),
                    contents, destination, window, cx,
                );
            }
            "Divider" => {
                let c = layout::hairline(t);
                if p["orientation"] == "vertical" {
                    el.w(px(1.)).h_full().flex_shrink_0().bg(c)
                } else {
                    el.h(px(1.)).w_full().flex_shrink_0().bg(c)
                }
            }
            "Text" => {
                if matches!(string(p, "variant"), "mono" | "code") {
                    crate::assets::ensure_mono_fonts_registered(cx);
                }
                if self.has_element_children(node) {
                    layout::text(el, p, t, child_sharp, None, window, cx)
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap(px(4.))
                        .children(children(window, cx))
                } else {
                    let label: SharedString = self.label(node).into();
                    let el = layout::text(el, p, t, child_sharp, Some(&label), window, cx);
                    if p["selectable"] == true && !label.is_empty() {
                        let order = self.selectable_count.get() + 1;
                        self.selectable_count.set(order);
                        // Respect any handle already bound by the keyboard order.
                        // Passive snippets only need focus for the copy shortcut.
                        el.when(p["layout"]["tabIndex"].is_null(), |el| {
                            let focus = window.use_keyed_state(
                                SharedString::from(format!("copy-{key}")), cx, |_, cx| cx.focus_handle(),
                            );
                            el.track_focus(focus.read(cx)).tab_stop(false)
                        })
                        .child(gpui_kit::base::SelectableText::new(key, label).document_order(order))
                    } else {
                        el.child(label::content(label, p, cx))
                    }
                }
            }
            "Badge" => {
                let rich = self
                    .has_element_children(node)
                    .then(|| children(window, cx));
                components::badge(el, p, t, child_sharp, self.label(node), rich)
            }
            "Card" => {
                return components::card(
                    el,
                    p,
                    t,
                    child_sharp,
                    key,
                    listens(node, "click"),
                    send(),
                    children(window, cx),
                );
            }
            "Button" => {
                let rich = self
                    .has_element_children(node)
                    .then(|| children(window, cx));
                return components::button(
                    el,
                    node,
                    key,
                    t,
                    child_sharp,
                    send(),
                    self.label(node),
                    rich,
                    rounded,
                );
            }
            "Input" | "Textarea" => controls::field(
                el,
                &self.order,
                node,
                key,
                send(),
                t,
                ack,
                child_sharp,
                window,
                cx,
            ),
            "Checkbox" | "Switch" => {
                let control = controls::toggle(&mut el, node, key, send(), t, ack, window, cx);
                el.child(control)
            }
            "Select" => {
                // Keep the complete face clickable. The trigger applies both
                // horizontal insets internally, around its label and arrow.
                let layout = &p["layout"];
                el.when(controls::styled_select(layout)
                    && (layout["pl"].is_number() || layout["pr"].is_number()), |d| d.px_0())
                    .child(controls::select(p, key, send(), t, child_sharp, window, cx))
            }
            "Tabs" => components::tabs(el, p, key, t, child_sharp, send()),
            "Collapsible" => components::collapsible(
                el,
                p,
                key,
                t,
                child_sharp,
                send(),
                if p["open"] == true {
                    children(window, cx)
                } else {
                    vec![]
                },
            ),
            "EmptyState" => components::empty_state(el, p, key, t, child_sharp, send()),
            "Table" => components::table(el, p, t, child_sharp),
            "Image" => el.child(images::image(self.id, key, p, window.scale_factor(), cx)),
            "Popover" => return self.popover(el, node, key, child_sharp, send(), children, window, cx),
            _ => return div().into_any_element(),
        };
        if let Some(key) = accessible_key {
            return accessibility::container(output, layout, key);
        }
        output.into_any_element()
    }
}
