use super::*;
use netcatty_transport::{
    sftp::{open_sftp_or_scp, SftpOpenOptions},
    traits::SftpSession,
    types::SftpEntryKind,
};
use std::io::Cursor;

async fn upload_image(
    files: &dyn SftpSession,
    cwd: &str,
    name: &str,
    png: Vec<u8>,
) -> anyhow::Result<String> {
    anyhow::ensure!(
        cwd.starts_with('/') && !cwd.chars().any(char::is_control),
        "Invalid terminal directory"
    );
    let directory = format!("{}/.netcatty-paste-images", cwd.trim_end_matches('/'));
    if let Err(error) = files.mkdir(&directory).await {
        if !files
            .lstat(&directory)
            .await
            .is_ok_and(|entry| entry.kind == SftpEntryKind::Directory)
        {
            return Err(error.into());
        }
    }
    let path = format!("{directory}/{name}");
    let staged = format!("{directory}/.{}.part", uuid::Uuid::new_v4());
    files.create_empty_file(&staged, false).await?;
    let result = async {
        let size = png.len() as u64;
        let (tx, rx) = async_channel::bounded(1);
        tx.try_send(bytes::Bytes::from(png))?;
        drop(tx);
        let written = files.write_stream(&staged, 0, rx, Default::default()).await?;
        anyhow::ensure!(written == size, "Image upload incomplete");
        if let Some(warning) = files.publish_new_file(&staged, &path).await? {
            eprintln!("{warning}");
        }
        Ok::<_, anyhow::Error>(())
    }.await;
    if result.is_err() {
        let _ = files.delete(&staged, false).await;
    }
    result?;
    Ok(
        if path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./~:@%+=,-".contains(&b))
        {
            path
        } else {
            format!("'{}'", path.replace('\'', "'\"'\"'"))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::sftp::LocalFsSession;

    #[tokio::test]
    async fn clipboard_image_conflict_preserves_existing_file_and_cleans_the_stage() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".netcatty-paste-images");
        std::fs::create_dir(&directory).unwrap();
        let name = "netcatty-paste.png";
        let target = directory.join(name);
        std::fs::write(&target, b"existing image").unwrap();
        let files = LocalFsSession::new(Some(root.path().to_owned()));
        let result = upload_image(&files, root.path().to_str().unwrap(), name, b"other image".to_vec()).await;
        assert!(result.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"existing image");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
    }
}

impl NetcattyShell {
    pub(super) fn upload_terminal_clipboard_image(
        &mut self,
        id: &str,
        image: Option<gpui_kit::Image>,
        cx: &mut Context<Self>,
    ) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let failure = messages.text("terminal.clipboardImageUpload.failed");
        let Some(image) = image else {
            toast_error(messages.text("terminal.clipboardImageUpload.noImage"), None);
            return;
        };
        let sessions = &self.workspace_controller.sessions;
        let (Some(terminal), Some(attempt), Some(connection)) = (
            sessions.get_session(id),
            sessions.get_script_output_buffer(id),
            sessions.get_ssh_connection(id),
        ) else {
            toast_error(failure, None);
            return;
        };
        let state = terminal.read(cx);
        if state.protocol != "ssh" || state.status != netcatty_terminal::SessionStatus::Connected {
            return;
        }
        if let Some(reason) = self.session_execution_error(id, cx) {
            toast_error(reason, None);
            return;
        }
        let cwd = state.cwd.clone();
        let mut options = SftpOpenOptions::default();
        if let Some(config) = sessions.session_launch_spec(id).and_then(TerminalLaunchSpec::ssh_config) {
            options.protocol = config.sftp_file_protocol;
            options.single_channel_ssh = config.single_channel_ssh;
        }
        let route = if connection.allows_directory_probe() {
            None
        } else {
            let Some(host) = state
                .host_id
                .as_deref()
                .and_then(|id| self.resolved_session_host(&self.active_tab_id, id))
            else {
                toast_error(failure, None);
                return;
            };
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            Some(self.ssh_file_route(&self.active_tab_id, &entry, true, false, None, cx))
        };
        let id = id.to_string();
        let probe_id = id.clone();
        let name = chrono::Local::now()
            .format("netcatty-paste-%Y%m%d-%H%M%S-%3f.png")
            .to_string();
        let task = TokioRuntime::handle(cx).spawn(async move {
            let cwd = connection
                .terminal_cwd_for_session(&probe_id)
                .await
                .or(cwd)
                .ok_or_else(|| anyhow::anyhow!("Unknown terminal directory"))?;
            let png = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
                let mut output = Cursor::new(Vec::new());
                image::load_from_memory(&image.bytes)?
                    .write_to(&mut output, image::ImageFormat::Png)?;
                Ok(output.into_inner())
            })
            .await??;
            let file_connection = match route {
                None => connection,
                Some(route) => match route.await? {
                    netcatty_transport::remote_desktop::DesktopRoute::Ssh(conn) => conn,
                    netcatty_transport::remote_desktop::DesktopRoute::Direct
                    | netcatty_transport::remote_desktop::DesktopRoute::Proxy(_) => {
                        anyhow::bail!("Missing SSH connection")
                    }
                },
            };
            let (files, _) = open_sftp_or_scp(file_connection, options).await?;
            let result = upload_image(files.as_ref(), &cwd, &name, png).await;
            let _ = files.close().await;
            result
        });
        cx.spawn(async move |shell, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = shell.update(cx, |s, cx| {
                if !s
                    .workspace_controller
                    .sessions
                    .get_script_output_buffer(&id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &attempt))
                {
                    return;
                }
                match result {
                    Ok(path) => terminal.update(cx, |t, cx| {
                        t.paste_clipboard_local_bytes(bytes::Bytes::from(path), cx)
                    }),
                    Err(_) => {
                        toast_error(failure, None);
                    }
                }
            });
        })
        .detach();
    }
}
