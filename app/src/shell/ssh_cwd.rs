use super::*;
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) type CapturedDirectories = BTreeMap<String, String>;

pub(super) enum DirectoryCapture {
    Ready(CapturedDirectories),
    Probing {
        job: tokio::task::JoinHandle<CapturedDirectories>,
        source_generations: Vec<(String, u64)>,
    },
}

impl DirectoryCapture {
    pub(super) fn in_window(
        self,
        shell: &mut NetcattyShell,
        window: &mut Window,
        cx: &mut Context<NetcattyShell>,
        done: impl FnOnce(
                &mut NetcattyShell,
                CapturedDirectories,
                &mut Window,
                &mut Context<NetcattyShell>,
            ) + 'static,
    ) {
        match self {
            Self::Ready(paths) => done(shell, paths, window, cx),
            Self::Probing {
                job,
                source_generations,
            } => {
                cx.spawn_in(window, async move |owner, cx| {
                    let Ok(paths) = job.await else { return };
                    let _ = owner.update_in(cx, |shell, window, cx| {
                        if shell.same_terminal_generations(&source_generations) {
                            done(shell, paths, window, cx);
                        }
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn in_shell(
        self,
        shell: &mut NetcattyShell,
        cx: &mut Context<NetcattyShell>,
        done: impl FnOnce(&mut NetcattyShell, CapturedDirectories, &mut Context<NetcattyShell>)
            + 'static,
    ) {
        match self {
            Self::Ready(paths) => done(shell, paths, cx),
            Self::Probing {
                job,
                source_generations,
            } => {
                cx.spawn(async move |owner, cx| {
                    let Ok(paths) = job.await else { return };
                    let _ = owner.update(cx, |shell, cx| {
                        if shell.same_terminal_generations(&source_generations) {
                            done(shell, paths, cx);
                        }
                    });
                })
                .detach();
            }
        }
    }
}

// Shell hints may be home-relative. Keep the stricter control-character
// guard on live input, even when trimming would remove a leading escape.
fn inherited_shell_directory(path: &str) -> Option<&str> {
    if path.chars().any(char::is_control) {
        return None;
    }
    netcatty_terminal::compose_context::restore_cwd(path)
}

impl NetcattyShell {
    fn same_terminal_generations(&self, sources: &[(String, u64)]) -> bool {
        sources.iter().all(|(id, epoch)| {
            self.workspace_controller.sessions.session_generation(id) == Some(*epoch)
        })
    }

    pub(super) fn capture_ssh_directories(
        &self,
        ids: &[String],
        cx: &App,
    ) -> DirectoryCapture {
        let manager = &self.workspace_controller.sessions;
        let mut paths = BTreeMap::new();
        let mut probes = Vec::new();
        let mut generations = Vec::new();
        for id in ids {
            let Some(entity) = manager.get_session(id) else {
                continue;
            };
            if let Some(epoch) = manager.session_generation(id) {
                generations.push((id.clone(), epoch));
            }
            let session = entity.read(cx);
            let inferred_local = session.protocol == "local" && session.network_target.is_some();
            if session.protocol != "ssh" && !inferred_local {
                continue;
            }
            if session.is_network_device {
                continue;
            }
            // Clone and split use the same shell-quoted cd as session restore.
            // A home-relative hint is valid here even though directory listing
            // and SFTP operations require absolute paths.
            if let Some(path) = session.compose.last_confirmed_cwd.as_deref()
                .and_then(inherited_shell_directory)
            {
                paths.insert(id.clone(), path.to_owned());
                continue;
            }
            // Preserved as a fallback when the live shell can't report its directory.
            if let Some(path) = session.cwd.as_deref()
                .and_then(inherited_shell_directory)
            {
                paths.insert(id.clone(), path.to_owned());
            }
            if inferred_local || session.status != netcatty_terminal::SessionStatus::Connected {
                continue;
            }
            let Some(connection) = manager.get_ssh_connection(id) else {
                continue;
            };
            if connection.allows_directory_probe() {
                probes.push((id.clone(), connection));
            }
        }
        if probes.is_empty() {
            return DirectoryCapture::Ready(paths);
        }
        let job = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            let results =
                futures::future::join_all(probes.into_iter().map(|(id, connection)| async move {
                    let cwd = tokio::time::timeout(
                        Duration::from_millis(1500),
                        connection.terminal_cwd_for_session(&id),
                    )
                    .await
                    .ok()
                    .flatten()
                    .filter(|path| netcatty_terminal::compose_context::valid_posix_path(path));
                    (id, cwd)
                }))
                .await;
            for (id, cwd) in results {
                if let Some(cwd) = cwd {
                    paths.insert(id, cwd);
                }
            }
            paths
        });
        DirectoryCapture::Probing {
            job,
            source_generations: generations,
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn inherited_shell_directory_accepts_home_hints_without_expanding_other_users() {
    for hint in ["~", "~/", "~/O'Brien", "/srv/site"] {
        assert_eq!(inherited_shell_directory(hint), Some(hint));
    }
    assert_eq!(inherited_shell_directory("\u{feff} ~/project "), Some("~/project"));
    for hint in ["~other/site", "relative", "~/line\nbreak", "/srv/site\t", "C:/work"] {
        assert_eq!(inherited_shell_directory(hint), None);
    }
}
