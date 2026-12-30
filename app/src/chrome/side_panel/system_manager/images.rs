use super::super::state::{ContainerInspectRecord, DockerImageRow, ImageKey};
use super::*;
use crate::chrome::i18n::Messages;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, NcDialog};

pub(super) fn filtered<'a>(images: &'a [DockerImageRow], query: &str) -> Vec<&'a DockerImageRow> {
    let query = query.trim().to_lowercase();
    let mut rows: Vec<_> = images
        .iter()
        .filter(|image| {
            query.is_empty()
                || image.display_name().to_lowercase().contains(&query)
                || image
                    .id
                    .chars()
                    .take(12)
                    .collect::<String>()
                    .to_lowercase()
                    .contains(&query)
        })
        .collect();
    rows.sort_by(|a, b| {
        use netcatty_domain::collation::compare;
        compare(&a.repository, &b.repository).then_with(|| compare(&a.tag, &b.tag))
    });
    rows
}

pub(super) fn row(
    idx: usize,
    image: &DockerImageRow,
    selected: bool,
    inspect_record: Option<&ContainerInspectRecord>,
    image_raw: bool,
    tokens: &NetcattyTokens,
    messages: Messages,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let key = image.key();
    let name = image.display_name();
    let remove = SystemConfirmAction::DockerRemoveImage {
        image_id: image.id.clone(),
        repository: image.repository.clone(),
        tag: image.tag.clone(),
        label: name.clone(),
    };
    let controls = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(list_action(
            ("sp-docker-img-tag", idx),
            IconName::Tag,
            messages.text("systemManager.docker.tag"),
            tokens,
            dispatch.clone(),
            SidePanelAction::SystemTagImage(key.clone()),
        ))
        .child(list_action(
            ("sp-docker-img-rm", idx),
            IconName::Trash,
            messages.format(
                "systemManager.docker.confirmRemoveImage",
                &[("name", &name)],
            ),
            tokens,
            dispatch.clone(),
            SidePanelAction::SystemRequestConfirm(remove),
        ));
    let on_select = dispatch.clone();
    let select = SidePanelAction::SystemSelectImage(key.clone());
    let hover = tokens.primary.alpha(0.5);
    let header = container_rows::row_with_subtitle_offset(
        tokens,
        super::super::docker_icons::docker_image_icon(&name),
        name,
        image.subtitle(),
        px(1.),
    )
    .id(("sp-docker-img-row", idx))
    .debug_selector(move || format!("sp-image-row-{idx}"))
    .h(px(57.))
    .role(Role::Button)
    .focusable()
    .tab_index(0)
    .cursor_pointer()
    .when(selected, |el| el.bg(tokens.primary.alpha(0.3)))
    .hover(move |s| s.bg(hover))
    .on_click(move |_, w, cx| on_select(select.clone(), w, cx))
    .child(controls);
    if selected {
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(inspect(inspect_record, image_raw, key, tokens, messages, dispatch))
            .into_any_element()
    } else {
        header.into_any_element()
    }
}

