use super::super::manager_titles::{
    self,
    feedback::{Batch, Confirmation, Status},
};
use super::*;

pub(super) fn summary(
    batch: &Batch,
    dispatch: &SidePanelDispatcher,
    labels: Labels,
    t: &UiTokens,
) -> Div {
    let mut updated = 0;
    let mut unchanged = 0;
    let mut skipped = 0;
    let mut failed = 0;
    for status in batch.rows.values() {
        match status {
            Status::Updated => updated += 1,
            Status::Unchanged => unchanged += 1,
            Status::Skipped(_) => skipped += 1,
            Status::Failed(_) => failed += 1,
            _ => {}
        }
    }
    let done = updated + unchanged + skipped + failed;
    let total = batch.rows.len();
    let counts = labels.format(
        "ai.chat.titleFeedback.summary",
        &[
            ("updated", &updated.to_string()),
            ("unchanged", &unchanged.to_string()),
            ("skipped", &skipped.to_string()),
            ("failed", &failed.to_string()),
        ],
    );
    let progress = labels.format(
        "ai.chat.titleFeedback.progress",
        &[("done", &done.to_string()), ("total", &total.to_string())],
    );
    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .border_b_1()
        .border_color(t.border.alpha(0.4))
        .bg(t.muted.alpha(0.25))
        .px(px(12.))
        .py(px(8.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(
            div()
                .id("ai-manager-title-progress")
                .debug_selector(|| "ai-manager-title-progress".into())
                .role(Role::Status)
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.foreground)
                        .child(progress),
                )
                .child(div().text_color(t.muted_foreground).child(counts)),
        )
        .when(done == total && failed > 0, |body| {
            let ids = batch.failures();
            let d = dispatch.clone();
            body.child(
                button(
                    "ai-manager-title-retry",
                    labels.text("ai.chat.titleFeedback.retryFailed").into(),
                    None,
                    t,
                    true,
                    move |w, cx| fire(&d, Action::Titles(ids.clone()), w, cx),
                )
                .p_0()
                .underline(),
            )
        })
}

pub(super) fn row(ix: usize, status: Status, labels: Labels, t: &UiTokens) -> Div {
    let text = |key: &str| {
        labels
            .lookup(&format!("ai.chat.titleFeedback.{key}"))
            .unwrap_or_default()
    };
    let key = status.key();
    let label = match status {
        Status::Skipped(reason) | Status::Failed(reason) => {
            format!("{} — {}", text(key), text(reason))
        }
        _ => text(key).to_owned(),
    };
    div()
        .debug_selector(move || format!("ai-manager-title-{ix}-{key}"))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(if matches!(status, Status::Failed(_)) {
            t.destructive
        } else {
            t.muted_foreground
        })
        .child(label)
}

pub(super) fn confirm(
    panel: &Panel,
    state: &AiChatPanelState,
    request: Confirmation,
    labels: Labels,
    t: &UiTokens,
) -> NcConfirmDialog {
    let message = if request.bulk {
        labels.format(
            "ai.chat.managerConfirmProtectedBatch",
            &[("n", &request.approvals.len().to_string())],
        )
    } else {
        let title = request
            .approvals
            .values()
            .next()
            .map(|a| a.0.as_str())
            .unwrap_or_default();
        labels.format("ai.chat.managerConfirmProtectedSingle", &[("title", title)])
    };
    let state = state.clone();
    let p = panel.clone();
    let p2 = p.clone();
    NcConfirmDialog::new(
        "ai-manager-title-dialog",
        labels.text("ai.chat.managerConfirmProtectedTitle"),
        message,
        t,
    )
    .confirm_label(labels.text("ai.chat.managerConfirmProtectedProceed"))
    .cancel_label(labels.text("common.cancel"))
    .on_confirm(move |_, w, cx| {
        let request = p.lock().manager.title_confirmation.take();
        if let Some(request) = request {
            manager_titles::confirmed(w.window_handle().window_id(), &state, request, cx);
            cx.refresh_windows();
        }
    })
    .on_dismiss(move |_, cx| update(&p2, cx, |m| m.title_confirmation = None))
}
