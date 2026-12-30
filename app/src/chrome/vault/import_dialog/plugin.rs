//! This is the host import dialog. Only the safe display projection is rendered.
//! No plugin-supplied controls or raw draft fields enter the confirmation screen.
use super::*;
use std::rc::Rc;

struct PluginPreviewListState {
    list: ListState,
    count: usize,
}

#[derive(IntoElement)]
struct PluginPreviewItemsList {
    ui: UiTokens,
    m: Messages,
    items: Rc<Vec<(&'static str, String, String)>>,
    omitted_label: Option<String>,
}

impl RenderOnce for PluginPreviewItemsList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let total = self.items.len() + usize::from(self.omitted_label.is_some());
        let state = window.use_keyed_state("vault-import-plugin-items-list", cx, |_, _| {
            PluginPreviewListState {
                list: ListState::new(0, ListAlignment::Top, px(224.)),
                count: 0,
            }
        });
        let list_state = state.update(cx, |s, _| {
            if s.list.item_count() != total || s.count != total {
                s.list.reset_with_uniform_height(total, px(28.));
                s.count = total;
            }
            s.list.clone()
        });
        let ui = self.ui;
        let m = self.m;
        let items = self.items;
        let omitted_label = self.omitted_label;

        div()
            .id("vault-import-plugin-items")
            .debug_selector(|| "vault-import-plugin-items".into())
            .w_full()
            .max_h(px(224.))
            .overflow_hidden()
            .rounded(px(8.))
            .bg(ui.background)
            .border_1()
            .border_color(ui.border.alpha(0.5))
            .child(
                gpui_kit::list(list_state, move |ix, _, _| {
                    if ix < items.len() {
                        let (kind, label, detail) = &items[ix];
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .py(px(2.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(ui.muted)
                                    .text_size(px(10.))
                                    .child(kind_label(kind, m)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(ui.foreground)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(label.clone()),
                                    )
                                    .when(!detail.is_empty(), |el| {
                                        el.child(div().truncate().child(detail.clone()))
                                    }),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .w_full()
                            .py(px(2.))
                            .child(omitted_label.clone().unwrap_or_default())
                            .into_any_element()
                    }
                })
                .with_sizing_behavior(ListSizingBehavior::Infer)
                .w_full()
                .max_h(px(224.))
                .p(px(8.)),
            )
    }
}
use crate::runtime::vault_runtime::PluginImportPreview;
use netcatty_transport::plugin_host::HostImporter;

#[derive(Default)]
pub struct PluginImportUi {
    pub(crate) importers: Vec<HostImporter>,
    pub(crate) selected: Option<HostImporter>,
    pub(crate) preview: Option<PluginImportPreview>,
    pub(crate) progress: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) summary: String,
}

fn kind_label(kind: &str, m: Messages) -> &'static str {
    m.text(match kind {
        "host" => "vault.import.plugins.kind.host",
        "key" => "vault.import.plugins.kind.key",
        "identity" => "vault.import.plugins.kind.identity",
        "snippet" => "vault.import.plugins.kind.snippet",
        "group" => "vault.import.plugins.kind.group",
        _ => return "",
    })
}

impl PluginImportUi {
    pub(super) fn active(&self) -> bool {
        self.selected.is_some()
    }

