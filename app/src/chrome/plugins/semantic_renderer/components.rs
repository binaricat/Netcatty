//! Polished visual primitives for GPUI host-drawn semantic views.
//! Matches Electron Netcatty Native Calm design system across dark & light themes.

use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;

pub(super) fn card(
    mut el: Div,
    p: &Value,
    t: &UiTokens,
    sharp: bool,
    key: SharedString,
    clickable: bool,
    send: SendEvent,
    children: Vec<AnyElement>,
) -> AnyElement {
    let tone = string(p, "tone");
    let selected = p["selected"] == true;
    let interactive = p["interactive"] == true || clickable;
    let has_explicit_surface = !p["surface"].is_null() || !p["layout"]["surface"].is_null();
    let has_explicit_border = !p["border"].is_null() || !p["layout"]["border"].is_null();
    let has_explicit_radius = layout::resolve_radius(p).is_some();

    let (tone_bg, tone_border) = match tone {
        "danger" => (
            Some(Hsla::from(rgb(0xef4444)).alpha(if t.is_dark { 0.08 } else { 0.05 })),
            Some(Hsla::from(rgb(0xef4444)).alpha(if t.is_dark { 0.34 } else { 0.28 })),
        ),
        "warning" => (
            Some(Hsla::from(rgb(0xf59e0b)).alpha(if t.is_dark { 0.07 } else { 0.05 })),
            Some(Hsla::from(rgb(0xf59e0b)).alpha(if t.is_dark { 0.32 } else { 0.28 })),
        ),
        "success" => (
            Some(Hsla::from(rgb(0x10b981)).alpha(if t.is_dark { 0.07 } else { 0.05 })),
            Some(Hsla::from(rgb(0x10b981)).alpha(if t.is_dark { 0.30 } else { 0.25 })),
        ),
        "primary" => (
            Some(t.primary.alpha(if t.is_dark { 0.08 } else { 0.05 })),
            Some(t.primary.alpha(0.32)),
        ),
        "muted" => (Some(layout::subtle_surface(t)), None),
        _ => (None, None),
    };

    if !has_explicit_surface {
        el = el.bg(t.card);
        if let Some(tint) = tone_bg {
            el = el.bg(t.card.blend(tint));
        }
    }
    if !has_explicit_radius {
        el = el.rounded(px(if sharp { 0. } else { 6. }));
    }
    if !has_explicit_border {
        el = el
            .border_1()
            .border_color(tone_border.unwrap_or_else(|| layout::hairline(t)));
    } else if let Some(bc) = tone_border {
        if p["layout"]["border"] != "none" {
            el = el.border_color(bc);
        }
    }
    if selected {
        el = el.border_1().border_color(t.primary.alpha(0.85)).bg(t
            .card
            .blend(t.primary.alpha(if t.is_dark { 0.12 } else { 0.07 })));
    }

    let card = el.flex().flex_col().children(children);
    if interactive {
        let hover_bg = t
            .card
            .blend(t.muted.alpha(if t.is_dark { 0.36 } else { 0.45 }));
        let hover_border = if selected {
            t.primary
        } else {
            layout::hairline_strong(t)
        };
        let mut clickable_card = card
            .id(key)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).border_color(hover_border));
        if accessibility::named(&p["layout"]) {
            clickable_card = accessibility::describe(clickable_card, &p["layout"], Role::Group);
        }
        if clickable {
            clickable_card = clickable_card.on_click(move |_, _, cx| {
                send(json!({"type":"click"}), cx);
            });
        }
        clickable_card.into_any_element()
    } else if accessibility::named(&p["layout"]) {
        accessibility::container(card, &p["layout"], key)
    } else {
        card.into_any_element()
    }
}

