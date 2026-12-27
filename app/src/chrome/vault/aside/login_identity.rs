use super::*;
use netcatty_domain::models::{IdentityAuthMethod, SyncPayload};
use netcatty_ui::controls::{NcCombobox, NcComboboxOption};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLoginIdentity {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) username: String,
    pub(super) domain: Option<String>,
    method: IdentityAuthMethod,
    pub(super) has_password: bool,
    key_label: Option<String>,
}
pub(crate) fn choices(data: &SyncPayload) -> Vec<SavedLoginIdentity> {
    data.identities
        .iter()
        .map(|i| SavedLoginIdentity {
            id: i.id.clone(),
            label: i.label.clone(),
            username: i.username.clone(),
            domain: i.domain.clone(),
            method: i.auth_method,
            has_password: i.password.as_ref().is_some_and(|p| !p.is_empty())
                || i.extras
                    .get("gpuiIdentityPassword")
                    .and_then(|v| v.as_bool())
                    == Some(true),
            key_label: i
                .key_id
                .as_deref()
                .and_then(|id| data.keys.iter().find(|k| k.id == id))
                .map(|k| k.label.clone()),
        })
        .collect()
}
impl SavedLoginIdentity {
    pub(super) fn matches(&self,query:&str,password_only:bool)->bool {
        (!password_only || self.method==IdentityAuthMethod::Password || self.has_password)
        && (self.label.to_lowercase().contains(query)||self.username.to_lowercase().contains(query)||self.domain.as_ref().is_some_and(|s|s.to_lowercase().contains(query)))
    }
    pub(super) fn method_label(&self) -> &'static str {
        match self.method {
            IdentityAuthMethod::Password => "Password",
            IdentityAuthMethod::Key => "SSH Key",
            IdentityAuthMethod::Certificate => "Certificate",
        }
    }
    pub(super) fn option(&self, m: netcatty_ui::i18n::Messages) -> NcComboboxOption {
        let method = m.text(match self.method {
            IdentityAuthMethod::Password => "keychain.identity.method.passwordOnly",
            IdentityAuthMethod::Key => "hostDetails.credential.key",
            IdentityAuthMethod::Certificate => "hostDetails.credential.certificate",
        });
        let display=self.domain.as_deref().filter(|d|!d.is_empty()).map(|d|format!("{d}\\{}",self.username)).unwrap_or_else(||self.username.clone());
        let summary = [
            Some(display.as_str()).filter(|v| !v.is_empty()),
            self.has_password.then_some("******"),
            self.key_label.as_deref().filter(|v| !v.is_empty()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let detail = if summary.is_empty() {
            method.to_string()
        } else {
            format!("{method} - {}", summary.join(", "))
        };
        NcComboboxOption::new(self.id.clone(), self.label.clone())
            .icon(IconName::User)
            .sublabel(detail)
    }
}
pub(super) fn render(input_owner: gpui_kit::WindowId,
    aside: &HostAsideView<'_>,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &App,
) -> AnyElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let username = aside.username_input.clone();
    if let Some(id) = draft
        .selected_identity_id
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let saved = draft.ssh_login_identities.iter().find(|i| i.id == id);
        let label = saved
            .map(|i| i.label.clone())
            .unwrap_or_else(|| messages.text("hostDetails.identity.missing").to_string());
        let text = draft.effective_login_username.clone();
        return div()
            .id("host-login-linked-identity")
            .debug_selector(|| "host-login-linked-identity".into())
            .h(px(40.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(ui.border.alpha(0.7))
            .bg(ui.secondary.alpha(0.6))
            .child(
                Icon::new(IconName::User)
                    .size(px(16.))
                    .text_color(ui.muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                div()
                    .id("host-login-unlink-hint")
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(messages.text("common.clear"))
                            .build(w, cx)
                    })
                    .child(
                        NcButton::new("host-login-unlink-identity", ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .icon(IconName::X)
                            .on_click(move |_, w, cx| {
                                if username.read(cx).value().trim().is_empty() && !text.is_empty() {
                                    username.update(cx, |s, cx| s.set_value(text.clone(), w, cx));
                                }
                                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                                    s.selected_identity_id = Some(String::new());
                                    s.selected_identity_label = None;
                                    s.open_menu = None;
                                    s.credential_picker.clear_selected_key();
                                    s.login_method = s.unlinked_login_method;
                                });
                            }),
                    ),
            )
            .into_any_element();
    }
    if draft.ssh_login_identities.is_empty() {
        return NcInput::new(&username, ui)
            .size(NcInputSize::HostField)
            .into_any_element();
    }
    let query = username.read(cx).value().trim_matches(netcatty_domain::collation::js_whitespace).to_lowercase();
    let filtered: Vec<_> = draft
        .ssh_login_identities
        .iter()
        .filter(|i| {
            i.label.to_lowercase().contains(&query) || i.username.to_lowercase().contains(&query)
        })
        .take(6)
        .collect();
    let open = draft.open_menu == Some(AsideOpenMenu::Identity) && !filtered.is_empty();
    let options = filtered.iter().map(|i| i.option(messages)).collect();
    let pass = aside.password_input.clone();
    let focus = username.clone();
    NcCombobox::new("host-login-username", &username, options, ui)
        .height(40.)
        .option_icon_badge(rgb(netcatty_ui::tokens::GREEN_500).into())
        .suggestions(messages.text("hostDetails.identity.suggestions"))
        .clearable(false)
        .open(open)
        // Label and username are already matched independently above.
        .searching(false)
        .active_index(draft.identity_active_row)
        .on_active_change(move |i, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| s.identity_active_row = i)
        })
        .on_open_change(move |open, w, cx| {
            if open {
                let handle = focus.read(cx).focus_handle(cx);
                w.focus(&handle, cx);
            }
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                s.open_menu = open.then_some(AsideOpenMenu::Identity);
                s.identity_active_row = -1;
            });
        })
        .on_select(move |id, w, cx| {
            let Some(i) = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                .ssh_login_identities
                .into_iter()
                .find(|i| i.id == id.as_str())
            else {
                return;
            };
            username.update(cx, |s, cx| s.set_value(i.username.clone(), w, cx));
            pass.update(cx, |s, cx| s.set_value("", w, cx));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                s.login_method = i.method_label();
                s.unlinked_login_method = i.method_label();
                s.effective_login_username = i.username;
                s.selected_identity_label = Some(i.label);
                s.selected_identity_id = Some(i.id);
                s.credential_picker = SshCredentialPickerState::default();
                s.selected_key_label = None;
                s.open_menu = None;
            });
        })
        .into_any_element()
}
