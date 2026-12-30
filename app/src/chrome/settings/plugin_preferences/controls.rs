use super::*;
use sections::{render_select_owned_dropdown as select, view_value_cb};
mod structured;

pub(super) fn inputs(
    i: usize,
    d: &Value,
    value: &Value,
    locale: &str,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Vec<Edit> {
    let secret = d["secret"] == true;
    let placeholder = local(&d["placeholder"], locale);
    let kind = d["control"].as_str().unwrap_or_default();
    let initial = if secret || value.is_null() {
        String::new()
    } else {
        value
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| value.to_string())
    };
    match kind {
        "textarea" if !secret => {
            let input = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .placeholder(placeholder)
                    .soft_wrap(true)
                    .default_value(initial)
            });
            let save: Save = Rc::new(move |v, text, w, cx| {
                let value = Value::String(text);
                if v.plugin_preferences
                    .as_ref()
                    .and_then(|f| f.rows.get(i))
                    .is_some_and(|r| {
                        r.conflicting_value.is_none() && (r.value != value || r.error.is_some())
                    })
                {
                    v.store_preference(i, Some(value), w, cx);
                }
            });
            let dirty = Rc::new(Cell::new(false));
            let sub = cx.subscribe_in(&input, w, {
                let dirty = dirty.clone();
                let save = save.clone();
                move |v, field, e, w, cx| {
                    if matches!(e, InputEvent::Change) {
                        dirty.set(true)
                    }
                    if matches!(e, InputEvent::Blur)
                        && v.plugin_preferences.as_ref().is_some_and(|f| f.visible[i])
                        && dirty.replace(false)
                    {
                        save(v, field.read(cx).value().to_string(), w, cx);
                    }
                }
            });
            vec![Edit {
                dirty,
                save,
                state: Field::Area(input),
                _subscription: sub,
            }]
        }
        "list" | "table" => structured::fields(i, &d["valueSchema"], value, w, cx),
        "text" | "password" | "number" | "textarea" => vec![line(
            i,
            initial,
            placeholder,
            secret || kind == "password",
            w,
            cx,
            move |v, text, w, cx| {
                let Some(f) = v.plugin_preferences.as_mut() else {
                    return;
                };
                // Blurring to a conflict action must not start a second write.
                if f.rows[i].conflicting_value.is_some() || (secret && text.is_empty()) {
                    return;
                }
                let next = if f.editor.declarations()[i]["control"] == "number" {
                    let Ok(n) = text.trim().parse::<serde_json::Number>() else {
                        f.rows[i].rejected_input = true;
                        f.rows[i].error = Some("Invalid number".into());
                        cx.notify();
                        return;
                    };
                    Value::Number(n)
                } else {
                    Value::String(text)
                };
                if secret || f.rows[i].value != next || f.rows[i].error.is_some() {
                    v.store_preference(i, Some(next), w, cx)
                }
            },
        )],
        _ => vec![],
    }
}

fn line(
    i: usize,
    initial: String,
    placeholder: String,
    mask: bool,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
    save: impl Fn(&mut SettingsWindowView, String, &mut Window, &mut Context<SettingsWindowView>)
    + 'static,
) -> Edit {
    let field = cx.new(|cx| {
        InputState::new(w, cx)
            .placeholder(placeholder)
            .masked(mask)
            .default_value(initial)
    });
    let save: Save = Rc::new(save);
    let dirty = Rc::new(Cell::new(false));
    let sub = cx.subscribe_in(&field, w, {
        let dirty = dirty.clone();
        let save = save.clone();
        move |v, field, e, w, cx| {
            if matches!(e, InputEvent::Change) {
                dirty.set(true)
            }
            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                && v.plugin_preferences.as_ref().is_some_and(|f| f.visible[i])
                && dirty.replace(false)
            {
                save(v, field.read(cx).value().to_string(), w, cx)
            }
        }
    });
    Edit {
        dirty,
        save,
        state: Field::Line(field),
        _subscription: sub,
    }
}
fn field(e: &Edit, ui: &UiTokens, mask: bool) -> AnyElement {
    match &e.state {
        Field::Line(ent) => div()
            .w(px(224.))
            .child(
                NcInput::new(ent, ui)
                    .size(NcInputSize::Sm)
                    .mask_toggle(mask),
            )
            .into_any_element(),
        Field::Area(ent) => Textarea::new(ent).h(px(94.)).into_any_element(),
    }
}