pub(super) fn badge(
    el: Div,
    p: &Value,
    t: &UiTokens,
    sharp: bool,
    text_fallback: String,
    rich_children: Option<Vec<AnyElement>>,
) -> Div {
    let variant = string(p, "variant");
    let tone = string(p, "tone");
    let size = string(p, "size");

    let (px_pad, py_pad, font_sz, line_h, default_radius) = match size {
        "xs" => (5.0, 1.0, 10.5, 14.0, 3.5),
        "md" => (8.0, 2.5, 12.0, 16.0, 5.0),
        _ => (6.5, 1.5, 11.0, 15.0, 4.0),
    };
    let radius = layout::effective_radius(p, sharp, default_radius);

    let (bg, fg, border): (Hsla, Hsla, Option<Hsla>) = match variant {
        "solid" => match tone {
            "danger" => (t.destructive, t.destructive_foreground, None),
            "success" => (rgb(0x10b981).into(), rgb(0xffffff).into(), None),
            "warning" => (rgb(0xf59e0b).into(), rgb(0x111827).into(), None),
            "muted" => (t.secondary, t.secondary_foreground, None),
            _ => (t.primary, primary_on_bg(t), None),
        },
        "outline" => {
            let c = if tone.is_empty() || tone == "default" {
                t.foreground
            } else {
                layout::tone_fg(tone, t)
            };
            let bc = if tone.is_empty() || tone == "default" || tone == "muted" {
                layout::hairline_strong(t)
            } else {
                c.alpha(0.45)
            };
            (Hsla::transparent_black(), c, Some(bc))
        }
        _ => match tone {
            "danger" => {
                let c = layout::tone_fg("danger", t);
                let fill: Hsla = rgb(0xef4444).into();
                (
                    fill.alpha(if t.is_dark { 0.16 } else { 0.11 }),
                    c,
                    Some(fill.alpha(0.24)),
                )
            }
            "warning" => {
                let c = layout::tone_fg("warning", t);
                let fill: Hsla = rgb(0xf59e0b).into();
                (
                    fill.alpha(if t.is_dark { 0.16 } else { 0.12 }),
                    c,
                    Some(fill.alpha(0.24)),
                )
            }
            "success" => {
                let c = layout::tone_fg("success", t);
                let fill: Hsla = rgb(0x10b981).into();
                (
                    fill.alpha(if t.is_dark { 0.16 } else { 0.11 }),
                    c,
                    Some(fill.alpha(0.24)),
                )
            }
            "primary" => (
                t.primary.alpha(if t.is_dark { 0.16 } else { 0.11 }),
                t.primary,
                Some(t.primary.alpha(0.24)),
            ),
            "muted" => (
                t.muted.alpha(if t.is_dark { 0.62 } else { 0.72 }),
                t.muted_foreground,
                None,
            ),
            _ => (
                t.muted.alpha(if t.is_dark { 0.62 } else { 0.72 }),
                t.foreground,
                None,
            ),
        },
    };

    let pill = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .px(px(px_pad))
        .py(px(py_pad))
        .rounded(px(radius))
        .bg(bg)
        .text_color(fg)
        .text_size(px(font_sz))
        .line_height(px(line_h))
        .font_weight(FontWeight::MEDIUM)
        .font_features(netcatty_ui::tokens::tabular_numbers())
        .whitespace_nowrap()
        .when_some(border, |d, bc| d.border_1().border_color(bc));

    let pill = if let Some(children) = rich_children {
        pill.children(children)
    } else {
        pill.child(text_fallback)
    };

    el.flex_shrink_0().child(pill)
}

pub(super) fn primary_on_bg(t: &UiTokens) -> Hsla {
    // Saturated light-mode accents (e.g. Snow #0088ff, l=0.50) look crisper with
    // white foreground text, matching Electron's `--primary-foreground: 0 0% 100%`.
    if !t.is_dark && t.primary.l <= 0.56 {
        Hsla::from(rgb(0xffffff))
    } else {
        t.primary_foreground
    }
}

