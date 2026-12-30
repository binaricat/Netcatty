use futures::{FutureExt as _, future::LocalBoxFuture};
use gpui_kit::{Context, PathPromptOptions, Window};
use std::path::PathBuf;

/// Match the application name returned by Electron's native picker, including
/// paths imported from a different operating system.
pub(crate) fn application_name(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match file.rsplit_once('.') {
        Some((name, suffix)) if !suffix.is_empty() => name,
        _ => file,
    }
}

pub(crate) fn options(os: &str) -> (&'static str, &'static str, &'static [&'static str]) {
    match os {
        "windows" => (
            r"C:\Program Files",
            "Executables",
            &["exe", "com", "bat", "cmd"],
        ),
        "macos" => ("/Applications", "Applications", &["app"]),
        _ => ("/usr/bin", "All Files", &["*"]),
    }
}

pub(crate) fn choose<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
) -> LocalBoxFuture<'static, anyhow::Result<Option<PathBuf>>> {
    const TITLE: &str = "Select Application";
    if cx.is_test() {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(TITLE.into()),
        });
        return async move { Ok(picker.await??.and_then(|paths| paths.into_iter().next())) }
            .boxed_local();
    }

    let (directory, label, extensions) = options(std::env::consts::OS);
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title(TITLE)
        .set_directory(directory)
        .add_filter(label, extensions);
    async move { Ok(dialog.pick_file().await.map(|file| file.path().to_owned())) }.boxed_local()
}

#[cfg(test)]
mod tests {
    #[test]
    fn application_name_removes_only_the_final_nonempty_suffix() {
        for (path, name) in [
            (r"C:\Program Files\Viewer.EXE", "Viewer"),
            (r"D:\Tool.CMD", "Tool"),
            ("/Applications/Text.Editor.app", "Text.Editor"),
            ("/usr/bin/foo.bar.sh", "foo.bar"),
            ("/bin/nano", "nano"),
            ("Viewer.com", "Viewer"),
            ("tool.", "tool."),
        ] {
            assert_eq!(super::application_name(path), name);
        }
    }
}
