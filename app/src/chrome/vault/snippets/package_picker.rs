use super::*;
use crate::chrome::vault::known_hosts::LiveTextCallback;
use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_ui::controls::{NcCombobox, NcComboboxOption};

struct PickerState {
    input: Entity<InputState>,
    open: bool,
    searching: bool,
    active: isize,
    _subscription: Subscription,
}

#[derive(IntoElement)]
pub(super) struct PackagePicker {
    pub key: String,
    pub selected: String,
    pub options: Vec<String>,
    pub ui: UiTokens,
    pub on_select: LiveTextCallback,
}

impl SnippetsState {
    pub(super) fn package_choices(&self) -> Vec<String> {
        let mut paths = BTreeSet::new();
        for path in self
            .packages
            .iter()
            .map(String::as_str)
            .chain(self.items.iter().map(|item| item.package_path.as_str()))
        {
            paths.extend(get_snippet_package_ancestors(path));
        }
        let mut paths: Vec<_> = paths.into_iter().collect();
        paths.sort_by(|a, b| {
            a.matches('/')
                .count()
                .cmp(&b.matches('/').count())
                .then_with(|| netcatty_domain::collation::compare(a, b))
        });
        paths
    }

    pub(super) fn new_package_path(&self, raw: &str) -> Option<String> {
        let name = raw.trim().strip_suffix('/').unwrap_or(raw.trim());
        let relative = name.strip_prefix('/').unwrap_or(name);
        if !relative.split('/').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        }) {
            return None;
        }
        let full = match self.selected_package.as_deref() {
            Some(parent) if !parent.is_empty() => format!("{parent}/{relative}"),
            _ => name.to_owned(),
        };
        let key = full.to_lowercase();
        (!self.packages.iter().any(|p| p.to_lowercase() == key)).then_some(full)
    }
}

impl RenderOnce for PackagePicker {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let messages = Messages::current(cx);
        let picker = w.use_keyed_state(SharedString::from(self.key), cx, |w, cx| {
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(self.selected.clone())
                    .placeholder(messages.text("snippets.field.packagePlaceholder"))
            });
            let subscription = cx.subscribe(&input, |p: &mut PickerState, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    p.open = true;
                    p.searching = true;
                    p.active = -1;
                    cx.notify();
                }
            });
            PickerState {
                input,
                open: false,
                searching: false,
                active: -1,
                _subscription: subscription,
            }
        });
        let input = picker.read(cx).input.clone();
        if !picker.read(cx).open && input.read(cx).value().as_str() != self.selected {
            input.update(cx, |i, cx| i.set_value(self.selected.clone(), w, cx));
        }
        let state = picker.read(cx);
        let active = picker.clone();
        let open = picker.clone();
        let select = self.on_select;
        let create = select.clone();
        let clear = select.clone();
        let options = self
            .options
            .into_iter()
            .map(|p| match p.rsplit_once('/') {
                Some((_, name)) => NcComboboxOption::new(p.clone(), name.to_owned()).sublabel(p),
                None => NcComboboxOption::new(p.clone(), p),
            })
            .collect();
        NcCombobox::new("snippet-package", &input, options, &self.ui)
            .icon(IconName::Package)
            .aria_label(messages.text("snippets.field.package"))
            .selected(self.selected)
            .input_text(input.read(cx).value().to_string())
            .allow_create(true)
            .create_text(messages.text("snippets.field.createPackage"))
            .searching(state.searching)
            .open(state.open)
            .active_index(state.active)
            .on_active_change(move |index, _, cx| {
                active.update(cx, |p, cx| {
                    if p.active != index {
                        p.active = index;
                        cx.notify();
                    }
                })
            })
            .on_open_change(move |next, w, cx| {
                open.update(cx, |p, cx| {
                    if next {
                        p.input.read(cx).focus_handle(cx).focus(w, cx);
                    }
                    p.open = next;
                    p.searching = false;
                    p.active = -1;
                    cx.notify();
                })
            })
            .on_select(move |val, w, cx| select(val.to_string(), w, cx))
            .on_create(move |val, w, cx| create(val.to_string(), w, cx))
            .on_clear(move |_, w, cx| clear(String::new(), w, cx))
    }
}

#[::core::prelude::v1::test]
fn snippet_draft_package_choices_include_implicit_ancestors_and_more_than_six_rows() {
    let mut s = SnippetsState::default();
    s.packages = (0..8).map(|n| format!("Ops/Web/site-{n}")).collect();
    let paths = s.package_choices();
    assert_eq!(paths.len(), 10);
    assert_eq!(&paths[..2], ["Ops", "Ops/Web"]);
    assert_eq!(paths.last().unwrap(), "Ops/Web/site-7");
}

#[derive(IntoElement)]
pub(super) struct NewPackageInput {
    pub key: String,
    pub input: VaultLiveInput,
}

impl RenderOnce for NewPackageInput {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let mounted = UiInputRegistry::contains(w.window_handle().window_id(), &self.key, cx);
        let input = RenderOnce::render(self.input, w, cx).into_any_element();
        if !mounted {
            UiInputRegistry::focus(&self.key, w, cx);
        }
        input
    }
}