pub(super) fn button(
    el: Div,
    node: &Node,
    key: SharedString,
    t: &UiTokens,
    sharp: bool,
    send: SendEvent,
    label: String,
    rich_children: Option<Vec<AnyElement>>,
    rounded: Option<pointer::Rounded>,
) -> AnyElement {
    let p = node.props.as_ref();
    let variant = string(p, "variant");
    let size = string(p, "size");
    let active = p["active"] == true;
    let disabled = p["disabled"] == true || p["loading"] == true;
    let loading = p["loading"] == true;
    let has_flex = !p["layout"]["flex"].is_null() || !p["layout"]["flexGrow"].is_null();
    let full_width = p["layout"]["width"] == "100%" || has_flex;
    let has_rich = rich_children.is_some();

    let (h, px_pad, font_sz, icon_sz, default_radius) = match size {
        "xs" => (24.0, 7.5, 11.5, 12.0, 4.5),
        "sm" => (28.0, 10.0, 12.0, 13.0, 5.0),
        _ => (32.0, 12.0, 12.5, 14.0, 6.0),
    };
    let radius = layout::effective_radius(p, sharp, default_radius);

    let is_primary = variant.is_empty() || variant == "primary";
    let primary_fg = primary_on_bg(t);
    let (bg, hover_bg, fg, hover_fg, border) = if active && !is_primary && variant != "destructive"
    {
        (
            t.primary.alpha(if t.is_dark { 0.16 } else { 0.12 }),
            t.primary.alpha(if t.is_dark { 0.22 } else { 0.17 }),
            t.primary,
            t.primary,
            if variant == "ghost" {
                None
            } else {
                Some(t.primary.alpha(0.24))
            },
        )
    } else {
        match variant {
            "secondary" => (
                t.muted.alpha(if t.is_dark { 0.48 } else { 0.58 }),
                t.muted.alpha(if t.is_dark { 0.78 } else { 0.85 }),
                t.foreground,
                t.foreground,
                Some(layout::hairline(t)),
            ),
            "destructive" => (
                Hsla::from(rgb(0xef4444)).alpha(if t.is_dark { 0.15 } else { 0.10 }),
                Hsla::from(rgb(0xef4444)).alpha(if t.is_dark { 0.24 } else { 0.18 }),
                layout::tone_fg("danger", t),
                layout::tone_fg("danger", t),
                Some(Hsla::from(rgb(0xef4444)).alpha(0.28)),
            ),
            "outline" => (
                Hsla::transparent_black(),
                t.muted.alpha(if t.is_dark { 0.45 } else { 0.55 }),
                t.foreground,
                t.foreground,
                Some(layout::hairline_strong(t)),
            ),
            "ghost" => (
                Hsla::transparent_black(),
                t.muted.alpha(if t.is_dark { 0.50 } else { 0.62 }),
                t.muted_foreground,
                t.foreground,
                None,
            ),
            _ => (
                // primary (and default when variant is omitted)
                t.primary,
                t.primary.alpha(0.88),
                primary_fg,
                primary_fg,
                None,
            ),
        }
    };

    let accessible = p["title"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| label.clone());

    // Let the source stylesheet size the actual hit region, including its padding.
    if variant == "plain" {
        let mut btn = accessibility::describe(
            el.id(key)
                .debug_selector(|| format!("plugin-button-{accessible}"))
                .aria_label(accessible),
            &p["layout"],
            Role::Button,
        )
        .flex()
        .flex_col();
        if let Some(children) = rich_children {
            btn = btn.children(children);
        } else {
            btn = btn.child(label);
        }
        if !disabled && listens(node, "click") {
            // Plain buttons may also be draggable or use a custom cursor.
            if p["layout"]["cursor"].is_null() {
                btn = btn.cursor_pointer();
            }
            let shape = rounded.clone();
            btn = btn.on_click(move |event, _, cx| {
                if let (Some(shape), ClickEvent::Mouse(click)) = (&shape, event) {
                    if !shape.hit(click.down.position) || !shape.hit(click.up.position) {
                        return;
                    }
                }
                cx.stop_propagation();
                send(json!({"type":"click"}), cx);
            });
        }
        let button = accessibility::button(btn, p);
        return match rounded {
            Some(shape) => geometry::shield(button, shape),
            None => button,
        };
    }

    let mut btn = accessibility::describe(
        div()
            .id(key)
            .debug_selector(|| format!("plugin-button-{accessible}"))
            .aria_label(accessible),
        &p["layout"],
        Role::Button,
    )
    .h(px(h))
    .px(px(px_pad))
    .rounded(px(radius))
    .flex()
    .flex_row()
    .items_center()
    .when(full_width, |d| d.w_full())
    .when(!has_rich, |d| d.justify_center())
    .gap(px(5.))
    .bg(bg)
    .text_color(fg)
    .text_size(px(font_sz))
    .font_weight(if active || is_primary {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    })
    .whitespace_nowrap()
    .when_some(border, |d, bc| d.border_1().border_color(bc))
    .when(disabled, |d| d.opacity(0.45).cursor_default())
    .when(!disabled, |d| {
        d.cursor_pointer()
            .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
    })
    .when(loading, |d| {
        d.child(
            Icon::new(IconName::LoaderCircle)
                .size(px(icon_sz))
                .with_animation(
                    "semantic-btn-spin",
                    Animation::new(std::time::Duration::from_secs(1)).repeat(),
                    |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                ),
        )
    })
    .when_some(p["icon"].as_str().filter(|_| !loading), |d, icon| {
        d.child(Icon::new(resolve_plugin_contribution_icon(Some(icon))).size(px(icon_sz)))
    });

    if let Some(children) = rich_children {
        btn = btn.children(children);
    } else if !label.is_empty() {
        btn = btn.child(div().truncate().child(label));
    }

    if !disabled && listens(node, "click") {
        btn = btn.on_click(move |_, _, cx| {
            cx.stop_propagation();
            send(json!({"type":"click"}), cx);
        });
    }

    el.when(!has_flex, |d| d.flex_shrink_0())
        .child(accessibility::button(btn, p))
        .into_any_element()
}

