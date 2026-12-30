use super::*;
use crate::runtime::settings_runtime::chat_preferences::quick_message_slug;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use netcatty_ui::i18n::Messages;

pub(super) struct Editor {
    id: Option<String>,
    original: Option<Value>,
    name: Entity<InputState>,
    slug: Entity<InputState>,
    description: Entity<InputState>,
    body: Entity<TextareaState>,
    automatic_slug: String,
    slug_touched: bool,
    error: Option<String>,
    reserved: Option<HashSet<String>>,
    save_when_ready: bool,
    height: f32,
    resize_start: (f32, f32),
    _subscriptions: Vec<Subscription>,
}

pub(super) fn update_reserved(editor: Option<&mut Editor>, reserved: HashSet<String>) {
    if let Some(editor) = editor {
        editor.reserved = Some(reserved);
    }
}

fn begin(
    view: &mut SettingsWindowView,
    item: Option<&Value>,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let labels = Messages::current(cx);
    let value = |key: &str| {
        item.and_then(|r| r[key].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let mut input = |key: &str, placeholder| {
        let value = value(key);
        cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(labels.text(placeholder))
                .default_value(value)
        })
    };
    let name = input("name", "ai.quickMessages.name.placeholder");
    let slug = input("slug", "ai.quickMessages.slug.placeholder");
    let description = input(
        "description",
        "ai.quickMessages.descriptionField.placeholder",
    );
    let body = cx.new(|cx| {
        TextareaState::new(w, cx)
            .placeholder(labels.text("ai.quickMessages.content.placeholder"))
            .soft_wrap(true)
            .default_value(value("content"))
    });
    let name_sub = cx.subscribe_in(&name, w, |view, field, event, w, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        clip_input(field, 120, w, cx);
        let Some(editor) = &mut view.quick_editor else {
            return;
        };
        if &editor.name != field || editor.slug_touched {
            return;
        }
        editor.automatic_slug = quick_message_slug(&field.read(cx).value());
        if editor.slug.read(cx).value().as_ref() != editor.automatic_slug {
            let new = editor.automatic_slug.clone();
            editor.slug.update(cx, |f, cx| f.set_value(new, w, cx));
        }
    });
    let slug_sub = cx.subscribe_in(&slug, w, |view, field, event, w, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        clip_input(field, 48, w, cx);
        let Some(editor) = &mut view.quick_editor else {
            return;
        };
        if &editor.slug != field {
            return;
        }
        let value = field.read(cx).value().to_string();
        if value != editor.automatic_slug {
            editor.slug_touched = true;
        }
        let normalized = quick_message_slug(&value);
        if normalized != value {
            field.update(cx, |f, cx| f.set_value(normalized, w, cx));
        }
    });
    let desc_sub = cx.subscribe_in(&description, w, |_, field, event, w, cx| {
        if matches!(event, InputEvent::Change) {
            clip_input(field, 240, w, cx);
        }
    });
    let body_sub = cx.subscribe_in(&body, w, |_, field, event, w, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let input = field.read(cx);
        if let Some((value, caret)) = clipped(&input.value(), input.cursor(), 10000) {
            field.update(cx, |f, cx| {
                f.set_value(value, w, cx);
                f.set_selected_range(caret..caret, cx);
            });
        }
    });
    let editor_key = name.entity_id();
    let profile = view
        .settings_runtime
        .as_ref()
        .map(|r| r.root_dir().to_owned());
    cx.spawn(async move |this, cx| {
        let reserved = cx
            .background_executor()
            .spawn(async move {
                profile.map_or_else(HashSet::new, |p| {
                    crate::runtime::settings_runtime::skill_catalog::reserved(&p)
                })
            })
            .await;
        let _ = this.update(cx, |view, cx| {
            let Some(editor) = view
                .quick_editor
                .as_mut()
                .filter(|e| e.name.entity_id() == editor_key)
            else {
                return;
            };
            editor.reserved = Some(reserved);
            if editor.save_when_ready {
                editor.save_when_ready = false;
                save(view, cx);
            }
        });
    })
    .detach();
    view.quick_editor = Some(Editor {
        original: item.cloned(),
        id: item.and_then(|m| m["id"].as_str()).map(str::to_owned),
        name,
        slug,
        description,
        body,
        automatic_slug: value("slug"),
        slug_touched: item.is_some(),
        error: None,
        reserved: None,
        save_when_ready: false,
        height: 120.,
        resize_start: (0., 120.),
        _subscriptions: vec![name_sub, slug_sub, desc_sub, body_sub],
    });
    cx.notify();
}

