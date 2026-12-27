use super::*;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    core::HSTRING,
};

fn content(title: &str, body: &str) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(r#"<toast><visual><binding template="ToastGeneric"><text/><text/></binding></visual></toast>"#))?;
    let fields = doc.GetElementsByTagName(&HSTRING::from("text"))?;
    for (index, value) in [title, body].into_iter().enumerate() {
        fields
            .Item(index as u32)?
            .SetInnerText(&HSTRING::from(value))?;
    }
    Ok(doc)
}

#[cfg(not(test))]
const ID: &str = "com.netcatty.gpui";
#[cfg(test)]
const ID: &str = "com.netcatty.gpui.Test04d42";

#[cfg(test)]
pub(super) struct NativeProbe;
#[cfg(test)]
impl gpui_kit::Global for NativeProbe {}

#[cfg(test)]
#[derive(Default)]
pub(super) struct Capture(pub Vec<(String, String, String)>);
#[cfg(test)]
impl gpui_kit::Global for Capture {}

pub(super) fn enabled(_cx: &App) -> bool {
    #[cfg(test)]
    return _cx.try_global::<Capture>().is_some() || _cx.try_global::<NativeProbe>().is_some();
    #[cfg(not(test))]
    true
}

fn show(
    title: &str,
    body: &str,
    tx: async_channel::Sender<()>,
) -> windows::core::Result<ToastNotification> {
    // Unpackaged builds need their own identity, separate from Electron's shortcut.
    windows_registry::CURRENT_USER
        .create(format!(r"Software\Classes\AppUserModelId\{ID}"))?
        .set_string("DisplayName", "Netcatty")?;
    let toast = ToastNotification::CreateToastNotification(&content(title, body)?)?;
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        let _ = tx.try_send(());
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?.Show(&toast)?;
    Ok(toast)
}

impl NetcattyShell {
    pub(super) fn show_windows_osc(
        &self,
        id: &str,
        title: &str,
        body: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.workspace_controller.sessions.get_session(id) else {
            return;
        };
        let source = session.entity_id();
        #[cfg(test)]
        if cx.try_global::<Capture>().is_some() {
            cx.global_mut::<Capture>().0.push((id.into(), title.into(), body.into()));
            return;
        }
        let id = id.to_owned();
        let (tx, rx) = async_channel::bounded(1);
        let Ok(toast) = show(title, body, tx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let timeout = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(300));
            if let futures::future::Either::Left((Ok(()), _)) =
                futures::future::select(Box::pin(rx.recv()), Box::pin(timeout)).await
            {
                let _ = this.update(cx, |shell, cx| shell.activate_osc_source(&id, source, cx));
            }
            if let Ok(notifier) =
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))
            {
                let _ = notifier.Hide(&toast);
            }
        })
        .detach();
    }

    pub(super) fn activate_osc_source(
        &mut self,
        id: &str,
        source: gpui_kit::EntityId,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked
            || self
                .workspace_controller
                .sessions
                .get_session(id)
                .map(|s| s.entity_id())
                != Some(source)
        {
            return;
        }
        let Some(tab) = self.owning_tab_for_session(id, cx) else {
            return;
        };
        let Some(ws) = self.workspace_controller.get_workspace(&tab) else {
            return;
        };
        if !ws.read(cx).has_session(id) {
            return;
        }
        let popup = self.terminal_popups.moved_tab_handle(&tab).or_else(|| {
            self.terminal_popups
                .get_by_attach_session(id)
                .and_then(|p| p.handle)
        });
        let Some(handle) = popup.or_else(|| {
            cx.windows()
                .into_iter()
                .find(|w| w.window_id() == self.input_owner)
        }) else {
            return;
        };
        let id = id.to_owned();
        let shell = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = shell.update(cx, |s, cx| {
                    if s.app_locked || !ws.read(cx).has_session(&id) {
                        return;
                    }
                    window.activate_window();
                    ws.update(cx, |ws, cx| ws.set_focused(id, cx));
                    if popup.is_none() {
                        s.select_tab(tab, window, cx);
                    } else {
                        ws.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
                    }
                });
            });
        });
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
#[ignore = "posts a synthetic Windows notification to an isolated app identity"]
fn windows_osc_history_probe() -> windows::core::Result<()> {
    let (tx, _rx) = async_channel::bounded(1);
    let toast = show("Netcatty 04d4.2", "A < B & C", tx)?;
    let history = ToastNotificationManager::History()?;
    let id = HSTRING::from(ID);
    let mut found = false;
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        for item in history.GetHistoryWithId(&id)? {
            if item
                .Content()?
                .InnerText()?
                .to_string()
                .contains("A < B & C")
            {
                found = true;
            }
        }
        if found {
            break;
        }
    }
    ToastNotificationManager::CreateToastNotifierWithId(&id)?.Hide(&toast)?;
    assert!(
        found,
        "synthetic toast missing from Windows notification history"
    );
    Ok(())
}
