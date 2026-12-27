use super::*;
use crate::chrome::vault::logs::ConnectionLogItem;
use crate::runtime::{
    rdp_vnc_runtime::RemoteDesktopSnapshot,
    vault_runtime::desktop_logs::{self, event},
};
use netcatty_domain::models::{RemoteDesktopRecordingClip, RemoteDesktopResolution};

pub(super) struct DesktopLog {
    id: String,
    status: SessionStatus,
    width: u32,
    height: u32,
    progress: Vec<String>,
    recorded: bool,
}
impl NetcattyShell {
    pub(super) fn publish_desktop_log(&mut self, item: ConnectionLogItem) {
        if let Some(replay) = self.log_replays.get_mut(&format!("log-{}", item.id)) {
            if item.clips.is_empty() && replay.playback.id.take().is_some() {
                replay.playback.release();
                replay.playback.confirm = false;
            }
            replay.logs = vec![item.clone()];
        }
        let rows = &mut self.vault_subpages.logs.logs;
        if let Some(old) = rows.iter_mut().find(|l| l.id == item.id) {
            *old = item;
        } else {
            rows.insert(0, item);
        }
    }
    pub(super) fn begin_desktop_log(
        &mut self,
        tab: &WorkTabItem,
        host: &HostEntry,
        address: &str,
        user: &str,
        tunneled: bool,
    ) {
        self.close_desktop_log(&tab.id);
        let Some(store) = self.vault_runtime.as_mut() else {
            return;
        };
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp_millis();
        let attempt = crate::runtime::terminal_runtime::ConnectionLogRecord {
            id: id.clone(),
            session_id: tab.id.clone(),
            label: host.label.clone(),
            hostname: address.into(),
            username: user.into(),
            protocol: crate::runtime::vault_runtime::ui_proto_to_domain(if tab.kind == WorkTabKind::Rdp {
                HostProtocol::Rdp
            } else {
                HostProtocol::Vnc
            }),
            started_at_ms: now,
            ended_at_ms: None,
            exit_code: None,
            transcript: Default::default(),
        };
        match store
            .record_terminal_attempt(attempt, tab.host_id.as_deref())
            .and_then(|_| {
                store.update_desktop_log(&id, |log| {
                    log.remote_desktop_meta
                        .get_or_insert_with(Default::default)
                        .tunneled = Some(tunneled);
                })
            }) {
            Ok(Some(item)) => {
                self.refresh_connection_history();
                self.publish_desktop_log(item);
                self.desktop_log_ids.insert(
                    tab.id.clone(),
                    DesktopLog {
                        id,
                        status: SessionStatus::Connecting,
                        width: 0,
                        height: 0,
                        progress: Vec::new(),
                        recorded: false,
                    },
                );
            }
            Err(e) => {
                toast_error(e.to_string(), None);
            }
            _ => {}
        }
    }
    pub(super) fn update_desktop_log_state(
        &mut self,
        session: &str,
        snapshot: &RemoteDesktopSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.desktop_log_ids.get_mut(session) else {
            return;
        };
        let status = current.status != snapshot.status;
        let size = snapshot.status == SessionStatus::Connected
            && (current.width, current.height) != (snapshot.width, snapshot.height);
        // The transport keeps a bounded history. Match its suffix to the next
        // snapshot's prefix so rollover does not duplicate or skip events.
        let matched = (0..=current.progress.len().min(snapshot.connection_log.len()))
            .rev()
            .find(|n| {
                current.progress[current.progress.len() - *n..] == snapshot.connection_log[..*n]
            })
            .unwrap_or(0);
        let progress = &snapshot.connection_log[matched..];
        if !status && !size && progress.is_empty() {
            return;
        }
        let id = current.id.clone();
        current.progress.clone_from(&snapshot.connection_log);
        current.status = snapshot.status;
        current.width = snapshot.width;
        current.height = snapshot.height;
        let connected = status && current.status == SessionStatus::Connected;
        let disconnected = status && current.status == SessionStatus::Disconnected;
        let now = chrono::Utc::now().timestamp_millis();
        let Some(v) = self.vault_runtime.as_mut() else {
            return;
        };
        match v.update_desktop_log(&id, |log| {
            for line in progress
                .iter()
                .filter(|l| !matches!(l.as_str(), "Connected" | "Disconnected"))
            {
                event(log, "status", line, None, now);
            }
            if size {
                log.remote_desktop_meta
                    .get_or_insert_with(Default::default)
                    .resolution = Some(RemoteDesktopResolution {
                    width: snapshot.width,
                    height: snapshot.height,
                });
            }
            if connected {
                let meta = log.remote_desktop_meta.get_or_insert_with(Default::default);
                meta.security_label = snapshot.security_label.map(str::to_owned);
                let protocol = match log.protocol {
                    netcatty_domain::models::HostProtocol::BuiltIn(
                        netcatty_domain::BuiltInHostProtocol::Vnc,
                    ) => "VNC",
                    _ => "RDP",
                };
                let detail = format!(
                    "{}×{}{}{}",
                    snapshot.width,
                    snapshot.height,
                    snapshot
                        .security_label
                        .map(|s| format!(" · {s}"))
                        .unwrap_or_default(),
                    if meta.tunneled == Some(true) {
                        " · SSH Tunnel"
                    } else {
                        ""
                    }
                );
                event(
                    log,
                    "connected",
                    &format!("Connected to {protocol} desktop"),
                    Some(&detail),
                    now,
                );
            }
            if size && !connected {
                event(
                    log,
                    "resized",
                    "Resolution changed",
                    Some(&format!("{} × {}", snapshot.width, snapshot.height)),
                    now,
                );
            }
            if disconnected {
                log.end_time = Some(now);
                log.remote_desktop_meta
                    .get_or_insert_with(Default::default)
                    .disconnect_reason = snapshot.last_error.clone();
                event(
                    log,
                    "disconnected",
                    "Disconnected",
                    snapshot.last_error.as_deref(),
                    now,
                );
            }
        }) {
            Ok(Some(item)) => self.publish_desktop_log(item),
            Err(e) => {
                toast_error(e.to_string(), None);
            }
            _ => {}
        }
        if disconnected {
            self.capture_desktop_log_thumbnail(session, snapshot.render_image.as_deref());
            self.rdp_vnc_controller.request_stop_recording(session);
        }
        if connected
            && self.vault_runtime.as_ref().is_some_and(|v| {
                crate::runtime::rdp_vnc_runtime::recording_store::Preferences::load(v.root_dir())
                    .auto
            })
        {
            self.toggle_desktop_recording(session, cx);
        }
    }
    fn capture_desktop_log_thumbnail(
        &mut self,
        session: &str,
        frame: Option<&crate::runtime::rdp_vnc_runtime::DesktopSurface>,
    ) {
        let Some(frame) = frame else {
            return;
        };
        let Some(tracked) = self.desktop_log_ids.get(session).filter(|r| !r.recorded) else {
            return;
        };
        let id = tracked.id.clone();
        let Some(v) = self.vault_runtime.as_mut() else {
            return;
        };
        let Some(row) = v.snapshot().connection_logs.iter().find(|l| l.id == id) else {
            return;
        };
        if row
            .remote_desktop_meta
            .as_ref()
            .and_then(|m| m.thumbnail_id.as_ref())
            .is_some()
            || !netcatty_domain::session_log::recording_clips(row).is_empty()
        {
            return;
        }
        use crate::runtime::rdp_vnc_runtime::recording::{thumbnail, write_thumbnail};
        let Ok(bytes) = thumbnail(frame) else {
            return;
        };
        let thumbnail_id = uuid::Uuid::new_v4().to_string();
        let folder = v.root_dir().join("recordings");
        let path = folder.join(format!("{thumbnail_id}.jpg"));
        if std::fs::create_dir_all(folder)
            .and_then(|_| write_thumbnail(&path, &bytes))
            .is_err()
        {
            return;
        }
        match v.update_desktop_log(&id, |l| {
            l.remote_desktop_meta
                .get_or_insert_with(Default::default)
                .thumbnail_id = Some(thumbnail_id)
        }) {
            Ok(Some(item)) => self.publish_desktop_log(item),
            _ => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    pub(super) fn finish_desktop_logs_on_close(&mut self) {
        for id in self.desktop_log_ids.keys().cloned().collect::<Vec<_>>() {
            self.close_desktop_log(&id);
        }
        let paths = std::mem::take(&mut self.desktop_capture_files);
        if !crate::runtime::rdp_vnc_runtime::recording_store::wait_for_window_captures(&paths) {
            eprintln!("Desktop recording finalization exceeded the window close deadline");
        }
    }

    pub(super) fn close_desktop_log(&mut self, session: &str) {
        let frame = self
            .rdp_vnc_controller
            .snapshot(session)
            .and_then(|s| s.render_image);
        self.capture_desktop_log_thumbnail(session, frame.as_deref());
        self.rdp_vnc_controller.request_stop_recording(session);
        let Some(log) = self.desktop_log_ids.remove(session) else {
            return;
        };
        if log.status == SessionStatus::Disconnected {
            return;
        }
        let Some(v) = self.vault_runtime.as_mut() else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        match v.update_desktop_log(&log.id, |log| {
            log.end_time = Some(now);
            event(log, "disconnected", "Disconnected", None, now);
        }) {
            Ok(Some(item)) => self.publish_desktop_log(item),
            Err(e) => {
                toast_error(e.to_string(), None);
            }
            _ => {}
        }
    }

    pub(super) fn toggle_desktop_recording(&mut self, session: &str, cx: &mut Context<Self>) {
        if self.rdp_vnc_controller.request_stop_recording(session) {
            cx.notify();
            return;
        }
        let (Some(log), Some(v)) = (
            self.desktop_log_ids.get(session),
            self.vault_runtime.as_mut(),
        ) else {
            return;
        };
        let id = log.id.clone();
        let root = v.root_dir().to_owned();
        let store = netcatty_domain::FileVaultStore::with_dir(root.clone());
        let clip_id = uuid::Uuid::new_v4().to_string();
        let path = root.join("recordings").join(format!("{clip_id}.webm"));
        let (tx, rx) = async_channel::bounded(1);
        let completed_id = id.clone();
        let callback: crate::runtime::rdp_vnc_runtime::recording::RecordingListener =
            Box::new(move |result| {
                let outcome = result.as_ref().map_err(|e| e.to_string()).and_then(|s| {
                    let duration = (s.duration_secs * 1000.).round() as u64;
                    let end = s
                        .started_ms
                        .saturating_add(i64::try_from(duration).unwrap_or(i64::MAX));
                    let clip = RemoteDesktopRecordingClip {
                        id: clip_id,
                        started_at: s.started_ms,
                        ended_at: end,
                        duration_ms: duration,
                        bytes: s.bytes,
                        mime_type: if s.has_audio {
                            "video/webm;codecs=vp9,opus"
                        } else {
                            "video/webm;codecs=vp9"
                        }
                        .into(),
                        has_audio: s.has_audio,
                        has_thumbnail: s.has_thumbnail.then_some(true),
                        width: Some(s.width),
                        height: Some(s.height),
                    };
                    let log = desktop_logs::update_log(&store, &completed_id, |l| {
                        desktop_logs::add_clip(l, clip);
                        event(
                            l,
                            "recording_stopped",
                            "Recording stopped",
                            Some(&format!(
                                "{} · {}",
                                crate::chrome::vault::logs::format_recording_duration(duration),
                                crate::chrome::vault::logs::format_recording_bytes(s.bytes)
                            )),
                            end,
                        );
                    })
                    .map_err(|e| e.to_string())?;
                    if log.is_none() {
                        if s.has_thumbnail {
                            let _ = std::fs::remove_file(s.output_path.with_extension("jpg"));
                        }
                        std::fs::remove_file(&s.output_path).map_err(|e| e.to_string())?;
                    }
                    crate::runtime::rdp_vnc_runtime::recording_store::mark_published(&s.output_path);
                    crate::runtime::rdp_vnc_runtime::recording_store::clean(&root, false)?;
                    Ok(())
                });
                let _ = tx.try_send(outcome);
            });
        let prefs =
            crate::runtime::rdp_vnc_runtime::recording_store::Preferences::load(v.root_dir());
        let fps = prefs.fps;
        match self.rdp_vnc_controller.start_recording_with_listener(
            session,
            &path,
            fps,
            prefs.audio,
            Some(callback),
        ) {
            Ok(()) => {
                self.desktop_capture_files.retain(|path| crate::runtime::rdp_vnc_runtime::recording_store::is_writing(path));
                self.desktop_capture_files.push(path);
                if let Some(record) = self.desktop_log_ids.get_mut(session) {
                    record.recorded = true;
                }
                match v.update_desktop_log(&id, |log| {
                    event(
                        log,
                        "recording_started",
                        "Recording started",
                        Some(&format!("{fps} FPS")),
                        chrono::Utc::now().timestamp_millis(),
                    )
                }) {
                    Ok(Some(item)) => self.publish_desktop_log(item),
                    Err(e) => {
                        toast_error(e.to_string(), None);
                    }
                    _ => {}
                }
                cx.spawn(async move |shell, cx| {
                    let Ok(result) = rx.recv().await else {
                        return;
                    };
                    let _ = shell.update(cx, |s, cx| {
                        match result {
                            Ok(()) => {
                                if let Some(v) = s.vault_runtime.as_mut() {
                                    match v.refresh_desktop_log(&id) {
                                        Ok(Some(item)) => s.publish_desktop_log(item),
                                        Err(e) => {
                                            toast_error(e.to_string(), None);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Err(e) => {
                                toast_error(e, None);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(e) => {
                toast_error(e.to_string(), None);
            }
        }
        cx.notify();
    }
}

fn screenshot_name(title: &str, protocol: &str, timestamp: i64) -> String {
    let mut name = String::new();
    let mut replacing = false;
    for ch in title.chars() {
        let allowed = ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-');
        if allowed || !replacing {
            name.push(if allowed { ch } else { '_' });
        }
        replacing = !allowed;
    }
    format!("{name}-{protocol}-{timestamp}.png")
}

impl NetcattyShell {
    pub(super) fn desktop_screenshot(
        &mut self,
        tab: &WorkTabItem,
        save_title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(surface) = self
            .rdp_vnc_controller
            .snapshot(&tab.id)
            .and_then(|s| s.render_image)
        else {
            return;
        };
        // Bind the frame and log before opening the chooser. A reconnect can
        // reuse the tab while the chooser or PNG encoder is still running.
        let log_id = self.desktop_log_ids.get(&tab.id).map(|log| log.id.clone());
        let name = save_title.map(|label| {
            let protocol = if tab.kind == WorkTabKind::Rdp {
                "rdp"
            } else {
                "vnc"
            };
            screenshot_name(&label, protocol, chrono::Utc::now().timestamp_millis())
        });
        let prompt = name.as_deref().map(|name| {
            let dir = dirs::desktop_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default();
            cx.prompt_for_new_path(&dir, Some(name))
        });
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = messages.text("remoteDesktop.toolbar.screenshot").to_owned();
        let notice = messages
            .text(if prompt.is_some() {
                "logs.table.saved"
            } else {
                "remoteDesktop.ai.audit.copied"
            })
            .to_owned();
        cx.spawn(async move |shell, cx| {
            let destination = if let Some(prompt) = prompt {
                match prompt.await {
                    Ok(Ok(Some(path))) => Some(path),
                    Ok(Err(error)) => {
                        toast_error(error.to_string(), Some(title));
                        return;
                    }
                    _ => return,
                }
            } else {
                None
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    use std::io::{Error, Write};
                    let png = crate::chrome::remote_desktop_pane::encode_render_image_to_png(
                        &surface.capture(),
                        None,
                    )
                    .ok_or_else(|| Error::other("Failed to encode screenshot"))?;
                    if let Some(path) = destination {
                        let parent = path
                            .parent()
                            .ok_or_else(|| Error::other("Invalid screenshot path"))?;
                        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                        temp.write_all(&png)?;
                        temp.persist(path)?;
                        Ok::<_, Error>(None)
                    } else {
                        Ok(Some(png))
                    }
                })
                .await;
            let _ = shell.update(cx, |s, cx| {
                let summary = match result {
                    Ok(Some(png)) => {
                        let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png);
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        "Copied screenshot to clipboard"
                    }
                    Ok(None) => "Saved PNG screenshot",
                    Err(error) => {
                        toast_error(error.to_string(), Some(title));
                        return;
                    }
                };
                toast_success(notice, Some(title));
                if let (Some(id), Some(vault)) = (log_id, s.vault_runtime.as_mut()) {
                    match vault.update_desktop_log(&id, |log| {
                        event(
                            log,
                            "screenshot",
                            summary,
                            name.as_deref(),
                            chrono::Utc::now().timestamp_millis(),
                        )
                    }) {
                        Ok(Some(log)) => s.publish_desktop_log(log),
                        Err(error) => {
                            toast_error(error.to_string(), None);
                        }
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn desktop_screenshot_name_uses_label_protocol_and_milliseconds() {
    assert_eq!(
        screenshot_name("Lab / 中文.host_1", "rdp", 1234567890123),
        "Lab_.host_1-rdp-1234567890123.png"
    );
}