fn clip_input(
    field: &Entity<InputState>,
    limit: usize,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let input = field.read(cx);
    let Some((value, caret)) = clipped(&input.value(), input.cursor(), limit) else {
        return;
    };
    field.update(cx, |f, cx| {
        f.set_value(value, w, cx);
        f.set_selected_range(caret..caret, cx);
    });
}

fn clipped(text: &str, caret: usize, limit: usize) -> Option<(String, usize)> {
    if text.encode_utf16().count() <= limit {
        return None;
    }
    let tail = truncate(&text[caret..], limit);
    let before = truncate(&text[..caret], limit - tail.encode_utf16().count());
    Some((format!("{before}{tail}"), before.len()))
}

fn truncate(s: &str, limit: usize) -> &str {
    let mut used = 0;
    for (at, c) in s.char_indices() {
        used += c.len_utf16();
        if used > limit {
            return &s[..at];
        }
    }
    s
}

fn save(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let labels = Messages::current(cx);
    let Some(editor) = &mut view.quick_editor else {
        return;
    };
    let editing = editor.id.clone();
    let id = editing.clone().unwrap_or_else(|| {
        format!(
            "qm_{}_{}",
            chrono::Utc::now().timestamp_millis(),
            &uuid::Uuid::new_v4().simple().to_string()[..6]
        )
    });
    let read = |f: &Entity<InputState>| f.read(cx).value().trim().to_owned();
    let name = read(&editor.name);
    let slug = quick_message_slug(&read(&editor.slug));
    let body = editor.body.read(cx).value().trim().to_owned();
    let desc = read(&editor.description);
    let bad = if name.is_empty() {
        Some("ai.quickMessages.error.nameRequired")
    } else if slug.is_empty() || slug.ends_with('-') {
        Some("ai.quickMessages.error.invalidSlug")
    } else if body.is_empty() {
        Some("ai.quickMessages.error.contentRequired")
    } else {
        None
    };
    if let Some(k) = bad {
        editor.error = Some(labels.text(k).into());
        cx.notify();
        return;
    }
    let Some(reserved) = editor.reserved.as_ref() else {
        editor.save_when_ready = true;
        return;
    };
    let skill_conflict = reserved.contains(&slug);
    let Some(runtime) = view.settings_runtime.as_mut() else {
        return;
    };
    let mut error = None;
    let result = runtime.update_settings(|s| {
        let rows =
            s.ai.extras
                .entry("quickMessages".to_owned())
                .or_insert_with(|| json!([]));
        let Some(items) = rows.as_array_mut() else {
            return;
        };
        if editing.is_some() && items.iter().find(|m| m["id"] == id) != editor.original.as_ref() {
            error = Some(labels.text("ai.toolSettings.conflict").to_owned());
            return;
        }
        if editing.is_none() && items.len() >= 200 {
            error = Some(labels.format("ai.quickMessages.error.maxItems", &[("max", "200")]));
            return;
        }
        if items.iter().any(|m| m["id"] != id && m["slug"] == slug) {
            error = Some(labels.text("ai.quickMessages.error.slugTaken").to_owned());
            return;
        }
        if skill_conflict {
            error = Some(labels.format(
                "ai.quickMessages.error.slugConflictsWithSkill",
                &[("slug", &slug)],
            ));
            return;
        }
        let mut row = json!({"id":id,"name":name,"slug":slug,"content":body});
        if !desc.is_empty() {
            row["description"] = json!(desc);
        }
        if editing.is_none() {
            items.push(row);
        } else if let Some(existing) = items.iter_mut().find(|m| m["id"] == id) {
            *existing = row;
        }
    });
    if let Err(e) = result {
        error = Some(e.to_string());
    }
    if let Some(error) = error {
        editor.error = Some(error);
    } else {
        view.quick_editor = None;
        cx.refresh_windows();
    }
    cx.notify();
}