pub(super) fn tabs(
    el: Div,
    p: &Value,
    key: SharedString,
    t: &UiTokens,
    sharp: bool,
    send: SendEvent,
) -> Div {
    let is_pill = p["variant"] == "pill";
    let items = p["items"].as_array().into_iter().flatten().enumerate();
    let outer_radius = layout::effective_radius(p, sharp, 5.5);
    let sharp_tabs = outer_radius == 0.0;

    if is_pill {
        el.flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(outer_radius))
            .bg(t.muted.alpha(if t.is_dark { 0.42 } else { 0.54 }))
            .border_1()
            .border_color(layout::hairline(t))
            .flex_shrink_0()
            .children(items.map(|(index, item)| {
                let send = send.clone();
                let value = string(item, "id").to_owned();
                let active = item["id"] == p["value"];
                let disabled = item["disabled"] == true;
                let label = string(item, "label").to_owned();
                let badge = item.get("badge").map(|b| {
                    b.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| b.to_string())
                });
                let active_bg = t.card;
                let hover_fg = t.foreground;

                let mut tab = div()
                    .id(SharedString::from(format!("{key}-{index}")))
                    .h(px(24.))
                    .px(px(9.))
                    .rounded(px(if sharp_tabs { 0. } else { 4. }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.5))
                    .whitespace_nowrap()
                    .when(active, |d| {
                        d.bg(active_bg)
                            .text_color(t.foreground)
                            .font_weight(FontWeight::SEMIBOLD)
                            .border_1()
                            .border_color(layout::hairline(t))
                    })
                    .when(!active, |d| {
                        d.text_color(t.muted_foreground)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(disabled, |d| d.opacity(0.45).cursor_default())
                    .when(!disabled && !active, |d| {
                        d.cursor_pointer().hover(move |s| s.text_color(hover_fg))
                    })
                    .when(!disabled && active, |d| d.cursor_pointer())
                    .when_some(item["icon"].as_str(), |d, icon| {
                        d.child(
                            Icon::new(resolve_plugin_contribution_icon(Some(icon))).size(px(12.)),
                        )
                    })
                    .child(label)
                    .when_some(badge.filter(|b| !b.is_empty()), |d, text| {
                        d.child(
                            div()
                                .px(px(4.5))
                                .py(px(0.5))
                                .rounded(px(if sharp_tabs { 0. } else { 3. }))
                                .bg(t.muted.alpha(0.65))
                                .text_size(px(10.))
                                .text_color(t.muted_foreground)
                                .font_features(netcatty_ui::tokens::tabular_numbers())
                                .child(text),
                        )
                    });

                if !disabled {
                    tab = tab.on_click(move |_, _, cx| {
                        send(json!({"type":"change","value":value}), cx);
                    });
                }
                tab
            }))
    } else {
        el.flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .border_b_1()
            .border_color(layout::hairline(t))
            .flex_shrink_0()
            .children(items.map(|(index, item)| {
                let send = send.clone();
                let value = string(item, "id").to_owned();
                let active = item["id"] == p["value"];
                let disabled = item["disabled"] == true;
                let label = string(item, "label").to_owned();
                let badge = item.get("badge").map(|b| {
                    b.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| b.to_string())
                });
                let hover_fg = t.foreground;

                let mut tab = div()
                    .id(SharedString::from(format!("{key}-{index}")))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_2()
                    .border_color(if active {
                        t.primary
                    } else {
                        Hsla::transparent_black()
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .whitespace_nowrap()
                    .text_color(if active {
                        t.primary
                    } else {
                        t.muted_foreground
                    })
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .when(disabled, |d| d.opacity(0.45).cursor_default())
                    .when(!disabled && !active, |d| {
                        d.cursor_pointer().hover(move |s| s.text_color(hover_fg))
                    })
                    .when(!disabled && active, |d| d.cursor_pointer())
                    .when_some(item["icon"].as_str(), |d, icon| {
                        d.child(
                            Icon::new(resolve_plugin_contribution_icon(Some(icon))).size(px(13.)),
                        )
                    })
                    .child(label)
                    .when_some(badge.filter(|b| !b.is_empty()), |d, text| {
                        d.child(
                            div()
                                .px(px(5.))
                                .py(px(0.5))
                                .rounded(px(if sharp_tabs { 0. } else { 3.5 }))
                                .bg(if active {
                                    t.primary.alpha(0.16)
                                } else {
                                    t.muted.alpha(0.65)
                                })
                                .text_size(px(10.5))
                                .text_color(if active {
                                    t.primary
                                } else {
                                    t.muted_foreground
                                })
                                .font_features(netcatty_ui::tokens::tabular_numbers())
                                .child(text),
                        )
                    });

                if !disabled {
                    tab = tab.on_click(move |_, _, cx| {
                        send(json!({"type":"change","value":value}), cx);
                    });
                }
                tab
            }))
    }
}

pub(super) fn table(el: Div, p: &Value, t: &UiTokens, sharp: bool) -> Div {
    let columns = p["columns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let compact = p["compact"] == true;
    let striped = p["striped"] == true;
    let radius = layout::effective_radius(p, sharp, 6.0);
    let borderless = p["border"] == "none" || p["layout"]["border"] == "none";
    let py_cell = if compact { 5.0 } else { 7.5 };
    let px_cell = if compact { 8.0 } else { 10.0 };
    let cell = |text: String| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .px(px(px_cell))
            .py(px(py_cell))
            .child(text)
    };
    el.flex()
        .flex_col()
        .w_full()
        .rounded(px(radius))
        .when(!borderless, |d| {
            d.border_1().border_color(layout::hairline(t))
        })
        .bg(t.card)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .bg(layout::subtle_surface(t))
                .border_b_1()
                .border_color(layout::hairline(t))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.muted_foreground)
                .children(columns.iter().map(|c| cell(string(c, "label").to_owned()))),
        )
        .children(
            p["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, row)| {
                    div()
                        .flex()
                        .text_size(px(12.))
                        .text_color(t.foreground)
                        .border_b_1()
                        .border_color(t.border.alpha(0.28))
                        .when(striped && i % 2 == 1, |d| d.bg(t.muted.alpha(0.22)))
                        .children(columns.iter().map(|c| {
                            let v = &row[string(c, "key")];
                            cell(if v.is_null() {
                                String::new()
                            } else {
                                v.as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| v.to_string())
                            })
                        }))
                }),
        )
}

