use super::*;
use gpui_kit::component::input::InputEvent;
use netcatty_ui::controls::{NcCombobox, NcComboboxOption};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupMode {
    #[default]
    Preserve,
    Existing,
    New,
}

pub struct DestinationForm {
    pub mode: GroupMode,
    pub existing: Entity<InputState>,
    pub new_group: Entity<InputState>,
    pub moba_password: Entity<InputState>,
}

impl DestinationForm {
    pub fn new(w: &mut Window, cx: &mut App) -> Self {
        let m = Messages::current(cx);
        Self {
            mode: GroupMode::Preserve,
            existing: cx.new(|cx| {
                InputState::new(w, cx).placeholder(m.text("vault.import.destination.existing"))
            }),
            new_group: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(m.text("vault.import.destination.newPlaceholder"))
            }),
            moba_password: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(m.text("vault.import.mobaxterm.masterPasswordPlaceholder"))
                    .masked(true)
            }),
        }
    }
    pub fn reset(&mut self, groups: &[HostGroup], w: &mut Window, cx: &mut App) {
        self.mode = GroupMode::Preserve;
        self.moba_password
            .update(cx, |s, cx| s.set_value("", w, cx));
        self.new_group.update(cx, |s, cx| s.set_value("", w, cx));
        self.prefill(groups, w, cx);
    }
    fn prefill(&self, groups: &[HostGroup], w: &mut Window, cx: &mut App) {
        let group = groups
            .iter()
            .find(|g| !g.path.is_empty())
            .map(|g| g.path.clone())
            .unwrap_or_default();
        let key = if group.is_empty() {
            "vault.import.destination.noGroups"
        } else {
            "vault.import.destination.existing"
        };
        let hint = Messages::current(cx).text(key);
        self.existing.update(cx, |s, cx| {
            s.set_placeholder(hint, w, cx);
            s.set_value(group, w, cx);
        });
    }
    pub fn set_mode(
        &mut self,
        mode: GroupMode,
        groups: &[HostGroup],
        w: &mut Window,
        cx: &mut App,
    ) {
        self.mode = mode;
        if mode == GroupMode::Existing && self.existing.read(cx).value().is_empty() {
            self.prefill(groups, w, cx);
        }
    }
    pub(super) fn summary(&self, groups: &[HostGroup], msg: Messages, cx: &App) -> String {
        match self.mode {
            GroupMode::Preserve => msg.text("vault.import.destination.preserve").into(),
            GroupMode::New => {
                let value = self.new_group.read(cx).value();
                if value.trim().is_empty() {
                    msg.text("vault.import.destination.new").into()
                } else {
                    value.trim().into()
                }
            }
            GroupMode::Existing if self.valid(groups, cx) => {
                self.existing.read(cx).value().to_string()
            }
            GroupMode::Existing => msg.text("vault.import.destination.existing").into(),
        }
    }
    pub fn selected(&self, cx: &App) -> Option<String> {
        let input = match self.mode {
            GroupMode::Preserve => return None,
            GroupMode::New => &self.new_group,
            GroupMode::Existing => &self.existing,
        };
        netcatty_domain::importers::import_group_name(&input.read(cx).value())
    }
    pub fn valid(&self, groups: &[HostGroup], cx: &App) -> bool {
        match self.mode {
            GroupMode::Preserve => true,
            GroupMode::New => self.selected(cx).is_some(),
            GroupMode::Existing => self.selected(cx).is_some_and(|name| {
                self.existing.read(cx).value().as_str() == name
                    && groups.iter().any(|g| g.path == name)
            }),
        }
    }
    pub(super) fn controls<V: 'static>(
        &self,
        groups: &[HostGroup],
        ui: &UiTokens,
        width: f32,
        action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let msg = Messages::current(cx);
        let mut content = div().flex().flex_col().gap(px(12.));
        let controls = [
            (
                GroupMode::Preserve,
                "preserve",
                "vault.import.destination.preserve",
            ),
            (
                GroupMode::Existing,
                "existing",
                "vault.import.destination.existing",
            ),
            (GroupMode::New, "new", "vault.import.destination.new"),
        ];
        content = content.child(
            div()
                .grid()
                .grid_cols(if width < 640. { 1 } else { 3 })
                .gap(px(8.))
                .children(controls.into_iter().map(|(mode, id, key)| {
                    let trigger = action.clone();
                    let selected = self.mode == mode;
                    let fg = ui.foreground;
                    let icon = match mode {
                        GroupMode::Preserve => IconName::FolderTree,
                        GroupMode::Existing => IconName::FolderOpen,
                        GroupMode::New => IconName::FolderPlus,
                    };
                    let selector = format!("vault-import-group-{id}");
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(msg.text(key))
                        .aria_selected(selected)
                        .focusable()
                        .tab_index(0)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(10.))
                        .border_1()
                        .rounded(px(10.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .border_color(if selected {
                            ui.primary
                        } else {
                            ui.border.alpha(0.6)
                        })
                        .bg(if selected {
                            ui.primary.alpha(0.1)
                        } else {
                            ui.background
                        })
                        .text_color(if selected { fg } else { ui.muted_foreground })
                        .hover(move |s| s.text_color(fg))
                        .child(Icon::new(icon).size(px(16.)).text_color(if selected {
                            ui.primary
                        } else {
                            ui.muted_foreground
                        }))
                        .child(div().text_center().child(msg.text(key)))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            trigger(v, VaultAction::SetImportGroupMode(mode), w, cx)
                        }))
                })),
        );
        if self.mode == GroupMode::New {
            content = content.child(
                div()
                    .id("vault-import-new-name")
                    .debug_selector(|| "vault-import-new-name".into())
                    .child(
                        NcInput::new(&self.new_group, ui)
                            .size(NcInputSize::HostField)
                            .height(px(36.))
                            .aria_label(msg.text("vault.import.destination.new")),
                    ),
            );
        }
        if self.mode == GroupMode::Existing {
            let trigger = action.clone();
            content = content.child(ExistingGroups {
                input: self.existing.clone(),
                options: matching_groups(groups, &self.existing.read(cx).value()),
                ui: *ui,
                on_select: Box::new(cx.listener(move |v, value: &String, w, cx| {
                    trigger(v, VaultAction::SelectImportGroup(value.clone()), w, cx)
                })),
            });
        }
        let done = action.clone();
        content
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    // Electron's datalist occupies one additional space-y-3 gap.
                    .pt(px(if self.mode == GroupMode::Existing {
                        24.
                    } else {
                        12.
                    }))
                    .child(
                        div()
                            .id("vault-import-destination-back")
                            .debug_selector(|| "vault-import-destination-back".into())
                            .role(Role::Button)
                            .aria_label(msg.text("common.back"))
                            .focusable()
                            .tab_index(0)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(ui.muted_foreground)
                            .cursor_pointer()
                            .child(msg.text("common.back"))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                action(v, VaultAction::SetImportStep(ImportStep::Formats), w, cx)
                            })),
                    )
                    .when(self.mode != GroupMode::Preserve, |row| {
                        row.child(
                            NcButton::new("vault-import-destination-done", ui)
                                .size(netcatty_ui::prelude::NcButtonSize::Sm)
                                .disabled(!self.valid(groups, cx))
                                .label(msg.text("vault.import.destination.done"))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    done(v, VaultAction::SetImportStep(ImportStep::Formats), w, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn matching_groups(groups: &[HostGroup], query: &str) -> Vec<NcComboboxOption> {
    let query = query.trim().to_lowercase();
    groups
        .iter()
        .filter(|g| {
            !g.path.is_empty() && (query.is_empty() || g.path.to_lowercase().contains(&query))
        })
        .take(50)
        .map(|g| NcComboboxOption::new(g.path.clone(), g.path.clone()))
        .collect()
}

struct Suggestions {
    open: bool,
    active: isize,
    _changes: Subscription,
}

#[derive(IntoElement)]
struct ExistingGroups {
    input: Entity<InputState>,
    options: Vec<NcComboboxOption>,
    ui: UiTokens,
    on_select: Box<dyn Fn(&String, &mut Window, &mut App)>,
}

impl RenderOnce for ExistingGroups {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("vault-import-suggestions", cx, |_, cx| {
            let changes = cx.subscribe(&self.input, |s: &mut Suggestions, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    s.open = true;
                    s.active = -1;
                    cx.notify();
                }
            });
            Suggestions {
                open: false,
                active: -1,
                _changes: changes,
            }
        });
        let active = state.clone();
        let messages = Messages::current(cx);
        let input = self.input;
        let query = input.read(cx).value().to_string();
        let shown = state.read(cx);
        let open = shown.open && !self.options.is_empty();
        NcCombobox::new("vault-import-existing", &input, self.options, &self.ui)
            .in_dialog()
            .height(36.)
            .clearable(false)
            .chevron_on_focus()
            .aria_label(messages.text("vault.import.destination.existing"))
            .empty_text(messages.text("vault.import.destination.noGroups"))
            .selected(query.clone())
            .input_text(query)
            .open(open)
            .active_index(shown.active)
            .on_active_change(move |ix, _, cx| {
                active.update(cx, |s, cx| {
                    s.active = ix;
                    cx.notify();
                })
            })
            .on_open_change(move |open, w, cx| {
                state.update(cx, |s, cx| {
                    if open {
                        input.read(cx).focus_handle(cx).focus(w, cx);
                    }
                    s.open = open;
                    s.active = -1;
                    cx.notify();
                })
            })
            .on_select(move |value, w, cx| (self.on_select)(&value.to_string(), w, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn suggestions_trim_and_filter_before_limiting_in_source_order() {
        let groups: Vec<_> = (0..115)
            .map(|i| HostGroup {
                path: format!("{}/{i}", if i % 2 == 0 { "West" } else { "East" }),
                name: i.to_string(),
                default_expanded: false,
                hosts: vec![],
            })
            .collect();
        let matches = matching_groups(&groups, "  EaSt/ ");
        assert_eq!(matches.len(), 50);
        assert_eq!(matches[0].value.as_str(), "East/1");
        assert_eq!(matches[49].value.as_str(), "East/99");
        assert_eq!(
            matching_groups(&groups, "east/113")[0].value.as_str(),
            "East/113"
        );
        assert_eq!(matching_groups(&groups, " ").len(), 50);
    }
}
