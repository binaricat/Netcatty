//! A genuine first-run import failure is recoverable without entering the
//! normal shell. In particular, do not instantiate a new settings or vault
//! runtime here: an empty settings file alone would suppress a later import.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use netcatty_domain::{DomainError, FileVaultStore};

mod flow;

const GENERAL: &str = "Netcatty could not safely finish importing the previous profile. It may be locked, in use, unreadable or contain unsupported data. Close the previous app and retry. Your original profile is unchanged.\nNetcatty 暂时无法安全完成资料导入。原资料可能已锁定、正在使用、无法读取或包含暂不支持的数据。请关闭原版本后重试。原资料未修改。";
const KEEP_FILES: &str = "Keep the original and native profile folders, including hidden recovery files. No empty vault will be created. If retry still fails, open the previous version with its original profile and recover any new data separately.\n请保留原资料及新版本资料目录，包括隐藏的恢复文件。本页面不会创建空资料库。如仍无法导入，请使用原版本打开原资料，并单独恢复新版本中新增的数据。";
const RECEIPT: &str = "Netcatty could not verify the pending import. Keep both profile folders and all hidden recovery files. Do not delete the recovery receipt. Close the previous app and retry.\nNetcatty 暂时无法验证未完成的导入。请保留两个资料目录及隐藏恢复文件，不要删除恢复标记。关闭原版本后重试。";
#[cfg(target_os = "linux")]
const LOCK: &str = "Cannot verify the original lock. System unlock and unknown lock formats are unsupported. Keep both profiles and reopen the previous version.\n无法验证原版本应用锁。暂不支持系统解锁或未知锁格式。请保留两个资料目录，并用原版本打开资料。";
#[cfg(target_os = "linux")]
const SECRET: &str = "Netcatty could not safely access credentials. Your original profile is unchanged.\n\nShared Chromium entry in KWallet: unlocking cannot enable import. Keep the profile and wallet and use the previous version under the same account.\n\nNetcatty-only Secret Service entry: quit the previous app, unlock the original keyring, allow access and saving, then retry.\n\n无法安全访问凭据，原资料未修改。若使用 KWallet 共享 Chromium 条目，解锁也无法导入。请保留原资料和钱包，用原账户打开原版本。若使用 Netcatty 专属 Secret Service 条目，请退出原版本，解锁原密钥环并允许读写，再重试。";

enum Route {
    Ready,
    #[cfg(target_os = "linux")]
    Locked,
}

type Boot = Box<dyn FnOnce(bool, &mut App)>;

fn check() -> Result<Route, &'static str> {
    #[cfg(target_os = "linux")]
    match FileVaultStore::default_isolated().and_then(|store| store.locked_import_required()) {
        Ok(true) => return Ok(Route::Locked),
        Err(_) => return Err(LOCK),
        Ok(false) => (),
    }

    crate::runtime::vault_runtime::VaultRuntime::import_desktop_snapshot(
        crate::confirm_forward_start,
    )
    .map_err(|error| match error {
        DomainError::UnsupportedTotpPrompt => crate::UNSUPPORTED_TOTP_MESSAGE,
        DomainError::InterruptedVaultApply => crate::INTERRUPTED_RESTORE,
        #[cfg(target_os = "linux")]
        DomainError::SecretStore(_) => SECRET,
        _ => GENERAL,
    })?;

    crate::upgrade_startup::begin(
        || Ok(()),
        || {
            FileVaultStore::default_isolated()
                .and_then(|store| store.desktop_import_pending())
                .map_err(|error| error.to_string())
        },
    )
    .map_err(|_| RECEIPT)?;
    Ok(Route::Ready)
}

fn resume(route: Route, boot: Boot, from_recovery: bool, cx: &mut App) {
    match route {
        Route::Ready => boot(from_recovery, cx),
        #[cfg(target_os = "linux")]
        Route::Locked => crate::locked_import::show(cx),
    }
}

pub(super) fn start(boot: impl FnOnce(bool, &mut App) + 'static, cx: &mut App) {
    let mut pending: Option<Boot> = Some(Box::new(boot));
    match flow::advance(&mut pending, check) {
        Ok(Some((boot, route))) => resume(route, boot, false, cx),
        Ok(None) => (),
        Err(message) => show(message, pending, cx),
    }
}

struct Recovery {
    message: &'static str,
    pending: Option<Boot>,
    focus: FocusHandle,
}

fn show(message: &'static str, pending: Option<Boot>, cx: &mut App) {
    let dimensions = size(px(740.), px(590.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None, dimensions, cx,
        ))),
        window_min_size: Some(size(px(560.), px(440.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Netcatty".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    // This is the only window on genuine failure. No normal shell, theme
    // persistence, vault/settings, tray, plugin, forwarding or startup
    // session services are constructed until the import gate succeeds.
    if gpui_kit::open_window(options, cx, |window, cx| {
        let focus = cx.focus_handle().tab_stop(true);
        window.focus(&focus, cx);
        cx.new(|_| Recovery {
            message,
            pending,
            focus,
        })
    })
    .is_err()
    {
        eprintln!("Netcatty could not open its recovery window. Keep both profiles and retry.");
    }
}

impl Recovery {
    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match flow::advance(&mut self.pending, check) {
            Ok(Some((boot, route))) => {
                let recovery = window.window_handle();
                cx.defer(move |cx| {
                    // Open the next window before removing this one, so no
                    // transient last-window close can quit the application.
                    resume(route, boot, true, cx);
                    let _ = recovery.update(cx, |_, window, _| window.remove_window());
                });
            }
            Ok(None) => (),
            Err(message) => self.message = message,
        }
        cx.notify();
    }
}

impl Render for Recovery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &gpui_kit::component::Theme::global(cx).colors;
        div()
            .id("desktop-migration-recovery")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .p_6()
            .gap_4()
            .track_focus(&self.focus)
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Profile recovery · 资料恢复"),
            )
            .child(
                div()
                    .id("recovery-details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().text_sm().child(self.message))
                    .child(div().text_sm().child(KEEP_FILES)),
            )
            .child(
                div().flex().justify_end().gap_3().child(
                    div()
                        .id("retry-import")
                        .role(Role::Button)
                        .aria_label("Retry migration")
                        .px_4()
                        .py_2()
                        .rounded_md()
                        .bg(colors.primary)
                        .text_color(colors.primary_foreground)
                        .cursor_pointer()
                        .child("Retry · 重试")
                        .on_click(cx.listener(|this, _, window, cx| this.retry(window, cx))),
                ),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() == "enter" {
                    this.retry(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }
}