pub(super) fn collapsible(
    el: Div,
    p: &Value,
    key: SharedString,
    t: &UiTokens,
    sharp: bool,
    send: SendEvent,
    children: Vec<AnyElement>,
) -> Div {
    let open = p["open"] == true;
    let title = string(p, "title").to_owned();
    let summary = string(p, "summary").to_owned();
    let hover_bg = layout::subtle_surface(t);
    let radius = layout::effective_radius(p, sharp, 6.0);
    el.flex()
        .flex_col()
        .rounded(px(radius))
        .border_1()
        .border_color(layout::hairline(t))
        .bg(t.card)
        .overflow_hidden()
        .child(
            div()
                .id(key)
                .px(px(11.))
                .py(px(8.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, _, cx| {
                    send(
                        json!({"type":"widget","widgetEvent":"openChange","detail":!open}),
                        cx,
                    );
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(13.))
                            .text_color(t.muted_foreground),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.foreground)
                                .truncate()
                                .child(title),
                        ),
                )
                .when(!summary.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted_foreground)
                            .truncate()
                            .child(summary),
                    )
                }),
        )
        .when(open, |d| {
            d.child(
                div()
                    .p(px(11.))
                    .border_t_1()
                    .border_color(layout::hairline(t))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(children),
            )
        })
}