fn delete(view: &mut SettingsWindowView, original: &Value, cx: &mut Context<SettingsWindowView>) {
    let Some(runtime) = view.settings_runtime.as_mut() else {
        return;
    };
    let id = original["id"].as_str().unwrap_or_default();
    let mut conflict = false;
    let result = runtime.update_settings(|s| {
        if let Some(items) =
            s.ai.extras
                .get_mut("quickMessages")
                .and_then(Value::as_array_mut)
        {
            if let Some(index) = items.iter().position(|m| m["id"] == id) {
                if &items[index] != original {
                    conflict = true;
                    return;
                }
                items.remove(index);
            }
        }
    });
    if let Err(e) = result {
        crate::chrome::overlays::toast_error(e.to_string(), None);
        return;
    }
    if conflict {
        crate::chrome::overlays::toast_error(Messages::current(cx).text("ai.toolSettings.conflict").to_owned(), None);
        cx.refresh_windows();
        return;
    }
    if view
        .quick_editor
        .as_ref()
        .is_some_and(|e| e.id.as_deref() == Some(id))
    {
        view.quick_editor = None;
    }
    cx.refresh_windows();
    cx.notify();
}

fn confirm_delete(original: Value, name: String, w: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let labels = Messages::current(cx);
    let answer = w.prompt(
        PromptLevel::Warning,
        &labels.format("ai.quickMessages.confirmDelete", &[("name", &name)]),
        None,
        &[
            PromptButton::ok(labels.text("common.delete")),
            PromptButton::cancel(labels.text("common.cancel")),
        ],
        cx,
    );
    cx.spawn(async move |this, cx| {
        if matches!(answer.await, Ok(0)) {
            let _ = this.update(cx, |v, cx| delete(v, &original, cx));
        }
    })
    .detach();
}

struct Resize(EntityId);

fn message_body(editor: &Editor, ui: &netcatty_ui::tokens::UiTokens, cx: &mut Context<SettingsWindowView>) -> Div {
    let id = editor.body.entity_id();
    div()
        .relative()
        .w_full()
        .h(px(editor.height))
        .child(super::ai_prompt_input::textarea(
            &editor.body, Messages::current(cx).text("ai.quickMessages.content"), true, ui,
        ))
        .child(
            div()
                .id("quick-content-resize")
                .debug_selector(|| "quick-content-resize".into())
                .absolute()
                .right_0()
                .bottom_0()
                .size(px(12.))
                .cursor_row_resize()
                .child(super::ai_prompt_input::grip(ui.muted_foreground))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, e: &MouseDownEvent, _, _| {
                        if let Some(editor) = v.quick_editor.as_mut() {
                            editor.resize_start = (e.position.y.as_f32(), editor.height);
                        }
                    }),
                )
                .on_drag(Resize(id), |_, _, _, cx| cx.new(|_| EmptyView))
                .on_drag_move(cx.listener(|v, e: &DragMoveEvent<Resize>, _, cx| {
                    if let Some(editor) = v
                        .quick_editor
                        .as_mut()
                        .filter(|editor| editor.body.entity_id() == e.drag(cx).0)
                    {
                        editor.height = (editor.resize_start.1 + e.event.position.y.as_f32()
                            - editor.resize_start.0)
                            .max(120.);
                        cx.notify();
                    }
                })),
        )
}

