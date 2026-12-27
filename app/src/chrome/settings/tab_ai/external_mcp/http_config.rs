use super::*;

pub(in crate::chrome::settings) struct HttpError {
    pub(super) message: String,
    pub(super) retryable: bool,
    pub(super) field: Option<&'static str>,
}

pub(super) const PORT: &str = "settings.ai.external-mcp.port";
pub(super) const BIND: &str = "settings.ai.external-mcp.bind";
pub(super) const HOST: &str = "settings.ai.external-mcp.host";

pub(super) fn open_http(
    v: &mut SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(runtime) = &v.settings_runtime else {
        return;
    };
    let saved = runtime.http_preferences();
    let mut subscriptions = Vec::new();
    for (field, value) in [
        (PORT, saved.port.to_string()),
        (BIND, runtime.http_listen_draft(&saved)),
        (HOST, saved.client_host.clone()),
    ] {
        let labels = netcatty_ui::i18n::Messages::current(cx);
        let placeholder = match field {
            BIND => labels.text("ai.externalMcp.http.listenAddress.placeholder"),
            HOST => labels.text("ai.externalMcp.http.clientHost.placeholder"),
            _ => "47391",
        };
        let input = UiInputRegistry::ensure(field, &value, placeholder, w, cx);
        UiInputRegistry::set_value(field, &value, w, cx);
        subscriptions.push(cx.subscribe_in(&input, w, move |v, _, event, w, cx| {
            use gpui_kit::component::input::InputEvent;
            if matches!(event, InputEvent::Change) {
                if let Some(Dialog::Http { error, .. }) = &mut v.state.mcp_dialog {
                    if error.as_ref().is_some_and(|e| e.field == Some(field)) {
                        *error = None;
                    }
                }
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                // Like the browser, use blur as the single commit point.
                w.focus(&v.mcp_focus.close, cx);
            } else if matches!(event, InputEvent::Blur) {
                commit(v, w, cx, Some(field));
            }
        }));
    }
    v.mcp_focus.http_controls.scroll = ScrollHandle::new();
    w.focus(&v.mcp_focus.http_controls.enable, cx);
    v.state.mcp_dialog = Some(Dialog::Http {
        enabled: saved.enabled,
        _subscriptions: subscriptions,
        details: false,
        revealed: Default::default(),
        custom: saved.allow_custom_bind,
        saved,
        error: None,
    });
    cx.notify();
}

pub(super) fn apply(
    v: &mut SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    commit(v, w, cx, None);
}