pub(in crate::chrome::settings) fn render(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let form = view.plugin_preferences.as_ref()?;
    if form.editor.closed() {
        return None;
    }
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let labels = crate::chrome::i18n::Messages::current(cx);
    let locale = labels.locale();
    let zh = locale.starts_with("zh");
    let mut page = div()
        .id("plugin-preferences-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(20.));
    for (kind, choices) in &form.targets {
        if !form
            .editor
            .declarations()
            .iter()
            .zip(&form.visible)
            .any(|(d, visible)| *visible && d["scope"].as_str() == Some(kind.as_str()))
        {
            continue;
        }
        let name = kind.clone();
        let current = form.selected.get(kind).cloned().unwrap_or_else(|| {
            if zh {
                "请选择目标"
            } else {
                "Select a target"
            }
            .to_owned()
        });
        let element = if choices.is_empty() {
            div()
                .text_color(ui.muted_foreground)
                .child(if zh {
                    "没有可用的目标"
                } else {
                    "No available targets"
                })
                .into_any_element()
        } else {
            select(
                &format!("pset-scope-{kind}"),
                view,
                &tokens,
                current,
                choices.clone(),
                220.,
                move |v, key, w, cx| {
                    v.commit_preference_drafts(w, cx);
                    let Some(f) = v.plugin_preferences.as_mut() else {
                        return;
                    };
                    if f.closing {
                        return;
                    }
                    f.requested.insert(name.clone(), key.to_string());
                    v.flush_plugin_preferences(w, cx);
                    cx.notify();
                },
                cx,
            )
            .into_any_element()
        };
        page = page.child(sections::setting_row(&tokens, kind.clone(), None, element));
    }
    if form.restart {
        page = page.child(if zh {
            "重启插件后生效"
        } else {
            "Restart the plugin to apply changes"
        })
    }
    let mut groups: Vec<(String, Vec<AnyElement>)> = vec![];
    for (i, (d, row)) in form
        .editor
        .declarations()
        .iter()
        .zip(&form.rows)
        .enumerate()
    {
        if !form.visible[i] {
            continue;
        }
        let group = local(&d["group"], locale);
        let mut title = local(&d["label"], locale);
        if title.is_empty() {
            title = d["id"].as_str().unwrap_or_default().to_owned()
        }
        if d["required"] == true {
            title.push_str(" *")
        }
        let desc = local(&d["description"], locale);
        let enabled = target(d, &form.selected).is_some();
        let control = if enabled {
            control(view, i, d, row, locale, cx)
        } else {
            div().into_any_element()
        };
        let wide = matches!(
            d["control"].as_str(),
            Some("table" | "list" | "textarea" | "multiselect" | "radio")
        );
        let mut buttons = div().flex().items_center().gap(px(8.));
        let mut extra = None;
        if wide {
            extra = Some(control)
        } else {
            buttons = buttons.child(control)
        }
        if row.error.as_deref() == Some(SettingsEditor::CONFLICT) {
            buttons = buttons.child(
                NcButton::new(SharedString::from(format!("pset-reload-{i}")), &ui)
                    .size(NcButtonSize::Xs)
                    .label(if zh {
                        "放弃草稿并重新加载"
                    } else {
                        "Discard draft and reload"
                    })
                    .disabled(form.busy)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        let Some(f) = v.plugin_preferences.as_mut() else {
                            return;
                        };
                        if f.busy {
                            return;
                        }
                        let Some(row) = f.rows.get_mut(i) else { return };
                        if row.error.as_deref() != Some(SettingsEditor::CONFLICT) {
                            return;
                        }
                        row.inputs.clear();
                        row.error = None;
                        row.conflicting_value = None;
                        row.rejected_input = false;
                        f.refresh = true;
                        v.flush_plugin_preferences(w, cx);
                        cx.notify();
                    })),
            );
        } else if enabled && d["required"] != true {
            buttons = buttons.child(
                NcButton::new(SharedString::from(format!("pset-reset-{i}")), &ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Xs)
                    .icon(IconName::RotateCcw)
                    .accessibility_label(format!("{} {}", labels.text("common.reset"), title))
                    .on_click(cx.listener(move |v, _, w, cx| v.store_preference(i, None, w, cx))),
            );
        }
        let entry = div()
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(sections::setting_row(
                &tokens,
                title,
                (!desc.is_empty()).then_some(desc.as_str()),
                buttons,
            ))
            .children(extra.map(|e| div().pb(px(10.)).child(e)))
            .when(d["secret"] == true && row.value == true, |s| {
                s.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .child(if zh {
                            "已安全保存"
                        } else {
                            "Stored securely"
                        }),
                )
            })
            .when_some(row.conflicting_value.clone(), |s, current| {
                let label = if zh { "当前保存值" } else { "Saved value" };
                let summary = current.to_string();
                let mut preview: String = summary.chars().take(200).collect();
                if preview.len() < summary.len() {
                    preview.push('…');
                }
                s.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().truncate().child(format!("{label}  {preview}")))
                        .child(
                            NcButton::new(SharedString::from(format!("pset-keep-{i}")), &ui)
                                .size(NcButtonSize::Xs)
                                .label(if zh { "保存我的修改" } else { "Save my changes" })
                                .disabled(form.busy)
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    let Some(f) = v.plugin_preferences.as_mut() else { return };
                                    if f.busy || f.closing || f.visible.get(i) != Some(&true) {
                                        return;
                                    }
                                    let row = &mut f.rows[i];
                                    if row.error.as_deref() != Some(SettingsEditor::CONFLICT)
                                        || row.conflicting_value.as_ref() != Some(&current)
                                    {
                                        return;
                                    }
                                    if row.slider.is_some() {
                                        row.base = Some(current.clone());
                                        let draft = row.value.clone();
                                        v.store_preference(i, Some(draft), w, cx);
                                        return;
                                    }
                                    let Some(input) = row.inputs.first() else { return };
                                    let draft = match &input.state {
                                        Field::Line(x) => x.read(cx).value().to_string(),
                                        Field::Area(x) => x.read(cx).value().to_string(),
                                    };
                                    let save = input.save.clone();
                                    input.dirty.set(false);
                                    row.base = Some(current.clone());
                                    row.conflicting_value = None;
                                    save(v, draft, w, cx);
                                })),
                        ),
                )
            })
            .when_some(row.error.clone(), |s, msg| {
                let msg = if msg == SettingsEditor::CONFLICT && zh {
                    "此设置已在其他位置更改。当前草稿尚未保存。".to_owned()
                } else {
                    msg
                };
                s.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.destructive)
                        .child(msg),
                )
            });
        if !groups.iter().any(|(name, _)| name == &group) {
            groups.push((group.clone(), vec![]))
        }
        groups
            .iter_mut()
            .find(|(name, _)| name == &group)
            .unwrap()
            .1
            .push(entry.into_any_element());
    }
    for (title, rows) in groups {
        if !title.is_empty() {
            page = page.child(div().font_weight(FontWeight::MEDIUM).child(title))
        }
        page = page.child(
            div()
                .flex_shrink_0()
                .child(sections::setting_card(&tokens, rows)),
        );
    }
    let entity = cx.entity().downgrade();
    Some(
        NcDialog::new("plugin-preferences", form.title.clone(), &ui)
            .width(720.)
            .list_viewport(0.80, 760., 14.)
            .on_close(cx.listener(|v, _, w, cx| v.dismiss_plugin_preferences(w, cx)))
            .on_dismiss(move |w, cx| {
                let _ = entity.update(cx, |v, cx| v.dismiss_plugin_preferences(w, cx));
            })
            .child(page)
            .into_any_element(),
    )
}
fn choose_path(
    view: &mut SettingsWindowView,
    i: usize,
    files: bool,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(form) = view.plugin_preferences.as_mut() else {
        return;
    };
    if form.closing || form.editor.closed() || form.visible.get(i) != Some(&true) {
        return;
    }
    let Some(row) = form.rows.get_mut(i) else {
        return;
    };
    let before = row.base.clone();
    let prompt = Rc::new(());
    row.path_prompt = Some(prompt.clone());
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files,
        directories: !files,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(w, async move |this, cx| {
        let result = paths.await;
        let _ = this.update_in(cx, |view, w, cx| {
            let Some(form) = view.plugin_preferences.as_mut() else {
                return;
            };
            let Some(row) = form.rows.get_mut(i) else {
                return;
            };
            if !row
                .path_prompt
                .as_ref()
                .is_some_and(|p| Rc::ptr_eq(p, &prompt))
            {
                return;
            }
            row.path_prompt = None;
            let zh = crate::chrome::i18n::Messages::current(cx)
                .locale()
                .starts_with("zh");
            let paths = match result {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                _ => {
                    row.error = Some(
                        if zh {
                            "无法选择路径"
                        } else {
                            "Path selection failed"
                        }
                        .into(),
                    );
                    cx.notify();
                    return;
                }
            };
            let Some(path) = paths.first() else { return };
            let Some(path) = path.to_str() else {
                row.error = Some(
                    if zh {
                        "路径不是有效的 UTF-8 文本"
                    } else {
                        "The path is not valid UTF-8"
                    }
                    .into(),
                );
                cx.notify();
                return;
            };
            // A settings notification may have already updated this row.
            // Check against what the user saw when opening the panel.
            row.base = before;
            view.store_preference(i, Some(json!(path)), w, cx);
        });
    })
    .detach();
}