fn field(
    id: &'static str,
    title: &'static str,
    focus: FocusHandle,
    value: impl IntoElement,
    t: &NetcattyTokens,
) -> Div {
    div()
        .when(matches!(id, "quick-name" | "quick-slug"), |d| d.flex_1())
        .when(!matches!(id, "quick-name" | "quick-slug"), |d| d.w_full())
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(0.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(t.muted_foreground)
                .id(SharedString::from(format!("{id}-label")))
                .debug_selector(move || format!("{id}-label"))
                .on_click(move |_, w, cx| w.focus(&focus, cx))
                .child(title),
        )
        .child(
            div()
                .debug_selector(move || id.into())
                .w_full()
                .child(value),
        )
}

pub(super) fn section(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = Messages::current(cx);
    let t = view.tokens(cx);
    let ui = to_ui_tokens(&t);
    let button = |id, kind| NcButton::new(id, &ui).variant(kind).size(NcButtonSize::Sm).font_size(px(14.));
    let input = |state: &Entity<InputState>| NcInput::new(state, &ui)
        .height(px(38.)).font_size(px(14.)).padding_x(px(2.));
    let idle = view.quick_editor.is_none();
    let mut card = super::sections::padded_tools_card(&t).child(
        div()
            .text_size(px(12.))
            .line_height(px(20.))
            .text_color(t.muted_foreground.opacity(0.8))
            .child(labels.text("ai.quickMessages.description")),
    );
    if let Some(editor) = &view.quick_editor {
        let title = if editor.id.is_some() {
            "ai.quickMessages.editTitle"
        } else {
            "ai.quickMessages.createTitle"
        };
        let cancel = |v: &mut SettingsWindowView,
                      _: &ClickEvent,
                      _: &mut Window,
                      cx: &mut Context<SettingsWindowView>| {
            v.quick_editor = None;
            cx.notify();
        };
        let form = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border.opacity(0.6))
            .bg(t.background.opacity(0.4))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(labels.text(title)),
                    )
                    .child(
                        button("quick-close", NcButtonVariant::Ghost)
                            .accessibility_label(labels.text("common.cancel"))
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::X)
                            .icon_size(px(14.))
                            .on_click(cx.listener(cancel)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(field(
                        "quick-name",
                        labels.text("ai.quickMessages.name"),
                        editor.name.read(cx).focus_handle(cx),
                        input(&editor.name),
                        &t,
                    ))
                    .child(field(
                        "quick-slug",
                        labels.text("ai.quickMessages.slug"),
                        editor.slug.read(cx).focus_handle(cx),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_color(t.muted_foreground.opacity(0.7)).child("/"))
                            .child(div().flex_1().min_w_0().child(input(&editor.slug).monospace(true))),
                        &t,
                    )),
            )
            .child(field(
                "quick-description",
                labels.text("ai.quickMessages.descriptionField"),
                editor.description.read(cx).focus_handle(cx),
                input(&editor.description),
                &t,
            ))
            .child(field(
                "quick-content",
                labels.text("ai.quickMessages.content"),
                editor.body.read(cx).focus_handle(cx),
                message_body(editor, &ui, cx),
                &t,
            ))
            .when_some(editor.error.as_ref(), |s, e| {
                s.child(
                    div()
                        .debug_selector(|| "quick-message-error".into())
                        .text_size(px(14.))
                        .text_color(t.destructive)
                        .child(e.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .mt(px(5.))
                    .gap(px(8.))
                    .child(
                        button("quick-cancel", NcButtonVariant::Outline)
                            .accessibility_label(labels.text("common.cancel"))
                            .label(labels.text("common.cancel"))
                            .on_click(cx.listener(cancel)),
                    )
                    .child(
                        button("quick-save", NcButtonVariant::Default)
                            .accessibility_label(labels.text("common.save"))
                            .label(labels.text("common.save"))
                            .on_click(cx.listener(|v, _, _, cx| save(v, cx))),
                    ),
            );
        card = card.child(form);
    }
    let mut rows = view
        .settings_runtime
        .as_ref()
        .and_then(|r| r.settings().ai.extras.get("quickMessages"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        netcatty_domain::collation::compare(
            a["name"].as_str().unwrap_or_default(),
            b["name"].as_str().unwrap_or_default(),
        )
    });
    if rows.is_empty() && idle {
        card = card.child(
            div()
                .debug_selector(|| "quick-empty".into())
                .border_t_1()
                .border_color(t.border.opacity(0.6))
                .pt(px(12.))
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(t.muted_foreground)
                .child(labels.text("ai.quickMessages.empty")),
        );
    }
    for (i, row) in rows.into_iter().enumerate() {
        let original = row.clone();
        let name = row["name"].as_str().unwrap_or_default().to_owned();
        let data = row.clone();
        let delete_name = name.clone();
        card = card.child(
            div()
                .debug_selector(move || format!("quick-row-{i}"))
                .py(px(12.))
                .border_t_1()
                .border_color(t.border.opacity(0.6))
                .flex()
                .justify_between()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(Icon::new(IconName::MessageSquare).size(px(14.)))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(12.))
                                        .child(format!(
                                            "/{}",
                                            row["slug"].as_str().unwrap_or_default()
                                        )),
                                ),
                        )
                        .when_some(row["description"].as_str(), |el, d| {
                            el.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(20.))
                                    .text_color(t.muted_foreground)
                                    .child(d.to_owned()),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .line_clamp(2)
                                .overflow_hidden()
                                .text_color(t.muted_foreground.opacity(0.7))
                                .child(row["content"].as_str().unwrap_or_default().to_owned()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .flex_shrink_0()
                        .child(
                            NcButton::new(SharedString::from(format!("quick-edit-{i}")), &ui)
                                .size(NcButtonSize::IconXs)
                                .variant(NcButtonVariant::Ghost)
                                .icon(IconName::Pencil)
                                .icon_size(px(14.))
                                .accessibility_label(labels.text("ai.quickMessages.editTitle"))
                                .on_click(
                                    cx.listener(move |v, _, w, cx| begin(v, Some(&data), w, cx)),
                                ),
                        )
                        .child(
                            NcButton::new(SharedString::from(format!("quick-delete-{i}")), &ui)
                                .size(NcButtonSize::IconXs)
                                .variant(NcButtonVariant::Ghost)
                                .icon(IconName::Trash)
                                .icon_size(px(14.))
                                .accessibility_label(labels.format(
                                    "ai.quickMessages.confirmDelete",
                                    &[("name", &delete_name)],
                                ))
                                .on_click(cx.listener(move |_, _, w, cx| {
                                    confirm_delete(original.clone(), delete_name.clone(), w, cx)
                                })),
                        ),
                ),
        );
    }
    div()
        .id("ai-quick-messages")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(super::sections::section_header(
                    &t,
                    labels.text("ai.quickMessages.title"),
                ))
                .child(
                    button("quick-add", NcButtonVariant::Outline)
                        .accessibility_label(labels.text("ai.quickMessages.add"))
                        .disabled(!idle)
                        .gap_px(px(8.))
                        .icon(IconName::Plus)
                        .icon_size(px(14.))
                        .label(labels.text("ai.quickMessages.add"))
                        .on_click(cx.listener(|v, _, w, cx| begin(v, None, w, cx))),
                ),
        )
        .child(card)
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
impl SettingsWindowView {
    pub(crate) fn capture_quick_messages(&mut self, form: bool, w: &mut Window, cx: &mut Context<Self>) {
        if form {
            begin(self, None, w, cx);
        }
        self.capture_search_target("ai-quick-messages", w, cx);
    }

    pub(crate) fn quick_message_draft_for_test(
        &self,
        cx: &App,
    ) -> Option<(String, String, String, Option<String>)> {
        let e = self.quick_editor.as_ref()?;
        Some((
            e.name.read(cx).value().to_string(),
            e.slug.read(cx).value().to_string(),
            e.body.read(cx).value().to_string(),
            e.error.clone(),
        ))
    }
}
