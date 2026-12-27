//! Deliver views.open only to the requested instance, including repeated opens.
//! Closing or replacing a mount drops its outstanding requests and timer.
use super::*;
use netcatty_transport::plugin_host::PluginRequest;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Pending {
    items: Vec<Activation>,
    timeout: Option<gpui_kit::Task<()>>,
}

struct Activation {
    location: String,
    params: Option<Value>,
    reply: PluginRequest,
}

// On macOS dispatch_after keeps its callback until the original deadline
// even if the page is long gone. A dropped Tokio sleep unregisters immediately.
// In deterministic windows GPUI controls the clock, including when an SSH
// client also needs a real Tokio runtime for network operations.
pub(super) fn deadline(cx: &App, seconds: u64) -> impl std::future::Future<Output = ()> + 'static {
    let duration = std::time::Duration::from_secs(seconds);
    if !cx.is_test() {
        let handle = crate::tokio_bridge::TokioRuntime::handle(cx);
        let _entered = handle.enter();
        futures::future::Either::Left(tokio::time::sleep(duration))
    } else {
        futures::future::Either::Right(cx.background_executor().timer(duration))
    }
}

pub(crate) fn activate(
    key: &str,
    location: String,
    params: Option<Value>,
    reply: PluginRequest,
    cx: &mut App,
) {
    let Some(registry) = cx.try_global::<HostViewRegistry>().filter(|r| !r.locked) else {
        return;
    };
    let Some(state) = registry.views.get(key) else {
        return;
    };
    let req = &reply;
    if req.cancellation.is_cancelled()
        || state.plugin_id != req.plugin_id
        || registry.versions.get(&req.plugin_id) != Some(&req.version)
        || state.activation.items.len() >= 16
    {
        return;
    }
    let needs_timeout = state.activation.timeout.is_none()
        && state.session.is_none()
        && matches!(state.status, HostDrawnPageStatus::Loading);
    let timeout = if needs_timeout {
        let owner = Rc::downgrade(&state.generation);
        let key = key.to_owned();
        let timer = deadline(cx, 10);
        Some(cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                if let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(&key) {
                    if owner.ptr_eq(&Rc::downgrade(&state.generation)) {
                        state.activation = Pending::default();
                    }
                }
            });
        }))
    } else {
        None
    };
    let Some(state) = cx.global_mut::<HostViewRegistry>().views.get_mut(key) else {
        return;
    };
    if timeout.is_some() {
        state.activation.timeout = timeout;
    }
    state.activation.items.push(Activation {
        location,
        params,
        reply,
    });
    if state.session.is_some() || !matches!(state.status, HostDrawnPageStatus::Loading) {
        attached(state);
    }
}

pub(super) fn attached(state: &mut ViewState) {
    state.activation.timeout = None;
    for item in state.activation.items.drain(..) {
        if item.reply.cancellation.is_cancelled() {
            continue;
        }
        let sent = state
            .session
            .as_ref()
            .is_some_and(|session| session.activate(item.params));
        item.reply.respond(if sent {
            Ok(Some(
                json!({"opened":true,"focused":true,"location":item.location}),
            ))
        } else {
            Err("Plugin view unavailable")
        });
    }
}
