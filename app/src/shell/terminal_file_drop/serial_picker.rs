use super::*;
use futures::{future::LocalBoxFuture, FutureExt as _};

pub(super) const SEND_DIRECTORY: &str = "netcatty_terminal_ymodem_send_dir_v1";

fn dialog(
    title: &'static str,
    directory: Option<&std::path::Path>,
    owner: Option<AnyWindowHandle>,
    cx: &mut Context<NetcattyShell>,
) -> rfd::AsyncFileDialog {
    let make = || {
        let dialog = rfd::AsyncFileDialog::new().set_title(title);
        match directory {
            Some(directory) => dialog.set_directory(directory),
            None => dialog,
        }
    };
    owner
        .and_then(|handle| handle.update(cx, |_, window, _| make().set_parent(window)).ok())
        .unwrap_or_else(make)
}

pub(super) fn choose(
    receiving: bool,
    remembered: Option<PathBuf>,
    title: &'static str,
    owner: Option<AnyWindowHandle>,
    cx: &mut Context<NetcattyShell>,
) -> LocalBoxFuture<'static, anyhow::Result<Option<PathBuf>>> {
    if !cx.is_test() {
        // GPUI passes the prompt as the GTK accept label and has no initial-directory option.
        let directory = remembered.filter(|d| !receiving && d.is_absolute() && d.is_dir());
        let dialog = dialog(title, directory.as_deref(), owner, cx);
        return async move {
            let selection = if receiving { dialog.pick_folder().await } else { dialog.pick_file().await };
            Ok(selection.map(|entry| entry.path().to_owned()))
        }.boxed_local();
    }
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: !receiving,
        directories: receiving,
        multiple: false,
        prompt: Some(title.into()),
    });
    async move {
        let selection = picker.await??;
        Ok(selection.and_then(|mut paths| (paths.len() == 1).then(|| paths.remove(0))))
    }
    .boxed_local()
}

pub(super) fn choose_files(
    title: &'static str,
    owner: Option<AnyWindowHandle>,
    cx: &mut Context<NetcattyShell>,
) -> LocalBoxFuture<'static, anyhow::Result<Option<Vec<PathBuf>>>> {
    if !cx.is_test() {
        let dialog = dialog(title, None, owner, cx);
        return async move {
            let selection = dialog.pick_files().await;
            Ok(selection.map(|entries| {
                entries.into_iter().map(|entry| entry.path().to_owned()).collect()
            }))
        }
        .boxed_local();
    }
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(title.into()),
    });
    async move {
        let selection = picker.await??;
        Ok(selection)
    }
    .boxed_local()
}
