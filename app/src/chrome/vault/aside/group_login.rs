//! Resolve live group credentials without persisting inherited defaults.
use super::{group_protocols::*, *};
use netcatty_domain::models::HostAuthMethod;

pub(crate) fn auth_label(method: Option<HostAuthMethod>) -> &'static str {
    match method {
        Some(HostAuthMethod::Key) => "SSH Key",
        Some(HostAuthMethod::Certificate) => "Certificate",
        Some(HostAuthMethod::Password) => "Password",
        Some(HostAuthMethod::Auto) => "Automatic",
        None => "",
    }
}

pub(super) fn method(owner: gpui_kit::WindowId, draft: &GroupProtocols, cx: &App) -> String {
    let raw = UiInputRegistry::value(owner, AUTH, cx);
    if raw.is_empty() {
        auth_label(draft.inherited.auth_method.or(Some(HostAuthMethod::Auto))).to_owned()
    } else {
        raw
    }
}

pub(super) fn linked(owner: gpui_kit::WindowId, draft: &GroupProtocols, cx: &App) -> bool {
    let value = |key| UiInputRegistry::value(owner, key, cx);
    match value(KEY_GROUP_IDENTITY).as_str() {
        MANUAL => false,
        "" => {
            draft
                .inherited
                .identity_id
                .as_deref()
                .is_some_and(|id| !id.is_empty())
                && [AUTH, KEY_GROUP_USER, SSH_PASS, SSH_SAVE, KEY_FILE]
                    .into_iter()
                    .all(|key| value(key).is_empty())
                && matches!(value(KEY_PATHS).as_str(), "" | "[]")
        }
        _ => true,
    }
}

pub(super) fn select(id: &str, w: &mut Window, cx: &mut App) {
    let owner = w.window_handle().window_id();
    let draft = HostAsideInteractiveState::snapshot(owner, cx);
    let identity = draft.ssh_login_identities.iter().find(|i| i.id == id);
    if let Some(i) = identity {
        UiInputRegistry::set_value(KEY_GROUP_USER, &i.username, w, cx);
        UiInputRegistry::set_value(AUTH, i.method_label(), w, cx);
    } else if id.is_empty() || (id == MANUAL && linked(owner, &draft.group_protocols, cx)) {
        UiInputRegistry::set_value(KEY_GROUP_USER, "", w, cx);
        UiInputRegistry::set_value(AUTH, "", w, cx);
    }
    if identity.is_some() || id.is_empty() {
        for key in [SSH_PASS, SSH_SAVE, KEY_FILE, NEW_PATH] {
            UiInputRegistry::set_value(key, "", w, cx);
        }
        UiInputRegistry::set_value(KEY_PATHS, "[]", w, cx);
    }
    HostAsideInteractiveState::update(owner, cx, |s| {
        s.group_protocols.ssh_identity_edited = true;
    });
}

pub(super) fn checked(
    owner: gpui_kit::WindowId,
    key: &'static str,
    draft: &GroupProtocols,
    cx: &App,
) -> bool {
    let inherited = &draft.inherited;
    match UiInputRegistry::value(owner, key, cx).as_str() {
        "true" => true,
        "false" => false,
        _ => match key {
            KEY_GROUP_MOSH => inherited.mosh_enabled == Some(true),
            KEY_GROUP_ET => inherited.et_enabled == Some(true),
            KEY_GROUP_X11 => inherited.x11_forwarding == Some(true),
            KEY_GROUP_NETWORK => inherited.device_type.as_deref() == Some("network"),
            _ => false,
        },
    }
}

/// Keep the rendered selection separate from raw fields so inherited identities
/// are not copied into the child on save.
pub(super) fn picker(
    owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    key: &'static str,
    parent_id: Option<&str>,
    active: bool,
    cx: &App,
) -> Div {
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let parent = parent_id.filter(|s| !s.is_empty());
    let raw = UiInputRegistry::value(owner, key, cx);
    let current = if raw.is_empty() && parent.is_some() && !active {
        MANUAL.to_owned()
    } else {
        raw
    };
    let saved: Vec<_> = if key == KEY_GROUP_IDENTITY {
        draft
            .ssh_login_identities
            .iter()
            .map(|i| (i.id.clone(), i.label.clone()))
            .collect()
    } else {
        draft.group_protocols.password_identities.clone()
    };
    let missing = msg.text("hostDetails.identity.missing");
    let inherited = msg.text("vault.groups.details.inherited");
    let parent_label = parent
        .map(|id| {
            let label = saved
                .iter()
                .find(|i| i.0 == id)
                .map(|i| i.1.as_str())
                .unwrap_or(missing);
            format!("{label} ({inherited})")
        })
        .unwrap_or_else(|| inherited.to_string());
    let mut options = vec![
        (String::new(), parent_label),
        (
            MANUAL.to_owned(),
            msg.text("hostDetails.companion.credentials.manual")
                .to_owned(),
        ),
    ];
    options.extend(saved);
    if !options.iter().any(|(id, _)| id == &current) {
        options.push((current.clone(), missing.to_owned()));
    }
    let choose = move |id: &str, w: &mut Window, cx: &mut App| {
        select_protocol_identity(key, id, w, cx);
        UiInputRegistry::set_value(key, id, w, cx);
        HostAsideInteractiveState::update(owner, cx, |s| s.open_menu = None);
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap_1()
        .child(div().flex_1().min_w_0().child(host_choice(
            key,
            32.,
            current,
            options,
            ui,
            move |id, w, cx| choose(id.as_ref(), w, cx),
        )))
        .when(active, |row| {
            row.child(
                NcButton::new("group-unlink-identity", ui)
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::IconSm)
                    .icon(IconName::X)
                    .on_click(move |_, w, cx| choose(MANUAL, w, cx)),
            )
        })
}
