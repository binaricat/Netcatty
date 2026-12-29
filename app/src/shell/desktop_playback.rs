use super::*;
use crate::chrome::vault::logs::desktop::{Action, MediaStatus};
use crate::runtime::rdp_vnc_runtime::playback::{self, Decoded};

impl NetcattyShell {
    pub(super) fn sync_desktop_playback(&mut self, cx: &mut Context<Self>) {
        if self.app_locked || self.app_lock_runtime.read(cx).is_locked() { return; }
        let tab = self.active_tab_id.clone();
        let Some(replay) = self.log_replays.get_mut(&tab) else {
            return;
        };
        replay
            .playback
            .controls_focus
            .get_or_insert_with(|| cx.focus_handle());
        let Some(log) = replay.logs.first() else { return };
        let unlocked = self.settings_runtime.as_ref().filter(|rt| rt.is_app_lock_configured())
            .and_then(|rt| rt.app_lock_verifier());
        let poster = if let Some(clip) = replay.playback.clip(log) {
            clip.has_thumbnail.unwrap_or(false).then_some(clip.id.as_str())
        } else {
            log.desktop.as_ref().and_then(|m| m.thumbnail_id.as_deref())
        };
        if replay.playback.poster.as_ref().map(|(id, _)| id.as_str()) != poster {
            replay.playback.poster = poster.map(|id| {
                let path = self
                    .vault_runtime
                    .as_ref()
                    .and_then(|v| playback::read_path(v.root_dir(), &log.id, id, true, unlocked).ok())
                    .filter(|p| {
                        std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
                    });
                (id.to_owned(), path)
            });
        }
        let Some(clip) = replay.playback.clip(log) else {
            return;
        };
        let id = clip.id.clone();
        let duration = clip.duration_ms;
        let audio = clip.has_audio && !replay.playback.muted;
        let state = &mut replay.playback;
        if state.id.as_deref() != Some(&id) {
            state.release();
            state.id = Some(id.clone());
            state.position = 0;
        }
        if state.status != MediaStatus::Idle {
            return;
        }
        let Some(v) = self.vault_runtime.as_ref() else {
            return;
        };
        let path = match playback::read_path(v.root_dir(), &log.id, &id, false, unlocked) {
            Ok(path) => path,
            Err(e) => {
                state.status = MediaStatus::Error(e);
                return;
            }
        };
        // The last timestamp lies just after the final frame in a WebM container.
        let start = state.position.min(duration.saturating_sub(100));
        let rx = playback::start(path, start, state.playing, audio);
        state.receiver = Some(rx.clone());
        state.status = MediaStatus::Loading;
        let ticket = state.ticket;
        cx.spawn(async move |shell, cx| {
            while let Ok(msg) = rx.recv().await {
                let done = matches!(msg, Decoded::End | Decoded::Missing | Decoded::Error(_));
                let active = shell
                    .update(cx, |s, cx| {
                        if s.active_tab_id != tab {
                            return false;
                        }
                        let Some(replay) = s.log_replays.get_mut(&tab) else {
                            return false;
                        };
                        let st = &mut replay.playback;
                        if st.ticket != ticket {
                            return false;
                        }
                        match msg {
                            Decoded::Frame(time, frame) => {
                                st.position = time;
                                st.frame = Some(frame);
                                st.status = MediaStatus::Ready;
                            }
                            Decoded::Missing => {
                                st.status = MediaStatus::Missing;
                                st.playing = false;
                            }
                            Decoded::Error(e) => {
                                st.status = MediaStatus::Error(e);
                                st.playing = false;
                            }
                            Decoded::End => {
                                if st.playing {
                                    st.position = duration;
                                }
                                st.playing = false;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !active || done {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn handle_desktop_playback(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked || self.app_lock_runtime.read(cx).is_locked() { return; }
        let tab = self.active_tab_id.clone();
        let Some(replay) = self.log_replays.get_mut(&tab) else {
            return;
        };
        let Some(log) = replay.logs.first() else {
            return;
        };
        let Some(clip) = replay.playback.clip(log) else {
            return;
        };
        let selected = clip.id.clone();
        let duration = clip.duration_ms;
        let seek_event = matches!(&action, Action::SeekEvent(..));
        match action {
            Action::Fullscreen => {
                replay.playback.fullscreen = !replay.playback.fullscreen;
                if let Some(focus) = &replay.playback.controls_focus {
                    window.focus(focus, cx);
                }
                if replay.playback.fullscreen && !window.is_fullscreen() {
                    self.desktop_playback_entered_fullscreen = true;
                    window.toggle_fullscreen();
                }
            }
            Action::Mute => {
                let playing = replay.playback.playing;
                replay.playback.muted = !replay.playback.muted;
                if playing {
                    replay.playback.restart();
                    replay.playback.playing = true;
                }
            }
            Action::ToggleTimeline => replay.playback.timeline = !replay.playback.timeline,
            Action::Play => {
                let mut play = !replay.playback.playing;
                let t = replay.playback.position;
                if t >= duration {
                    play = true;
                    replay.playback.position = 0;
                }
                replay.playback.restart();
                replay.playback.playing = play;
            }
            Action::Seek(id, offset) | Action::SeekEvent(id, offset) => {
                let Some(c) = log.clips.iter().find(|c| c.id == id) else {
                    return;
                };
                // Events start playback. Scrubbing preserves play state, but a new
                // clip selected from the strip opens paused like a fresh video.
                let play = seek_event || (id == selected && replay.playback.playing);
                if replay.playback.id.as_ref() == Some(&id) {
                    replay.playback.restart();
                } else {
                    replay.playback.release();
                }
                replay.playback.id = Some(id);
                replay.playback.playing = play;
                replay.playback.position = offset.min(c.duration_ms);
            }
            Action::AskDelete => replay.playback.confirm = true,
            Action::CancelDelete => replay.playback.confirm = false,
            Action::Delete => {
                if !replay.playback.confirm {
                    return;
                }
                let Some(v) = self.vault_runtime.as_mut() else {
                    return;
                };
                match v.remove_desktop_clip(&log.id, &selected) {
                    Ok(item) => {
                        replay.playback.release();
                        replay.playback.confirm = false;
                        self.publish_desktop_log(item);
                    }
                    Err(e) => {
                        toast_error(e, None);
                    }
                }
            }
            Action::Download => {
                if replay.exporting.is_some() {
                    return;
                }
                let Some(v) = self.vault_runtime.as_ref() else {
                    return;
                };
                let unlocked = self.settings_runtime.as_ref().filter(|rt| rt.is_app_lock_configured())
                    .and_then(|rt| rt.app_lock_verifier());
                let path = match playback::read_path(v.root_dir(), &log.id, &selected, false, unlocked) {
                    Ok(p) => p,
                    Err(e) => {
                        toast_error(e, None);
                        return;
                    }
                };
                let label = if log.host_label.is_empty() {
                    &log.hostname
                } else {
                    &log.host_label
                };
                let mut safe = String::new();
                for c in label.chars() {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                        safe.push(c)
                    } else if !safe.ends_with('_') {
                        safe.push('_')
                    }
                }
                let safe = safe.trim_matches('_');
                let safe = if safe.is_empty() {
                    "remote-desktop"
                } else {
                    safe
                };
                let date = chrono::DateTime::from_timestamp_millis(log.start_time)
                    .unwrap_or_default()
                    .format("%Y-%m-%dT%H-%M-%S");
                let index = log
                    .clips
                    .iter()
                    .position(|c| c.id == selected)
                    .unwrap_or_default()
                    + 1;
                let suffix = if log.clips.len() > 1 {
                    format!("_clip{index}")
                } else {
                    String::new()
                };
                let name = format!(
                    "{safe}_{}_{date}{suffix}.webm",
                    if log.protocol == HostProtocol::Rdp {
                        "rdp"
                    } else {
                        "vnc"
                    }
                );
                let dir = dirs::download_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default();
                let chooser = cx.prompt_for_new_path(&dir, Some(&name));
                let ticket = uuid::Uuid::new_v4();
                replay.exporting = Some(ticket);
                cx.spawn(async move |shell, cx| {
                    let result = match chooser.await {
                        Ok(Ok(Some(out))) => cx
                            .background_executor()
                            .spawn(async move {
                                use std::{fs::File, io};
                                let mut source = File::open(path)?;
                                let mut tmp =
                                    tempfile::NamedTempFile::new_in(out.parent().ok_or_else(
                                        || io::Error::other("Invalid export directory."),
                                    )?)?;
                                io::copy(&mut source, tmp.as_file_mut())?;
                                tmp.as_file().sync_all()?;
                                tmp.persist(out)?;
                                Ok::<_, io::Error>(())
                            })
                            .await
                            .map_err(|e| e.to_string()),
                        Ok(Err(e)) => Err(e.to_string()),
                        _ => Ok(()),
                    };
                    let _ = shell.update(cx, |s, cx| {
                        if let Some(replay) = s
                            .log_replays
                            .get_mut(&tab)
                            .filter(|r| r.exporting == Some(ticket))
                        {
                            replay.exporting = None;
                        }
                        if let Err(e) = result {
                            toast_error(e, None);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(super) mod tests;
