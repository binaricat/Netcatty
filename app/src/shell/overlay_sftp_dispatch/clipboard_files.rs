use super::*;
use crate::chrome::remote_desktop_pane as pane;
use crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController as Controller;
use netcatty_transport::{traits::RemoteDesktopSession, types::RemoteClipboardFile};
use pane::{ClipboardTransferPhase as Phase, RemoteDesktopClipboardTransferState as Transfer};
use std::path::{Path, PathBuf};

fn allowed(id: &str, upload: bool) -> bool {
    pane::get_live_settings(id)
        .is_some_and(|v| v.clipboard_files_enabled && (!upload || !v.view_only))
}
fn connected(ctrl: &Controller, id: &str, session: &Arc<dyn RemoteDesktopSession>) -> bool {
    ctrl.get_session(id).is_ok_and(|s| Arc::ptr_eq(&s, session))
        && ctrl
            .snapshot(id)
            .is_some_and(|s| s.status == SessionStatus::Connected)
}

fn report(
    id: &str,
    upload: bool,
    count: usize,
    name: &str,
    phase: Phase,
    written: u64,
    size: u64,
    cx: &mut App,
) {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let message = match phase {
        Phase::Staged => m.format(
            "remoteDesktop.clipboard.stagedPill",
            &[("count", &count.to_string())],
        ),
        Phase::Transferring => m
            .text(if upload {
                "remoteDesktop.clipboard.uploading"
            } else {
                "remoteDesktop.clipboard.downloading"
            })
            .to_owned(),
        Phase::Completed => m
            .text("remoteDesktop.clipboard.transferCompleted")
            .to_owned(),
        Phase::Error => m.text("remoteDesktop.clipboard.transferFailed").to_owned(),
    };
    pane::show_clipboard_transfer(
        id,
        Transfer {
            id: id.to_owned(),
            direction_upload: upload,
            phase,
            file_name: name.to_owned(),
            file_count: count,
            transferred_bytes: written,
            total_bytes: size,
            percent: (written.saturating_mul(100) / size.max(1)).min(100) as u8,
            message,
        },
        cx,
    );
}

async fn download(
    session: &dyn RemoteDesktopSession,
    offer: &RemoteClipboardFile,
    destination: &Path,
    current: impl Fn() -> bool,
    progress: impl Fn(u64, u64),
) -> Result<u64, ()> {
    if offer.is_directory
        || !current()
        || !destination.is_absolute()
        || destination.try_exists().map_err(|_| ())?
    {
        return Err(());
    }
    let size = match offer.size {
        Some(size) => size,
        None => {
            let bytes = session
                .clipboard_file_range(offer.generation, offer.index, 0, 0)
                .await
                .map_err(|_| ())?;
            u64::from_le_bytes(bytes.try_into().map_err(|_| ())?)
        }
    };
    if size > u64::from(u32::MAX) {
        return Err(());
    }
    use std::io::Write;
    let mut file =
        tempfile::NamedTempFile::new_in(destination.parent().ok_or(())?).map_err(|_| ())?;
    let mut pos = 0;
    while pos < size {
        if !current() {
            return Err(());
        }
        let count = (size - pos).min(256 * 1024) as u32;
        let bytes = session
            .clipboard_file_range(offer.generation, offer.index, pos, count)
            .await
            .map_err(|_| ())?;
        if bytes.is_empty() || bytes.len() > count as usize {
            return Err(());
        }
        file.write_all(&bytes).map_err(|_| ())?;
        pos += bytes.len() as u64;
        progress(pos, size);
    }
    file.as_file().sync_all().map_err(|_| ())?;
    if !current() {
        return Err(());
    }
    file.persist_noclobber(destination).map_err(|_| ())?;
    Ok(size)
}

impl NetcattyShell {
    pub(in crate::shell) fn show_desktop_upload(
        &self,
        id: &str,
        p: netcatty_transport::types::ClipboardUploadProgress,
        cx: &mut Context<Self>,
    ) {
        let phase = if p.transferred == p.total {
            Phase::Completed
        } else {
            Phase::Transferring
        };
        report(
            id,
            true,
            p.count,
            &p.name,
            phase,
            p.transferred,
            p.total,
            cx,
        );
        cx.notify();
    }

    pub(super) fn pick_desktop_files(
        &self,
        id: String,
        paths: Option<Vec<PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        let ctrl = self.rdp_vnc_controller.clone();
        let Ok(session) = ctrl.get_session(&id) else {
            return;
        };
        if !allowed(&id, true) || !connected(&ctrl, &id, &session) {
            return;
        }
        let picker = paths.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: None,
            })
        });
        let handle = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let selected = match picker {
                Some(p) => p.await.ok().and_then(Result::ok).flatten(),
                None => paths,
            };
            let Some(paths) = selected.filter(|v| !v.is_empty()) else {
                return;
            };
            let count = paths.len();
            if !allowed(&id, true) || !connected(&ctrl, &id, &session) {
                return;
            }
            let Some(paths) = paths
                .into_iter()
                .map(|p| p.into_os_string().into_string().ok())
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            let sender = session.clone();
            let ok = matches!(
                handle
                    .spawn(async move { sender.stage_clipboard_files(paths).await })
                    .await,
                Ok(Ok(()))
            );
            if connected(&ctrl, &id, &session) {
                let _ = this.update(cx, |_, cx| {
                    report(
                        &id,
                        true,
                        count,
                        "",
                        if ok { Phase::Staged } else { Phase::Error },
                        0,
                        0,
                        cx,
                    );
                    cx.notify()
                });
            }
        })
        .detach();
    }

    pub(super) fn save_desktop_file(
        &self,
        id: String,
        generation: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let ctrl = self.rdp_vnc_controller.clone();
        let Ok(session) = ctrl.get_session(&id) else {
            return;
        };
        if !allowed(&id, false) || !connected(&ctrl, &id, &session) {
            return;
        }
        let Some(offer) = ctrl.snapshot(&id).and_then(|s| {
            s.clipboard_files
                .into_iter()
                .find(|f| f.generation == generation && f.index == index && !f.is_directory)
        }) else {
            return;
        };
        let picker =
            cx.prompt_for_new_path(&dirs::download_dir().unwrap_or_default(), Some(&offer.name));
        let handle = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            let active = ctrl.clone();
            let sid = id.clone();
            let source = session.clone();
            let name = offer.name.clone();
            let (tx, rx) = async_channel::bounded(1);
            let task = handle.spawn(async move {
                download(
                    &*source,
                    &offer,
                    &path,
                    || {
                        allowed(&sid, false)
                            && connected(&active, &sid, &source)
                            && active
                                .snapshot(&sid)
                                .is_some_and(|s| s.clipboard_files.contains(&offer))
                    },
                    |pos, size| {
                        let _ = tx.try_send((pos, size));
                    },
                )
                .await
            });
            while let Ok((pos, size)) = rx.recv().await {
                if connected(&ctrl, &id, &session) {
                    let _ = this.update(cx, |_, cx| {
                        report(&id, false, 1, &name, Phase::Transferring, pos, size, cx);
                        cx.notify()
                    });
                }
            }
            let result = task.await.ok().and_then(Result::ok);
            if connected(&ctrl, &id, &session) {
                let _ = this.update(cx, |_, cx| {
                    let size = result.unwrap_or_default();
                    report(
                        &id,
                        false,
                        1,
                        &name,
                        if result.is_some() {
                            Phase::Completed
                        } else {
                            Phase::Error
                        },
                        size,
                        size,
                        cx,
                    );
                    cx.notify()
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "clipboard_files_tests.rs"]
mod tests;
