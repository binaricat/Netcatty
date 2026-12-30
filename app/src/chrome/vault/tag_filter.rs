use super::*;
use std::rc::Rc;

type TagDispatch = Rc<dyn Fn(VaultAction, &mut Window, &mut App)>;

/// Official `TagFilterDropdown` scrollable list max-height (`max-h-[240px]`, `shell-417`).
pub(crate) const TAG_FILTER_LIST_MAX_HEIGHT_PX: f32 = 240.0;

/// TagFilterDropdown uses JavaScript trim() for empty searches and saved names.
pub(crate) fn trim_tag_input(value: &str) -> &str {
    value.trim_matches(|ch: char| ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}'))
}

pub struct TagFields {
    pub search: Entity<InputState>,
    pub _search_events: Subscription,
    pub edit: Option<(String, Entity<InputState>)>,
    pub edit_events: Option<Subscription>,
}

enum TagFilterRow {
    Edit {
        input: Entity<InputState>,
    },
    Option {
        tag: String,
        active: bool,
    },
}

#[derive(IntoElement)]
struct TagFilterVirtualList {
    rows: Rc<Vec<TagFilterRow>>,
    foreground: Hsla,
    muted_foreground: Hsla,
    primary: Hsla,
    secondary: Hsla,
    muted: Hsla,
    destructive: Hsla,
    dispatch: TagDispatch,
}

