#[cfg(test)]
use rfd::MessageDialogResult;

#[cfg(not(feature = "ui-tests"))]
pub(crate) const MISSING: &str = "The linked vault is missing or incomplete. Quit both apps. Back up both profile folders. Restore the original netcatty folder in ~/Library/Application Support from a complete backup, then reopen Netcatty. Keep netcatty-gpui and its state files intact.\n\n已关联的资料库缺失或不完整。请退出两个版本并备份两套资料。用完整备份将原 netcatty 文件夹恢复到 ~/Library/Application Support，再重新打开。请保留 netcatty-gpui 及其状态文件。";

#[cfg(test)]
pub(crate) const KEEP: &str = "Keep current / 保留当前库";
#[cfg(test)]
pub(crate) const SWITCH: &str = "Use shared vault / 使用共享资料库";

#[cfg(test)]
pub(crate) fn accepted(answer: MessageDialogResult) -> bool {
    matches!(answer, MessageDialogResult::Custom(label) if label == SWITCH)
}