    pub(crate) fn can_commit(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| p.validation_errors == 0 && p.errors.is_empty() && !p.items.is_empty())
    }

    pub(super) fn render_options<V: 'static>(
        &self,
        ui: &UiTokens,
        width: f32,
        enabled: bool,
        action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let messages = Messages::current(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!self.importers.is_empty(), |section| {
                section
                    .child(
                        div()
                            .text_center()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.muted_foreground)
                            .child(messages.text("vault.import.plugins.title")),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(if width >= 640. { 2 } else { 1 })
                            .gap(px(8.))
                            .children(self.importers.iter().map(|provider| {
                                let selector =
                                    format!("vault-import-provider-{}", provider.provider_id);
                                let trigger = action.clone();
                                let importer = provider.clone();
                                let hover = ui.muted.alpha(0.30);
                                div()
                                    .id(SharedString::from(selector.clone()))
                                    .debug_selector(move || selector.clone())
                                    .role(Role::Button)
                                    .aria_label(format!(
                                        "{} · {}",
                                        provider.title, provider.plugin_name
                                    ))
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .p(px(12.))
                                    .border_1()
                                    .border_color(ui.border.alpha(0.6))
                                    .rounded(px(12.))
                                    .when_else(
                                        enabled,
                                        |el| {
                                            el.focusable()
                                                .tab_index(0)
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(hover))
                                                .on_click(cx.listener(move |v, _, w, cx| {
                                                    trigger(
                                                        v,
                                                        VaultAction::PickPluginImport(
                                                            importer.clone(),
                                                        ),
                                                        w,
                                                        cx,
                                                    )
                                                }))
                                        },
                                        |el| el.opacity(0.5),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(8.))
                                            .bg(ui.primary.alpha(0.1))
                                            .p(px(8.))
                                            .child(
                                                Icon::new(IconName::Plug)
                                                    .size(px(20.))
                                                    .text_color(ui.primary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(14.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(provider.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .text_color(ui.muted_foreground)
                                                    .child(provider.plugin_name.clone()),
                                            ),
                                    )
                            })),
                    )
            })
            .when_some(self.error.as_ref(), |el, msg| {
                el.child(
                    div()
                        .id("vault-import-plugin-error")
                        .debug_selector(|| "vault-import-plugin-error".into())
                        .role(Role::Status)
                        .text_size(px(13.))
                        .text_color(ui.destructive)
                        .child(msg.clone()),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_active<V: 'static>(
        &self,
        ui: &UiTokens,
        action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let m = Messages::current(cx);
        let back = action.clone();
        let busy = self.preview.is_none();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(16.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(ui.border.alpha(0.6))
                    .bg(ui.muted.alpha(0.2))
                    .text_color(ui.muted_foreground)
                    .text_size(px(12.))
                    .when_some(self.selected.as_ref(), |d, provider| {
                        d.child(
                            div()
                                .truncate()
                                .child(format!("{} · {}", provider.title, provider.plugin_name)),
                        )
                    })
                    .when(busy, |d| {
                        d.child(
                            div()
                                .id("vault-import-plugin-busy")
                                .debug_selector(|| "vault-import-plugin-busy".into())
                                .role(Role::Status)
                                .child(self.progress.clone().unwrap_or_else(|| {
                                    m.text("vault.import.plugins.loading").into()
                                })),
                        )
                    })
                    .when_some(self.preview.as_ref(), |el, preview| {
                        let counts = preview.counts;
                        let kinds = [
                            ("host", counts.hosts),
                            ("identity", counts.identities),
                            ("key", counts.keys),
                            ("snippet", counts.snippets),
                            ("group", counts.groups),
                        ]
                        .into_iter()
                        .filter(|(_, count)| *count != 0)
                        .map(|(kind, count)| format!("{}: {count}", kind_label(kind, m)))
                        .collect::<Vec<_>>();
                        let count_label =
                            |key, count: usize| m.format(key, &[("count", &count.to_string())]);
                        el.child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui.foreground)
                                .child(m.text("vault.import.plugins.preview")),
                        )
                        .child(if kinds.is_empty() {
                            m.text("vault.import.plugins.empty").to_owned()
                        } else {
                            kinds.join(" · ")
                        })
                        .child(self.summary.clone())
                        .when(counts.duplicates > 0, |d| {
                            d.child(count_label(
                                "vault.import.plugins.duplicates",
                                counts.duplicates,
                            ))
                        })
                        .when(preview.validation_errors > 0, |d| {
                            d.child(div().text_color(ui.destructive).child(count_label(
                                "vault.import.plugins.validationErrors",
                                preview.validation_errors,
                            )))
                        })
                        .when(!preview.items.is_empty(), |d| {
                            let omitted_label = (preview.omitted_items > 0).then(|| {
                                count_label(
                                    "vault.import.plugins.moreItems",
                                    preview.omitted_items,
                                )
                            });
                            d.child(PluginPreviewItemsList {
                                ui: *ui,
                                m,
                                items: Rc::new(preview.items.clone()),
                                omitted_label,
                            })
                        })
                        .children(
                            preview
                                .warnings
                                .iter()
                                .map(|msg| div().text_color(rgb(0xd97706)).child(msg.clone())),
                        )
                        .children(
                            preview
                                .errors
                                .iter()
                                .map(|msg| div().text_color(ui.destructive).child(msg.clone())),
                        )
                        .when(preview.omitted_diagnostics > 0, |el| {
                            el.child(count_label(
                                "vault.import.plugins.moreDiagnostics",
                                preview.omitted_diagnostics,
                            ))
                        })
                    })
                    .when_some(self.error.as_ref(), |d, msg| {
                        d.child(div().text_color(ui.destructive).child(msg.clone()))
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        NcButton::new("vault-import-plugin-back", ui)
                            .label(m.text(if busy { "common.cancel" } else { "common.back" }))
                            .accessibility_label(m.text(if busy {
                                "common.cancel"
                            } else {
                                "common.back"
                            }))
                            .variant(netcatty_ui::prelude::NcButtonVariant::Outline)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                back(v, VaultAction::CancelPluginImport, w, cx)
                            })),
                    )
                    .when(!busy, |d| {
                        d.child(
                            NcButton::new("vault-import-plugin-commit", ui)
                                .label(m.text("vault.import.plugins.commit"))
                                .accessibility_label(m.text("vault.import.plugins.commit"))
                                .disabled(!self.can_commit())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    action(v, VaultAction::CommitPluginImport, w, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