pub(super) fn empty_state(
    el: Div,
    p: &Value,
    key: SharedString,
    t: &UiTokens,
    sharp: bool,
    send: SendEvent,
) -> Div {
    let description = string(p, "description").to_owned();
    let icon_radius = layout::effective_radius(p, sharp, 10.0);
    let sharp_btn = layout::effective_radius(p, sharp, 5.0) == 0.0;
    el.flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(24.))
        .py(px(40.))
        .when_some(p["icon"].as_str(), |d, i| {
            d.child(
                div()
                    .size(px(44.))
                    .rounded(px(icon_radius))
                    .bg(layout::subtle_surface(t))
                    .border_1()
                    .border_color(layout::hairline(t))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(resolve_plugin_contribution_icon(Some(i)))
                            .size(px(20.))
                            .text_color(t.muted_foreground),
                    ),
            )
        })
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.foreground)
                .child(string(p, "title").to_owned()),
        )
        .when(!description.is_empty(), |d| {
            d.child(
                div()
                    .max_w(px(420.))
                    .text_center()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(t.muted_foreground)
                    .child(description),
            )
        })
        .when_some(p["action"].as_str(), |d, label| {
            let action_el: AnyElement = if sharp_btn {
                let primary_fg = primary_on_bg(t);
                let hover_bg = t.primary.alpha(0.88);
                div()
                    .id(key)
                    .role(gpui_kit::Role::Button)
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(0.))
                    .bg(t.primary)
                    .text_color(primary_fg)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .child(label.to_owned())
                    .on_click(move |_, _, cx| {
                        send(json!({"type":"widget","widgetEvent":"action"}), cx);
                    })
                    .into_any_element()
            } else {
                NcButton::new(key, t)
                    .size(NcButtonSize::Compact)
                    .height(px(28.))
                    .font_size(px(12.))
                    .label(label.to_owned())
                    .on_click(move |_, _, cx| {
                        send(json!({"type":"widget","widgetEvent":"action"}), cx);
                    })
                    .into_any_element()
            };
            d.child(div().pt(px(4.)).child(action_el))
        })
}
