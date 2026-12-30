use super::{NcDialog, SftpAction};
use gpui_kit::*;
use std::rc::Rc;

pub(super) type DialogDispatch = Rc<dyn Fn(SftpAction, &mut Window, &mut App)>;

pub(super) enum Control {
    Button(SftpAction),
    Checkbox(SftpAction),
    Disabled,
}

struct FocusState<const N: usize> {
    controls: [FocusHandle; N],
    active_item: Option<SharedString>,
}

pub(super) struct DialogFocus<const N: usize> {
    controls: [FocusHandle; N],
}

impl<const N: usize> DialogFocus<N> {
    pub(super) fn open(
        key: impl Into<ElementId>,
        initial: usize,
        active_item: Option<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key: ElementId = key.into();
        let saved = window.use_keyed_state(key, cx, |window, cx| {
            let previous = window.focused(cx);
            let controls: [FocusHandle; N] = std::array::from_fn(|_| cx.focus_handle());
            controls[initial].focus(window, cx);
            cx.on_release_in(window, move |state: &mut FocusState<N>, window, cx| {
                if let Some(previous) = &previous {
                    if previous.is_rendered(window)
                        && (window.focused(cx).is_none()
                            || state.controls.iter().any(|focus| focus.is_focused(window)))
                    {
                        previous.focus(window, cx);
                    }
                }
            })
            .detach();
            FocusState {
                controls,
                active_item: active_item.clone(),
            }
        });

        let controls = saved.read(cx).controls.clone();
        if saved.read(cx).active_item != active_item {
            saved.update(cx, |state, _| state.active_item = active_item);
            controls[initial].focus(window, cx);
        }
        Self { controls }
    }

    pub(super) fn control(&self, index: usize) -> &FocusHandle {
        &self.controls[index]
    }

    pub(super) fn bind(
        &self,
        dialog: NcDialog,
        controls: [Control; N],
        dispatch: DialogDispatch,
    ) -> NcDialog {
        let focus = self.controls.clone();
        let close = N - 1;
        let dismiss = match &controls[close] {
            Control::Button(action) => Some(action.clone()),
            _ => None,
        };
        let click_dismiss = dismiss.clone();
        let click_dispatch = dispatch.clone();
        dialog
            .confirm_keyboard(&self.controls[close], move |event, window, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                let index = focus
                    .iter()
                    .position(|handle| handle.is_focused(window))
                    .unwrap_or(close);
                match stroke.key.as_str() {
                    "tab" => {
                        let next = (1..=N)
                            .map(|offset| {
                                if stroke.modifiers.shift {
                                    (index + N - offset) % N
                                } else {
                                    (index + offset) % N
                                }
                            })
                            .find(|&idx| !matches!(controls[idx], Control::Disabled))
                            .unwrap_or(close);
                        focus[next].focus(window, cx);
                    }
                    "escape" => {
                        if let Some(action) = &dismiss {
                            dispatch(action.clone(), window, cx);
                        }
                    }
                    "enter" => {
                        if let Control::Button(action) = &controls[index] {
                            dispatch(action.clone(), window, cx);
                        }
                    }
                    "space" => {
                        if let Control::Button(action) | Control::Checkbox(action) =
                            &controls[index]
                        {
                            dispatch(action.clone(), window, cx);
                        }
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_dismiss(move |window, cx| {
                if let Some(action) = &click_dismiss {
                    click_dispatch(action.clone(), window, cx);
                }
            })
    }
}