fn commit(
    v: &mut SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
    edited: Option<&'static str>,
) {
    let Some(Dialog::Http {
        saved,
        enabled,
        custom,
        revealed,
        error,
        ..
    }) = &mut v.state.mcp_dialog
    else {
        return;
    };
    let Some(settings) = v.settings_runtime.as_mut() else {
        return;
    };
    let field = |id| {
        UiInputRegistry::value(w.window_handle().window_id(), id, cx)
            .trim()
            .to_owned()
    };
    // A port blur must not submit unfinished address fields or activate a
    // previously rejected toggle. Listen and client addresses form one pair.
    let port_edit = edited == Some(PORT);
    let address_edit = matches!(edited, Some(BIND | HOST));
    let mut next = saved.clone();
    let disabling = edited.is_none() && !*enabled && saved.enabled;
    if !port_edit {
        next.enabled = *enabled;
        if !disabling {
            next.allow_custom_bind = *custom;
            if *custom {
                next.listen_address = field(BIND);
                let host = field(HOST);
                if host.is_empty()
                    || netcatty_domain::external_mcp_http::client_literal(&host).is_some()
                    || next
                        .listen_address
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_unspecified())
                {
                    next.client_host = host;
                }
            }
        }
    }
    if !address_edit && !disabling {
        let raw = field(PORT);
        next.port = if raw.bytes().all(|ch| ch.is_ascii_digit()) {
            raw.parse().unwrap_or(0)
        } else {
            0
        };
    }
    if !saved.allow_custom_bind && !next.allow_custom_bind && *saved != next {
        // Keep the initial wildcard draft across the first port-only save.
        next.listen_address = settings.http_listen_draft(saved);
    }
    let result = if *saved == next {
        Ok(())
    } else {
        revealed.clear();
        next.client_url()
            .map_err(str::to_owned)
            .and_then(|_| settings.apply_mcp_http(saved, &next, &TokioRuntime::handle(cx)))
    };
    match result {
        Ok(()) => {
            if v.mcp_focus.http_controls.retry.is_focused(w)
                || v.mcp_focus.http_controls.error.is_focused(w)
            {
                w.focus(&v.mcp_focus.http_controls.enable, cx);
            }
            *saved = next;
            let commits = |key| match edited {
                Some(PORT) => key == PORT,
                Some(_) => key != PORT,
                None => true,
            };
            if error.as_ref().and_then(|e| e.field).is_none_or(commits) {
                *error = None;
            }
            // Normalize committed drafts, keeping an inactive custom address untouched.
            for (key, value) in [
                (PORT, saved.port.to_string()),
                (BIND, saved.listen_address.clone()),
                (HOST, saved.client_host.clone()),
            ] {
                if commits(key)
                    && (key == PORT || saved.allow_custom_bind)
                    && UiInputRegistry::value(w.window_handle().window_id(), key, cx) != value
                {
                    UiInputRegistry::set_value(key, &value, w, cx);
                }
            }
        }
        Err(e) => {
            let labels = netcatty_ui::i18n::Messages::current(cx);
            let field = match e.as_str() {
                "ai.externalMcp.http.invalidPort" => Some(PORT),
                "ai.externalMcp.http.invalidAddress" => Some(BIND),
                "ai.externalMcp.http.invalidClientHost"
                | "ai.externalMcp.http.clientHostRequired" => Some(HOST),
                _ => None,
            };
            let retryable = field.is_none() && e != "ai.toolSettings.conflict";
            let message = if e == "ai.externalMcp.http.portInUse" {
                labels.format(
                    "ai.externalMcp.http.portInUse",
                    &[("port", &next.port.to_string())],
                )
            } else {
                labels.lookup(&e).map(str::to_owned).unwrap_or(e)
            };
            if field.is_none() {
                v.mcp_focus
                    .http_controls
                    .scroll
                    .set_offset(point(px(0.), px(0.)));
                w.focus(&v.mcp_focus.http_controls.error, cx);
            }
            *error = Some(HttpError {
                field,
                retryable,
                message,
            });
        }
    }
    cx.notify();
}

pub(crate) struct HttpFocus {
    pub(crate) enable: FocusHandle,
    pub(crate) bind: FocusHandle,
    pub(crate) details: FocusHandle,
    pub(crate) dismiss: FocusHandle,
    pub(crate) error: FocusHandle,
    pub(crate) retry: FocusHandle,
    pub(crate) rotate: FocusHandle,
    pub(crate) copy: HashMap<&'static str, FocusHandle>,
    pub(crate) reveal: HashMap<&'static str, FocusHandle>,
    pub(in crate::chrome::settings) scroll: ScrollHandle,
}

impl HttpFocus {
    pub(super) fn new(cx: &App) -> Self {
        let control = |id| (id, cx.focus_handle());
        Self {
            enable: cx.focus_handle(),
            bind: cx.focus_handle(),
            details: cx.focus_handle(),
            dismiss: cx.focus_handle(),
            error: cx.focus_handle(),
            retry: cx.focus_handle(),
            rotate: cx.focus_handle(),
            copy: ["url", "token", "toml", "env", "claude", "json"]
                .map(control)
                .into(),
            reveal: ["token", "env", "claude", "json"].map(control).into(),
            scroll: ScrollHandle::new(),
        }
    }
}
