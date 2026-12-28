use super::*;
use crate::runtime::settings_runtime::SettingsRuntime;
use netcatty_terminal::backend::HostEncodingPreference;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const TOOLBAR: &str = "netcatty_terminal_toolbar_layout_v1";
const ENCODINGS: &str = "netcatty_terminal_encoding_by_host_v1";
type Encodings = BTreeMap<String, String>;

impl NetcattyShell {
    pub(in crate::shell) fn install_terminal_device_preferences(
        runtime: Option<&SettingsRuntime>,
        recorder: std::sync::Arc<crate::shell::recording_save::RecordingSessions>,
        cx: &mut Context<Self>,
    ) {
        use netcatty_terminal::{TerminalToolbarLayout, backend::ToolbarPreference};
        if !cx.has_global::<ToolbarPreference>() {
            let owner = cx.weak_entity();
            let indicator = recorder.clone();
            let stop = owner.clone();
            let shell = owner.clone();
            let layout = runtime
                .and_then(|rt| rt.local_ui::<serde_json::Value>(TOOLBAR))
                .map(|raw| TerminalToolbarLayout::load(&raw))
                .unwrap_or_default();
            cx.set_global(ToolbarPreference {
                layout,
                save: Rc::new(move |value, cx| {
                    let owner = owner.clone();
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |view, _| {
                            if let Some(rt) = view.settings_runtime.as_mut() {
                                if let Err(error) = rt
                                    .update_local_ui::<serde_json::Value>(TOOLBAR, |slot| {
                                        *slot = value
                                    })
                                {
                                    super::super::toast_error(error.to_string(), None);
                                }
                            }
                        });
                    });
                }),
                recording: Rc::new(move |sid, _| indicator.active(sid).is_some()),
                stop_recording: Rc::new(move |sid, window, cx| {
                    let _ = stop.update(cx, |view, cx| {
                        let Some(steps) = view.script_recorder.stop(sid) else {
                            return;
                        };
                        let code = netcatty_transport::script_runner::steps_to_code(
                            &steps,
                            netcatty_transport::script_runner::ScriptLanguage::JavaScript,
                        );
                        view.side_panel_state.scripts.recording = false;
                        view.show_recording_save(code, window, cx);
                    });
                }),
                start_recording: Rc::new(move |sid, cx| {
                    recorder.start(sid);
                    let shell = shell.clone();
                    cx.defer(move |cx| {
                        let _ = shell.update(cx, |view, cx| {
                            view.side_panel_state.scripts.recording = true;
                            cx.notify();
                        });
                    });
                }),
            });
        }
        let Some(runtime) = runtime else { return };
        if cx.has_global::<HostEncodingPreference>() {
            return;
        }
        #[cfg(target_os = "macos")]
        let root = runtime.root_dir().to_owned();
        let stored = Rc::new(RefCell::new(
            runtime.local_ui::<Encodings>(ENCODINGS).unwrap_or_default(),
        ));
        let lookup = stored.clone();
        let shell = cx.weak_entity();
        cx.set_global(HostEncodingPreference {
            load: Rc::new(move |key| {
                if let Some(value) = lookup.borrow().get(key) {
                    return Some(value.clone());
                }
                #[cfg(target_os = "macos")]
                return netcatty_domain::FileVaultStore::desktop_terminal_encoding(&root, key)
                    .ok()
                    .flatten();
                #[cfg(not(target_os = "macos"))]
                None
            }),
            blocked: |cx| {
                let msg = netcatty_ui::i18n::Messages::current(cx);
                crate::chrome::overlays::toast_info(
                    msg.text("serial.encoding.pendingInput").to_owned(),
                    None,
                );
            },
            save: Rc::new(move |key, host, encoding, cx| {
                let key = key.to_owned();
                let host = host.map(str::to_owned);
                let encoding = encoding.to_owned();
                stored.borrow_mut().insert(key.clone(), encoding.clone());
                let shell = shell.clone();
                cx.defer(move |cx| {
                    let _ = shell.update(cx, |view, cx| {
                        if let Some(rt) = view.settings_runtime.as_mut() {
                            if let Err(error) =
                                rt.update_local_ui::<Encodings>(ENCODINGS, |entries| {
                                    entries.insert(key, encoding.clone());
                                })
                            {
                                super::super::toast_error(error.to_string(), None);
                            }
                        }
                        let (Some(id), Some(vault)) = (host, view.vault_runtime.as_mut()) else {
                            return;
                        };
                        let Some(mut saved) = vault.find_domain_host(&id).cloned() else {
                            return;
                        };
                        let charset = match encoding.as_str() {
                            "utf-8" => "UTF-8",
                            "gb18030" => "GB18030",
                            other => other,
                        };
                        if saved.charset.as_deref() == Some(charset) {
                            return;
                        }
                        saved.charset = Some(charset.to_owned());
                        if let Err(error) = vault.upsert_host(saved) {
                            super::super::toast_error(error.to_string(), None);
                        }
                        cx.notify();
                    });
                });
            }),
        });
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
