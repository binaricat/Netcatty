use super::*;
use gpui_kit::component::input::InputEvent;
use netcatty_ui::controls::COMBOBOX_INITIAL_RENDER_LIMIT;

struct PickerState {
    input: Entity<InputState>,
    open: bool,
    searching: bool,
    active: isize,
    scroll: ScrollHandle,
    start: usize,
    limit: usize,
    _changes: Subscription,
}

impl PickerState {
    fn reset_list(&mut self) {
        self.active = -1;
        self.start = 0;
        self.limit = COMBOBOX_INITIAL_RENDER_LIMIT;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum GroupField {
    Host,
    Local,
    Serial,
    Move,
    Parent,
}

#[derive(IntoElement)]
pub(in crate::chrome::vault) struct GroupPicker {
    id: &'static str,
    selected: String,
    groups: Vec<String>,
    ui: UiTokens,
    field: GroupField,
    select: Box<dyn Fn(VaultAction, &mut Window, &mut App)>,
}

impl GroupPicker {
    pub(super) fn parent(selected: String, groups: Vec<String>, ui: UiTokens) -> Self {
        Self {
            id: KEY_GROUP_PARENT,
            selected,
            groups,
            ui,
            field: GroupField::Parent,
            select: Box::new(|action, window, cx| {
                if let VaultAction::SelectAsideGroup(path) = action {
                    let owner = window.window_handle().window_id();
                    UiInputRegistry::set_value(KEY_GROUP_PARENT, &path, window, cx);
                    HostAsideInteractiveState::update(owner, cx, |s| {
                        s.group_protocols.inherited = netcatty_domain::host_tree::inherited_group_config(
                            &path, &s.group_protocols.group_choices,
                        );
                    });
                    protocol_hints::refresh_group(window, cx);
                }
            }),
        }
    }

    pub(in crate::chrome::vault) fn move_hosts(
        owner: gpui_kit::WindowId,
        selected: String,
        groups: Vec<String>,
        ui: UiTokens,
    ) -> Self {
        Self {
            id: "vault-move-target",
            selected,
            groups,
            ui,
            field: GroupField::Move,
            select: Box::new(move |action, _, cx| {
                if let VaultAction::SelectAsideGroup(path) = action {
                    crate::chrome::vault::VaultUiOverlayState::update(owner, cx, |s| {
                        if let Some(dialog) = &mut s.move_hosts {
                            dialog.target_group = path;
                        }
                    });
                }
            }),
        }
    }


    pub(super) fn new<V: 'static>(
        field: GroupField,
        selected: &str,
        groups: &[String],
        ui: &UiTokens,
        action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
        cx: &Context<V>,
    ) -> Self {
        let view = cx.entity().downgrade();
        Self {
            id: match field {
                GroupField::Host => "host-aside-group",
                GroupField::Local => "local-shell-group",
                GroupField::Serial => "serial-aside-group",
                GroupField::Move => "vault-move-target",
                GroupField::Parent => KEY_GROUP_PARENT,
            },
            selected: selected.to_owned(),
            groups: groups.to_owned(),
            ui: *ui,
            field,
            select: Box::new(move |a, w, cx| {
                let _ = view.update(cx, |v, cx| action(v, a, w, cx));
            }),
        }
    }
}

impl RenderOnce for GroupPicker {
    fn render(mut self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = netcatty_ui::i18n::Messages::current(cx);
        let moving = self.field == GroupField::Move;
        let parent = self.field == GroupField::Parent;
        if !moving && !parent && self.field != GroupField::Host && !self.selected.is_empty() && !self.groups.contains(&self.selected) {
            self.groups.push(self.selected.clone());
        }
        let mut options: Vec<_> = self
            .groups
            .into_iter()
            .map(|path| {
                if let Some((_, leaf)) = path.rsplit_once('/').filter(|_| self.field == GroupField::Host) {
                    NcComboboxOption::new(path.clone(), leaf.to_owned()).sublabel(path)
                } else {
                    NcComboboxOption::new(path.clone(), path)
                }
            })
            .collect();
        if parent {
            options.insert(0, NcComboboxOption::new("", m.text("vault.groups.details.none")));
        } else if moving {
            options.insert(0, NcComboboxOption::new("", m.text("vault.hosts.allHosts")));
        }
        let label = options
            .iter()
            .find(|o| o.value == self.selected)
            .map(|o| o.label.to_string())
            .unwrap_or_else(|| self.selected.clone());
        let placeholder = if parent {
            "vault.groups.details.parentGroup"
        } else if moving {
            "vault.hosts.allHosts"
        } else if self.field != GroupField::Host {
            "hostDetails.selectGroup"
        } else {
            "hostDetails.group.placeholder"
        };
        let picker = w.use_keyed_state((ElementId::from(self.id), "picker-state"), cx, |w, cx| {
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(label.clone())
                    .placeholder(m.text(placeholder))
            });
            let changes = cx.subscribe(&input, |p: &mut PickerState, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    p.open = true;
                    p.searching = true;
                    p.reset_list();
                    cx.notify();
                }
            });
            PickerState {
                input,
                open: false,
                searching: false,
                active: -1,
                scroll: ScrollHandle::new(),
                start: 0,
                limit: COMBOBOX_INITIAL_RENDER_LIMIT,
                _changes: changes,
            }
        });
        let state = picker.read(cx);
        let input = state.input.clone();
        if !state.open && input.read(cx).value().as_str() != label {
            input.update(cx, |i, cx| i.set_value(label, w, cx));
        }
        let state = picker.read(cx);
        let set_window = picker.clone();
        let set_open = picker.clone();
        let set_active = picker.clone();
        let commit = std::rc::Rc::new(self.select);
        let create = commit.clone();
        let clear = commit.clone();
        let clear_field = input.clone();
        let combo = NcCombobox::new(self.id, &input, options, &self.ui);
        let combo = if parent {
            combo.height(40.).clearable(false).aria_label(m.text(placeholder))
        } else if moving {
            combo.in_dialog().clearable(false).aria_label(m.text("hostDetails.group.placeholder"))
        } else {
            combo
        };
        combo
            .selected(self.selected)
            .input_text(input.read(cx).value().to_string())
            .searching(state.searching)
            .open(state.open)
            .allow_create(!moving && !parent)
            .create_text(m.text("hostDetails.createGroup").to_owned())
            .active_index(state.active)
            .window(state.start, state.limit)
            .scroll_window(&state.scroll, move |(start, limit), _, cx| {
                set_window.update(cx, |s, cx| {
                    s.start = start;
                    s.limit = limit;
                    cx.notify();
                })
            })
            .on_active_change(move |idx, _, cx| {
                set_active.update(cx, |s, cx| {
                    if s.active != idx {
                        s.active = idx;
                        cx.notify();
                    }
                })
            })
            .on_open_change(move |open, w, cx| {
                set_open.update(cx, |s, cx| {
                    if open {
                        s.input.read(cx).focus_handle(cx).focus(w, cx);
                    }
                    s.open = open;
                    s.searching = false;
                    s.reset_list();
                    cx.notify();
                })
            })
            .on_select(move |val, w, cx| {
                commit(VaultAction::SelectAsideGroup(val.to_string()), w, cx)
            })
            .on_create(move |val, w, cx| {
                create(
                    if self.field != GroupField::Host {
                        VaultAction::SelectAsideGroup(val.to_string())
                    } else {
                        VaultAction::CreateAsideGroup(val.to_string())
                    },
                    w,
                    cx,
                )
            })
            .on_clear(move |_, w, cx| {
                clear_field.update(cx, |i, cx| i.set_value("", w, cx));
                clear_field.read(cx).focus_handle(cx).focus(w, cx);
                clear(VaultAction::SelectAsideGroup(String::new()), w, cx);
            })
    }
}
