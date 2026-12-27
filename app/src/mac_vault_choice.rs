use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

pub(crate) const MISSING: &str = "The linked vault is missing or incomplete. Quit both apps. Back up both profile folders. Restore the original netcatty folder in ~/Library/Application Support from a complete backup, then reopen Netcatty. Keep netcatty-gpui and its state files intact.\n\n已关联的资料库缺失或不完整。请退出两个版本并备份两套资料。用完整备份将原 netcatty 文件夹恢复到 ~/Library/Application Support，再重新打开。请保留 netcatty-gpui 及其状态文件。";

pub(crate) const KEEP: &str = "Keep current / 保留当前库";
pub(crate) const SWITCH: &str = "Use shared vault / 使用共享资料库";

pub(crate) fn choose_shared() -> bool {
    let answer = MessageDialog::new()
        .set_title("Two Netcatty vaults found / 发现两个资料库")
        .set_description("Keep your current vault or switch to the vault shared with another installed version. The vaults will not merge. Switching hides the current vault and future edits affect the shared vault too. Cancel keeps the current vault.\n\n可继续使用当前资料库，或切换到与其他已安装版本共用的资料库。两库不会合并。切换后当前资料库将隐藏，以后的编辑也会影响共享资料库。取消将保留当前资料库。")
        .set_buttons(MessageButtons::YesNoCancelCustom(KEEP.into(), SWITCH.into(), "Cancel".into()))
        .set_level(MessageLevel::Warning)
        .show();
    accepted(answer)
}

pub(crate) fn accepted(answer: MessageDialogResult) -> bool {
    matches!(answer, MessageDialogResult::Custom(label) if label == SWITCH)
}