fn inspect(
    record: Option<&ContainerInspectRecord>,
    image_raw: bool,
    key: ImageKey,
    tokens: &NetcattyTokens,
    m: Messages,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let panel = div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .px(px(12.))
        .py(px(8.))
        .text_size(px(10.))
        .line_height(px(16.25))
        .text_color(tokens.muted_foreground)
        .border_b_1()
        .border_color(tokens.border.alpha(0.4))
        .bg(tokens.muted.alpha(0.2));
    let Some(json) = record.and_then(|r| r.summary_json.as_deref()) else {
        let message = record
            .and_then(|r| r.error.clone())
            .unwrap_or_else(|| m.text("systemManager.common.loadingDetails").into());
        return panel.child(message).into_any_element();
    };
    let button = |id: &'static str, label: &'static str, action: SidePanelAction| {
        let d = dispatch.clone();
        let fg = tokens.foreground;
        div()
            .id(id)
            .cursor_pointer()
            .hover(move |s| s.text_color(fg))
            .on_click(move |_, w, cx| d(action.clone(), w, cx))
            .child(label)
    };
    let panel = panel.child(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground)
                    .child(m.text("systemManager.docker.imageInspect")),
            )
            .child(button(
                "sp-img-json",
                m.text(if image_raw {
                    "systemManager.inspect.hideRaw"
                } else {
                    "systemManager.inspect.showRaw"
                }),
                SidePanelAction::SystemImageRaw(key.clone()),
            ))
            .child(button(
                "sp-img-dismiss",
                m.text("systemManager.common.dismiss"),
                SidePanelAction::SystemSelectImage(key),
            )),
    );
    if image_raw {
        let mut data: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        if let Some(config) = data.get_mut("config").and_then(|c| c.as_object_mut()) {
            config.retain(|_, v| !v.is_null());
        }
        if let Some(fields) = data.as_object_mut() {
            fields.retain(|_, v| !v.is_null());
        }
        let raw = serde_json::to_string_pretty(&data).unwrap_or_else(|_| json.to_owned());
        return panel
            .child(
                div()
                    .id("sp-img-raw")
                    .max_h(px(192.))
                    .overflow_y_scroll()
                    .font_family(MONO_FONT_FAMILY)
                    .whitespace_normal()
                    .child(raw),
            )
            .into_any_element();
    }
    let data: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let text = |pointer: &str| data.pointer(pointer).and_then(|v| v.as_str()).unwrap_or("");
    let list = |pointer: &str| {
        data.pointer(pointer)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
    };
    let id = text("/id")
        .trim_start_matches("sha256:")
        .chars()
        .take(12)
        .collect::<String>();
    let size = data["size"]
        .as_f64()
        .map(|n| {
            if n >= 1073741824. {
                format!("{:.2} GB", n / 1073741824.)
            } else if n >= 1048576. {
                format!("{:.1} MB", n / 1048576.)
            } else if n >= 1024. {
                format!("{:.1} KB", n / 1024.)
            } else {
                format!("{n} B")
            }
        })
        .unwrap_or_default();
    let platform = [text("/os"), text("/architecture")]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let mut fields = div().flex().flex_col().gap(px(6.));
    for (label, value, mono) in [
        ("ID", id, true),
        (m.text("systemManager.inspect.size"), size, false),
        (m.text("systemManager.inspect.platform"), platform, true),
        (
            m.text("systemManager.inspect.created"),
            text("/created").to_owned(),
            false,
        ),
        ("Entrypoint", list("/config/entrypoint").join(" "), true),
        ("CMD", list("/config/cmd").join(" "), true),
        (
            m.text("systemManager.inspect.workdir"),
            text("/config/workingDir").to_owned(),
            true,
        ),
    ] {
        if value.is_empty() {
            continue;
        }
        fields = fields.child(
            div()
                .flex()
                .gap(px(8.))
                .child(div().w(px(64.)).flex_shrink_0().child(label))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(tokens.foreground.alpha(0.9))
                        .when(mono, |el| el.font_family(MONO_FONT_FAMILY))
                        .child(value),
                ),
        );
    }
    for (label, pointer) in [
        ("systemManager.inspect.tags", "/repoTags"),
        ("systemManager.inspect.digests", "/repoDigests"),
        ("systemManager.inspect.exposedPorts", "/config/exposedPorts"),
        ("systemManager.inspect.env", "/config/env"),
        ("systemManager.inspect.labels", "/config/labels"),
    ] {
        let values = if let Some(obj) = data.pointer(pointer).and_then(|v| v.as_object()) {
            obj.iter()
                .map(|(name, value)| {
                    if pointer.ends_with("/labels") {
                        format!("{name}={}", value.as_str().unwrap_or_default())
                    } else {
                        name.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            list(pointer).join("\n")
        };
        if !values.is_empty() {
            fields = fields.child(
                div().child(m.text(label)).child(
                    div()
                        .font_family(MONO_FONT_FAMILY)
                        .whitespace_normal()
                        .text_color(tokens.foreground.alpha(0.9))
                        .child(values),
                ),
            );
        }
    }
    panel.child(fields).into_any_element()
}

fn defaults(key: &ImageKey) -> (&str, &str) {
    (
        if key.1 == "<none>" { "" } else { &key.1 },
        if key.2.is_empty() || key.2 == "<none>" {
            "latest"
        } else {
            &key.2
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(id: &str, repository: &str, tag: &str) -> DockerImageRow {
        DockerImageRow {
            id: id.into(),
            repository: repository.into(),
            tag: tag.into(),
            size: "16 MB".into(),
            created: String::new(),
        }
    }

    #[std::prelude::v1::test]
    fn image_display_preserves_empty_and_dangling_aliases() {
        let mut item = image("aaaaaaaaaaaaffff", "<none>", "<none>");
        assert_eq!(item.display_name(), "<none>:<none>");
        assert_eq!(defaults(&item.key()), ("", "latest"));
        assert_eq!(item.subtitle(), "aaaaaaaaaaaa · 16 MB");
        item.created = "3 days ago".into();
        assert_eq!(item.subtitle(), "aaaaaaaaaaaa · 16 MB · 3 days ago");
        assert_eq!(image("aaa", "nginx", "").display_name(), "nginx");
        assert_eq!(image("aaa", "", "").display_name(), "aaa");
        assert_eq!(
            image("aaa", "registry:5000/web", "v1").display_name(),
            "registry:5000/web:v1"
        );
    }

    #[std::prelude::v1::test]
    fn image_search_uses_alias_name_or_short_id_and_sorts_by_tag() {
        let images = [
            image("bbbb", "zinc", "edge"),
            image("abab11111111ffff", "alpine", "prod"),
            image("abab11111111ffff", "alpine", "dev"),
            image("aaaa44444444ffff", "", ""),
        ];
        assert_eq!(filtered(&images, "  ABAB11 "), vec![&images[2], &images[1]]);
        assert_eq!(filtered(&images, "pine:P"), vec![&images[1]]);
        assert_eq!(filtered(&images, "FFFF"), vec![&images[3]]);
        assert_ne!(images[1].key(), images[2].key());
    }
}

pub(super) fn tag_dialog(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let target = state.image_tag_target.as_ref()?;
    let m = Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let (repo, tag) = defaults(target);
    let mut disabled = state.image_request.is_some();
    let mut content = div().flex().flex_col().gap(px(16.)).py(px(4.));
    let mut controls = Vec::new();
    for (key, initial, label) in [
        (
            "sp.system.container.tag.repo",
            repo,
            "systemManager.docker.tagRepoPrompt",
        ),
        (
            "sp.system.container.tag.name",
            tag,
            "systemManager.docker.tagNamePrompt",
        ),
    ] {
        let field = UiInputRegistry::ensure(key, initial, "", window, cx);
        controls.push(field.focus_handle(cx));
        disabled |= UiInputRegistry::value(window.window_handle().window_id(), key, cx)
            .trim()
            .is_empty();
        content = content.child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(m.text(label)),
                )
                .child(
                    NcInput::new(&field, &ui)
                        .aria_label(m.text(label))
                        .monospace(true)
                        .height(px(36.))
                        .font_size(px(14.))
                        .padding_x(px(2.)),
                ),
        );
    }
    let close = dispatch.clone();
    let cancel = dispatch.clone();
    let submit = dispatch.clone();
    let key = target.clone();
    let enter = target.clone();
    let buttons = window.use_keyed_state("sp-img-tag-controls", cx, |w, cx| {
        w.on_next_frame(|w, cx| UiInputRegistry::focus("sp.system.container.tag.repo", w, cx));
        [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()]
    });
    controls.extend(buttons.read(cx).iter().cloned());
    let focus = controls[4].clone();
    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .child(
            NcButton::new("sp-image-tag-cancel", &ui)
                .track_focus(&controls[2])
                .size(NcButtonSize::Sm)
                .height(px(34.))
                .font_size(px(14.))
                .label(m.text("common.cancel"))
                .variant(NcButtonVariant::Outline)
                .on_click(move |_, w, cx| cancel(SidePanelAction::SystemTagCancel, w, cx)),
        )
        .child(
            NcButton::new("sp-image-tag-submit", &ui)
                .track_focus(&controls[3])
                .size(NcButtonSize::Sm)
                .height(px(34.))
                .font_size(px(14.))
                .label(m.text("systemManager.docker.tag"))
                .disabled(disabled)
                .on_click(move |_, w, cx| {
                    submit(SidePanelAction::SystemTagSubmit(key.clone()), w, cx)
                }),
        );
    Some(
        NcDialog::new(
            "sp-image-tag-dialog",
            m.text("systemManager.docker.tag"),
            &ui,
        )
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .width(380.)
        .on_dismiss(move |w, cx| close(SidePanelAction::SystemTagCancel, w, cx))
        .confirm_keyboard(&focus, move |event, w, cx| {
            let index = controls.iter().position(|h| h.is_focused(w)).unwrap_or(4);
            match event.keystroke.key.as_str() {
                "escape" => dispatch(SidePanelAction::SystemTagCancel, w, cx),
                "tab" => {
                    let step = if event.keystroke.modifiers.shift {
                        4
                    } else {
                        1
                    };
                    let mut next = (index + step) % 5;
                    if disabled && next == 3 {
                        next = (next + step) % 5;
                    }
                    controls[next].focus(w, cx);
                }
                "enter" | "space" if index == 2 || index == 4 => {
                    dispatch(SidePanelAction::SystemTagCancel, w, cx)
                }
                "enter" | "space"
                    if !disabled && (index == 3 || event.keystroke.key == "enter") =>
                {
                    dispatch(SidePanelAction::SystemTagSubmit(enter.clone()), w, cx);
                }
                _ => return,
            }
            cx.stop_propagation();
            w.prevent_default();
        })
        .child(content)
        .footer(footer)
        .into_any_element(),
    )
}
