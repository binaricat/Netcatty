use super::*;
use netcatty_ui::i18n::Messages;

pub(crate) const USERNAME: &str = "serial-aside.username";
pub(crate) const PASSWORD: &str = "serial-aside.password";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PasswordEdit {
    #[default]
    Unchanged,
    Typed,
    Removed,
}

pub(crate) fn register(window: &mut Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    let messages = Messages::current(cx);
    UiInputRegistry::ensure(USERNAME, "", messages.text("serial.field.username"), window, cx);
    UiInputRegistry::ensure_masked(PASSWORD, "", messages.text("serial.field.password"), window, cx);
    UiInputRegistry::on_input_change(PASSWORD, window, cx, move |field, cx| {
        let nonempty = !field.read(cx).value().is_empty();
        HostAsideInteractiveState::update(owner, cx, |draft| {
            if nonempty || draft.serial_password_edit != PasswordEdit::Removed {
                draft.serial_password_edit = PasswordEdit::Typed;
            }
        });
    });
}

fn action(id: &'static str, label: &'static str, icon: IconName, size: f32, ui: &UiTokens) -> Stateful<Div> {
    let foreground = ui.foreground;
    div().id(id).debug_selector(move || id.to_owned())
        .role(Role::Button).aria_label(label).focusable().tab_index(0)
        .flex().items_center().justify_center().p(px(4.))
        .rounded(px(RADIUS_SM)).cursor_pointer().text_color(ui.muted_foreground)
        .hover(move |style| style.text_color(foreground))
        .child(Icon::new(icon).size(px(size)))
}

pub(super) fn section(owner: WindowId, draft: &HostAsideInteractiveState, ui: &UiTokens, cx: &App) -> Div {
    let m = Messages::current(cx);
    let username = m.text("serial.field.username");
    let password = m.text("serial.field.password");
    let row = div().w_full().flex().flex_col().gap(px(8.))
        .child(super::serial_label().font_weight(FontWeight::MEDIUM).child(username))
        .child(NcRegisteredInput::new(USERNAME, "", username, ui).aria_label(username));
    let Some(input) = UiInputRegistry::input(owner, PASSWORD, cx) else { return row; };

    let masked = input.read(cx).context_menu_capabilities().is_masked();
    let (label, icon) = if masked {
        (m.text("hostDetails.password.show"), IconName::Eye)
    } else {
        (m.text("hostDetails.password.hide"), IconName::EyeOff)
    };
    let reveal = input.clone();
    let toggle = action("serial-password-toggle", label, icon, 16., ui)
        .on_click(move |_, window, cx| {
            reveal.update(cx, |field, cx| field.toggle_masked(window, cx));
            cx.refresh_windows();
        });
    let clear = m.text("serial.field.clearPassword");
    let show_clear = draft.serial_password_present || !input.read(cx).value().is_empty();

    row.child(div().relative().w_full()
        .debug_selector(|| "serial-password-field".into())
        .child(NcInput::new(&input, ui).right_padding(px(64.)).aria_label(password))
        .child(div().absolute().top_0().right(px(8.)).h_full().flex().items_center().gap(px(2.))
            .when(show_clear, |actions| actions.child(action("serial-password-clear", clear, IconName::X, 14., ui)
                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(clear).build(w, cx))
                .on_click(move |_, window, cx| {
                    UiInputRegistry::set_value(PASSWORD, "", window, cx);
                    HostAsideInteractiveState::update(owner, cx, |draft| {
                        draft.serial_password_edit = PasswordEdit::Removed;
                    });
                })))
            .child(toggle)))
        .child(super::serial_hint().text_color(ui.muted_foreground).child(m.text("serial.field.autoLoginDesc")))
}