// NcSlider reports f32 positions. Rebuild the declared decimal step in f64
// and never round an off-grid upper bound up to an invalid setting.
fn slider_setting(x: f32, min: f64, max: f64, step: f64) -> Option<f64> {
    let count = (max - min) / step;
    if !x.is_finite() || step <= 0. || !count.is_finite() || count < 0. {
        return None;
    }
    let last = (count + f64::EPSILON * count.max(1.) * 16.).floor();
    let tick = ((f64::from(x) - min) / step).round().clamp(0., last);
    let decimals = |v: f64| v.to_string().split_once('.').map_or(0, |(_, s)| s.len());
    let precision = decimals(min).max(decimals(step));
    let value = min + tick * step;
    let rounded = format!("{value:.precision$}").parse::<f64>().ok()?;
    Some(rounded.clamp(min, max))
}

#[::core::prelude::v1::test]
fn slider_setting_respects_decimal_steps_and_off_grid_limits() {
    assert_eq!(slider_setting(0.96, 0., 0.96, 0.1), Some(0.9));
    assert_eq!(slider_setting(0.3, 0., 0.3, 0.1), Some(0.3));
    assert_eq!(slider_setting(0.6, 0., 1., 0.1), Some(0.6));
    assert_eq!(slider_setting(-0.05, -0.35, 1., 0.1), Some(-0.05));
    assert_eq!(slider_setting(5., 2., 5., 4.), Some(2.));
    assert_eq!(slider_setting(f32::NAN, 0., 1., 0.1), None);
    assert_eq!(slider_setting(1., 0., 1., 0.), None);
}