impl RenderOnce for TagFilterVirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window
            .use_keyed_state("vault-tag-results-scroll", cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        let rows = self.rows;
        let count = rows.len();
        let foreground = self.foreground;
        let muted_foreground = self.muted_foreground;
        let primary = self.primary;
        let secondary = self.secondary;
        let muted = self.muted;
        let destructive = self.destructive;
        let dispatch = self.dispatch;

        div()
            .id("vault-tag-results")
            .w_full()
            .max_h(px(TAG_FILTER_LIST_MAX_HEIGHT_PX))
            .overflow_hidden()
            .child(
                uniform_list("vault-tag-results-virtual", count, move |range, _, _| {
                    range
                        .map(|ix| {
                            let item = match &rows[ix] {
                                TagFilterRow::Edit { input } => {
                                    let cancel = dispatch.clone();
                                    let on_escape = dispatch.clone();
                                    div()
                                        .h(px(32.))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .px(px(8.))
                                        .capture_key_down(move |e: &KeyDownEvent, w, cx| {
                                            if e.keystroke.key == "escape" {
                                                cx.stop_propagation();
                                                on_escape(VaultAction::CancelTagEdit, w, cx);
                                            }
                                        })
                                        .child(
                                            div()
                                                .id("vault-tag-edit-input")
                                                .debug_selector(|| "vault-tag-edit-input".into())
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(input).h(px(28.))),
                                        )
                                        .child(
                                            div()
                                                .id("vault-tag-edit-cancel")
                                                .debug_selector(|| "vault-tag-edit-cancel".into())
                                                .size(px(28.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                                    w.prevent_default();
                                                    cx.stop_propagation();
                                                    cancel(VaultAction::CancelTagEdit, w, cx);
                                                })
                                                .child(Icon::new(IconName::X).size(px(12.))),
                                        )
                                        .into_any_element()
                                }
                                TagFilterRow::Option { tag, active } => {
                                    let active = *active;
                                    let selector = SharedString::from(format!("vault-tag-opt-{tag}"));
                                    let debug = selector.clone();
                                    let group = selector.clone();
                                    let name = tag.clone();
                                    let toggle = dispatch.clone();
                                    let mut row = div()
                                        .id(selector)
                                        .debug_selector(move || debug.to_string())
                                        .group(group.clone())
                                        .h(px(32.))
                                        .flex_shrink_0()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .px(px(8.))
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .text_size(px(14.))
                                        .text_color(foreground)
                                        .when(active, |el| el.bg(secondary))
                                        .when(!active, |el| el.hover(move |s| s.bg(muted.alpha(0.6))))
                                        .on_click(move |_, w, cx| {
                                            toggle(VaultAction::ToggleTagFilter(name.clone()), w, cx)
                                        })
                                        .child(
                                            div()
                                                .size(px(12.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .border_1()
                                                .border_color(if active {
                                                    primary
                                                } else {
                                                    muted_foreground
                                                })
                                                .when(active, |el| el.bg(primary)),
                                        )
                                        .child(div().flex_1().min_w_0().truncate().child(tag.clone()))
                                        .when(active, |el| {
                                            el.child(
                                                Icon::new(IconName::Check)
                                                    .size(px(12.))
                                                    .text_color(primary),
                                            )
                                        });
                                    for (prefix, icon, action) in [
                                        ("edit", IconName::Pencil, VaultAction::EditTag(tag.clone())),
                                        (
                                            "delete",
                                            IconName::Trash,
                                            VaultAction::DeleteTag(tag.clone()),
                                        ),
                                    ] {
                                        let cb = dispatch.clone();
                                        let id = SharedString::from(format!("vault-tag-{prefix}-{tag}"));
                                        let debug = id.clone();
                                        row = row.child(
                                            div()
                                                .id(id)
                                                .debug_selector(move || debug.to_string())
                                                .size(px(24.))
                                                .flex_shrink_0()
                                                .rounded(px(4.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .opacity(0.)
                                                .group_hover(group.clone(), |style| style.opacity(1.))
                                                .when(prefix == "delete", |el| el.text_color(destructive))
                                                .hover(move |style| style.bg(muted))
                                                .on_click(move |_, w, cx| {
                                                    cx.stop_propagation();
                                                    cb(action.clone(), w, cx);
                                                })
                                                .child(Icon::new(icon).size(px(12.))),
                                        );
                                    }
                                    row.into_any_element()
                                }
                            };
                            div()
                                .w_full()
                                .pb(px(2.))
                                .child(item)
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                })
                .track_scroll(&scroll)
                .with_sizing_behavior(ListSizingBehavior::Infer)
                .w_full()
                .max_h(px(TAG_FILTER_LIST_MAX_HEIGHT_PX)),
            )
    }
}

pub(super) fn render<V: 'static>(
    props: &VaultRenderProps<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let t = props.tokens;
    let message = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .text_center()
            .px(px(12.))
            .py(px(8.))
            .text_size(px(14.))
            .text_color(t.muted_foreground)
            .child(label)
    };
    if props.all_tags.is_empty() {
        return div()
            .py(px(8.))
            .child(message("vault-tags-empty", "No tags available"))
            .into_any_element();
    }
    let Some(fields) = props.tag_fields else {
        return div().into_any_element();
    };
    let query = fields.search.read(cx).value().to_lowercase();
    let show_all = trim_tag_input(&query).is_empty();
    let matches: Vec<TagFilterRow> = props
        .all_tags
        .iter()
        .filter(|tag| show_all || tag.to_lowercase().contains(&query))
        .map(|tag| {
            if let Some((_, edit)) = fields.edit.as_ref().filter(|(old, _)| old == tag) {
                TagFilterRow::Edit {
                    input: edit.clone(),
                }
            } else {
                TagFilterRow::Option {
                    tag: tag.clone(),
                    active: props.selected_tags.contains(tag),
                }
            }
        })
        .collect();
    let clear = on_action.clone();
    let weak = cx.entity().downgrade();
    let dispatch: TagDispatch = Rc::new(move |action, w, cx| {
        if let Some(view) = weak.upgrade() {
            let cb = on_action.clone();
            view.update(cx, |s, cx| cb(s, action, w, cx));
        }
    });
    let rows = if matches.is_empty() {
        div()
            .id("vault-tag-results")
            .max_h(px(TAG_FILTER_LIST_MAX_HEIGHT_PX))
            .child(message("vault-tags-no-matches", "No matching tags"))
            .into_any_element()
    } else {
        TagFilterVirtualList {
            rows: Rc::new(matches),
            foreground: t.foreground,
            muted_foreground: t.muted_foreground,
            primary: t.primary,
            secondary: t.secondary,
            muted: t.muted,
            destructive: t.destructive,
            dispatch,
        }
        .into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div().px(px(8.)).py(px(6.)).child(
                div()
                    .id("vault-tags-search")
                    .debug_selector(|| "vault-tags-search".into())
                    .child(
                        Input::new(&fields.search)
                            .h(px(32.))
                            .prefix(Icon::new(IconName::Search).size(px(14.))),
                    ),
            ),
        )
        .when(!props.selected_tags.is_empty(), |el| {
            el.child(
                div()
                    .id("vault-tag-filter-clear")
                    .debug_selector(|| "vault-tag-filter-clear".into())
                    .h(px(32.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(14.))
                    .text_color(t.muted_foreground)
                    .hover(|style| style.bg(t.muted))
                    .on_click(
                        cx.listener(move |s, _, w, cx| {
                            clear(s, VaultAction::ClearTagFilters, w, cx)
                        }),
                    )
                    .child("Clear selection"),
            )
        })
        .child(div().h(px(1.)).my(px(4.)).bg(t.border))
        .child(rows)
        .into_any_element()
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn tag_filter_dropdown_max_height_and_js_trim_match_electron() {
    assert_eq!(TAG_FILTER_LIST_MAX_HEIGHT_PX, 240.0);
    assert_eq!(trim_tag_input(" \u{feff} prod \t "), "prod");
    assert_eq!(trim_tag_input("\u{85}tag\u{85}"), "\u{85}tag\u{85}");
}
