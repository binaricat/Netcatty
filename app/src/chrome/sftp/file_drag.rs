//! The native drag payload keeps the originating filesystem and selected paths together.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct FileDrag {
    pub source: SftpPaneSide,
    pub tab: String,
    pub key: String,
    connection: uuid::Uuid,
    pub paths: Arc<[String]>,
    label: String,
    bg: Hsla,
    fg: Hsla,
}

impl FileDrag {
    pub(super) fn new(
        side: SftpPaneSide,
        tab: &SftpTabState,
        path: &str,
        selected: Option<Arc<[String]>>,
        tokens: &NetcattyTokens,
    ) -> Self {
        let paths = selected.unwrap_or_else(|| Arc::from([path.to_owned()]));
        let name = netcatty_sftp_core::path::path_leaf(path).unwrap_or(path);
        let label = if paths.len() == 1 {
            name.to_owned()
        } else {
            format!("{name} +{}", paths.len() - 1)
        };
        Self {
            source: side,
            tab: tab.id.clone(),
            key: tab.fs_key.clone(),
            connection: tab.clipboard_connection,
            paths,
            label,
            bg: tokens.popover,
            fg: tokens.foreground,
        }
    }
    pub(super) fn local_payload(&self) -> Option<ExternalDragPayload> {
        if self.key != crate::chrome::sftp::state::LOCAL_FS_KEY
            || self.paths.is_empty()
            || self.paths.len() > 4096
        {
            return None;
        }
        let mut entries = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for value in self.paths.iter() {
            let path = std::path::Path::new(value);
            if !path.is_absolute() || value.contains('\0') {
                return None;
            }
            #[cfg(windows)]
            if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::UNC(_, _)))
            {
                return None;
            }
            if !seen.insert(value) {
                continue;
            }
            let info = std::fs::metadata(path).ok()?;
            if !info.is_file() && !info.is_dir() {
                return None;
            }
            entries.push((path.to_owned(), info.is_dir()));
        }
        Some(ExternalDragPayload::Files(FileDragPaths::new(entries)))
    }

    pub(super) fn drop_on(
        &self,
        side: SftpPaneSide,
        tab: &str,
        key: &str,
        directory: &str,
    ) -> SftpAction {
        SftpAction::DropFileRows {
            source: self.source,
            source_tab: self.tab.clone(),
            source_key: self.key.clone(),
            source_connection: self.connection,
            paths: self.paths.clone(),
            side,
            tab: tab.into(),
            key: key.into(),
            directory: directory.into(),
        }
    }
}

impl SftpTabState {
    // Like clipboard entries, drag sources can outlive a reconnect to the
    // same endpoint in the same tab. Native ExternalPaths have no such owner.
    pub(crate) fn matches_file_drag_source(
        &self,
        id: &str,
        key: &str,
        connection: uuid::Uuid,
    ) -> bool {
        self.id == id
            && self.fs_key == key
            && self.clipboard_connection == connection
            && self.connection_status == crate::chrome::sftp::SftpConnectionStatus::Connected
            && !self.reconnecting
    }
}

// Attach Escape to the drag image. A virtual row can disappear while the
// pointer is held and keyboard focus may still belong to the other pane.
pub(super) struct FileDragImage {
    payload: FileDrag,
    _escape: Subscription,
}

impl FileDragImage {
    pub(super) fn start(payload: &FileDrag, window: &Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            payload: payload.clone(),
            _escape: cancel_drag_on_escape(window, cx),
        })
    }
}

pub(super) fn cancel_drag_on_escape<T: 'static>(window: &Window, cx: &mut Context<T>) -> Subscription {
    let owner = window.window_handle();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() == owner
            && event.keystroke.key == "escape"
            && cx.stop_active_drag(window)
        {
            window.prevent_default();
            cx.stop_propagation();
        }
    })
}