fn control(
    view: &SettingsWindowView,
    i: usize,
    d: &Value,
    row: &Row,
    locale: &str,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let v = &row.value;
    let kind = d["control"].as_str().unwrap_or_default();
    let key = format!("pset-{i}");
    let opts = || {
        d["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                (
                    o["value"].as_str().unwrap_or_default().to_string(),
                    local(&o["label"], locale),
                )
            })
            .collect::<Options>()
    };
    let text = v.as_str().unwrap_or_default().to_owned();
    match kind {
        "switch" => NcSwitch::new(SharedString::from(key), v == true, &ui)
            .size(NcSwitchSize::Compact)
            .on_change(view_value_cb(cx, move |view, b, w, cx| {
                view.store_preference(i, Some(json!(b)), w, cx)
            }))
            .into_any_element(),
        "select" | "font" => {
            let options = if kind == "font" {
                view.installed_font_families
                    .iter()
                    .map(|s| (s.clone(), s.clone()))
                    .collect()
            } else {
                opts()
            };
            select(
                &key,
                view,
                &tokens,
                text,
                options,
                220.,
                move |view, s, w, cx| view.store_preference(i, Some(json!(s.to_string())), w, cx),
                cx,
            )
            .into_any_element()
        }
        "radio" | "multiselect" => {
            let multi = kind == "multiselect";
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(opts().into_iter().enumerate().map(|(j, (value, label))| {
                    let checked = if multi {
                        v.as_array().is_some_and(|a| a.contains(&json!(value)))
                    } else {
                        v == &value
                    };
                    NcCheckbox::new(SharedString::from(format!("{key}-{j}")), checked, &ui)
                        .label(label)
                        .on_change(view_value_cb(cx, move |view, on: bool, w, cx| {
                            let mut next = json!(value);
                            if multi {
                                let Some(form) = view.plugin_preferences.as_ref() else {
                                    return;
                                };
                                let mut a =
                                    form.rows[i].value.as_array().cloned().unwrap_or_default();
                                a.retain(|item| item != &next);
                                if on {
                                    a.push(next)
                                }
                                next = Value::Array(a);
                            }
                            view.store_preference(i, Some(next), w, cx);
                        }))
                }))
                .into_any_element()
        }
        "slider" => {
            let Some(slider) = &row.slider else { return div().into_any_element() };
            let min = d["minimum"].as_f64().unwrap_or_default();
            let max = d["maximum"].as_f64().unwrap_or(100.);
            let step = d["step"].as_f64().unwrap_or(1.);
            let n = v.as_f64().unwrap_or(min);
            div()
                .w(px(220.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .track_focus(&slider.focus)
                        .debug_selector(move || format!("pset-slider-{i}"))
                        .flex_1()
                        .child(
                            NcSlider::new(
                                SharedString::from(key),
                                n as f32,
                                min as f32,
                                max as f32,
                                &ui,
                            )
                            .html_range(local(&d["label"], locale))
                            .step(step as f32)
                            .on_change(view_value_cb(
                                cx,
                                move |view, x: f32, _, cx| {
                                    let Some(next) = slider_setting(x, min, max, step) else { return };
                                    let Some(form) = view.plugin_preferences.as_mut() else { return };
                                    if form.closing || form.visible.get(i) != Some(&true) {
                                        return;
                                    }
                                    let row = &mut form.rows[i];
                                    let Some(slider) = row.slider.as_mut() else { return };
                                    slider.dirty = true;
                                    row.value = json!(next);
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .child(n.to_string())
                .into_any_element()
        }
        "file" | "directory" => {
            let files = kind == "file";
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().max_w(px(200.)).truncate().child(text))
                .child(
                    NcButton::new(SharedString::from(key), &ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Sm)
                        .icon(IconName::FolderOpen)
                        .accessibility_label(format!(
                            "{} {}",
                            crate::chrome::i18n::Messages::current(cx)
                                .text("settings.plugins.browse"),
                            local(&d["label"], locale)
                        ))
                        .disabled(row.error.as_deref() == Some(SettingsEditor::CONFLICT))
                        .on_click(cx.listener(move |view, _, w, cx| {
                            choose_path(view, i, files, w, cx);
                        })),
                )
                .into_any_element()
        }
        "table" | "list" => structured::render(view, i, d, row, cx),
        "color" => ColorControl {
            key,
            value: text,
            ui,
            apply: Rc::new(view_value_cb(cx, move |v, hex: String, w, cx| {
                v.store_preference(i, Some(json!(hex)), w, cx)
            })),
        }
        .into_any_element(),
        "keybinding" => div()
            .debug_selector(move || format!("pset-{i}"))
            .id(SharedString::from(key))
            .focusable()
            .tab_index(0)
            .aria_label(local(&d["label"], locale))
            .rounded_md()
            .border_1()
            .border_color(ui.border)
            .p(px(8.))
            .child(if text.is_empty() {
                let placeholder = local(&d["placeholder"], locale);
                if placeholder.is_empty() {
                    crate::chrome::i18n::Messages::current(cx)
                        .text("settings.plugins.pressKeybinding")
                        .to_owned()
                } else {
                    placeholder
                }
            } else {
                text
            })
            .on_key_down(cx.listener(move |view, e: &KeyDownEvent, w, cx| {
                w.prevent_default();
                let m = &e.keystroke.modifiers;
                if let Some(next) = netcatty_domain::plugin_shortcut::normalize(
                    &e.keystroke.key,
                    m.platform,
                    m.control,
                    m.alt,
                    m.shift,
                ) {
                    view.store_preference(i, Some(json!(next)), w, cx);
                }
                cx.stop_propagation();
            }))
            .into_any_element(),
        _ => row
            .inputs
            .first()
            .map(|e| {
                div()
                    .debug_selector(move || format!("pset-input-{i}"))
                    .child(field(e, &ui, d["secret"] == true || kind == "password"))
                    .into_any_element()
            })
            .unwrap_or_else(|| div().into_any_element()),
    }
}

#[derive(IntoElement)]
struct ColorControl {
    key: String,
    value: String,
    ui: UiTokens,
    apply: Rc<dyn Fn(String, &mut Window, &mut App)>,
}
impl RenderOnce for ColorControl {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let (swatch, hex) = crate::theme::custom_theme_modal::editable_color(
            self.key.clone(),
            format!("{}-swatch", self.key),
            format!("{}-hex", self.key),
            crate::chrome::i18n::Messages::current(cx).text("hostDetails.icon.color.custom"),
            self.value,
            false,
            NcInputSize::Compact,
            crate::theme::normalize_hex_color_input,
            self.apply,
            &self.ui,
            w,
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(swatch)
            .child(hex)
    }
}