impl Render for FileDragImage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(self.payload.bg)
            .text_color(self.payload.fg)
            .text_size(px(12.))
            .child(Icon::new(IconName::File).size(px(14.)))
            .child(self.payload.label.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn local_file_drag_expires_when_tab_is_replaced() {
        use crate::chrome::sftp::state::{LOCAL_FS_KEY, make_tab};
        let local = || make_tab("tab", "local", true, None, LOCAL_FS_KEY, "/files", false);
        let tab = local();
        let drag = FileDrag::new(
            SftpPaneSide::Left,
            &tab,
            "/files/b",
            None,
            &NetcattyTokens::midnight(),
        );
        assert_eq!(drag.paths.as_ref(), &["/files/b"]);
        assert!(tab.matches_file_drag_source(&drag.tab, &drag.key, drag.connection));
        assert!(!local().matches_file_drag_source(&drag.tab, &drag.key, drag.connection));
    }

    #[::core::prelude::v1::test]
    fn file_drag_source_expires_on_same_host_reconnect() {
        use crate::chrome::sftp::state::{ConnectionStatus, make_tab};
        let mut tab = make_tab("tab", "host", false, None, "host:one", "/files", false);
        tab.connection_status = ConnectionStatus::Connected;
        let selection: Arc<[String]> = Arc::from(["/files/a".into(), "/files/b".into()]);
        let drag = FileDrag::new(
            SftpPaneSide::Left,
            &tab,
            "/files/a",
            Some(selection.clone()),
            &NetcattyTokens::midnight(),
        );
        let SftpAction::DropFileRows {
            source_tab,
            source_key,
            source_connection,
            paths,
            ..
        } = drag.drop_on(SftpPaneSide::Right, "dest", "local", "/to")
        else {
            panic!("expected internal file drop");
        };
        assert_eq!(paths, selection);
        let matches = |tab: &SftpTabState| {
            tab.matches_file_drag_source(&source_tab, &source_key, source_connection)
        };
        assert!(matches(&tab));
        tab.reconnecting = true;
        assert!(!matches(&tab));
        tab.reconnecting = false;
        tab.clipboard_connection = uuid::Uuid::new_v4();
        assert!(!matches(&tab));
    }

    #[::core::prelude::v1::test]
    fn outbound_file_drag_requires_absolute_existing_files_and_preserves_path_spelling() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("name with spaces");
        std::fs::write(&file, b"original bytes").unwrap();
        let dir = root.path().join("directory");
        std::fs::create_dir(&dir).unwrap();
        let make = |paths: Vec<String>| FileDrag {
            source: SftpPaneSide::Left,
            tab: "tab".into(),
            connection: uuid::Uuid::new_v4(),
            key: crate::chrome::sftp::state::LOCAL_FS_KEY.into(),
            paths: paths.into(),
            label: "local".into(),
            bg: rgb(0).into(),
            fg: rgb(0).into(),
        };
        let file_name = file.to_str().unwrap().to_owned();
        let mut remote = make(vec![file_name.clone()]);
        remote.key = "host:one".into();
        assert!(remote.local_payload().is_none());
        let dir_name = dir.to_str().unwrap().to_owned();
        let Some(ExternalDragPayload::Files(payload)) =
            make(vec![file_name.clone(), dir_name, file_name.clone()]).local_payload()
        else {
            panic!("local drag payload")
        };
        assert_eq!(
            payload.entries(),
            &[(file.clone(), false), (dir.clone(), true)]
        );
        assert!(make(vec![file_name, "relative".into()])
            .local_payload()
            .is_none());
        assert!(make(vec![root
            .path()
            .join("absent")
            .to_string_lossy()
            .into_owned()])
        .local_payload()
        .is_none());
        #[cfg(unix)]
        {
            let link = root.path().join("link");
            std::os::unix::fs::symlink(&dir, &link).unwrap();
            let exact = link.join("..").join("name with spaces");
            let Some(ExternalDragPayload::Files(payload)) =
                make(vec![exact.to_str().unwrap().into()]).local_payload()
            else {
                panic!("preserve link traversal")
            };
            assert_eq!(payload.entries(), &[(exact, false)]);
        }
    }
}
