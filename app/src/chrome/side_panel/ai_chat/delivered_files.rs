//! ChatFileReply.tsx – a reply can offer inert text for the user to preview and save.
use super::*;
use netcatty_domain::chat_text_file::{ChatTextFile, split_offers};
use std::{io::Write, path::Path};

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Saved,
    Exists,
    Failed,
    Unavailable,
}
impl Status {
    fn key(self) -> &'static str {
        match self {
            Self::Saved => "ai.chat.deliveredTextFile.saved",
            Self::Exists => "ai.chat.deliveredTextFile.exists",
            Self::Failed => "ai.chat.deliveredTextFile.failed",
            Self::Unavailable => "ai.chat.deliveredTextFile.unavailable",
        }
    }
}
#[derive(Clone, Default)]
struct Card {
    preview: bool,
    saving: bool,
    status: Option<Status>,
}
struct Reply {
    source: String,
    markdown: SharedString,
    files: Vec<Arc<ChatTextFile>>,
    cards: Vec<Card>,
    generation: u64,
}
impl Reply {
    fn new(text: &str, generation: u64) -> Self {
        let parsed = split_offers(text, false);
        let cards = vec![Card::default(); parsed.files.len()];
        Self {
            source: text.to_owned(),
            markdown: parsed.markdown.into_owned().into(),
            files: parsed.files.into_iter().map(Arc::new).collect(),
            cards,
            generation,
        }
    }
}
fn save_to(path: &Path, file: &ChatTextFile) -> Status {
    if !file.valid()
        || !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(file.extension()))
    {
        return Status::Failed;
    }
    let Some(parent) = path.parent() else {
        return Status::Failed;
    };
    let result = (|| -> std::io::Result<()> {
        let mut staging = tempfile::NamedTempFile::new_in(parent)?;
        staging.as_file_mut().write_all(file.content.as_bytes())?;
        staging.as_file_mut().flush()?;
        staging.persist_noclobber(path)?;
        Ok(())
    })();
    match result {
        Ok(()) => Status::Saved,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Status::Exists,
        Err(_) => Status::Failed,
    }
}
fn choose(view: Entity<Reply>, index: usize, cx: &mut App) {
    let Some((file, generation)) = view.update(cx, |reply, cx| {
        let file = reply.files.get(index)?.clone();
        let card = reply.cards.get_mut(index)?;
        if card.saving {
            return None;
        }
        card.status = None;
        card.saving = true;
        cx.notify();
        Some((file, reply.generation))
    }) else {
        return;
    };
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| ".".into());
    let picker = cx.prompt_for_new_path(&dir, Some(&file.name));
    let worker = cx.background_executor().clone();
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        let status = match picker.await {
            Ok(Ok(Some(path))) => Some(worker.spawn(async move { save_to(&path, &file) }).await),
            Ok(Ok(None)) => None,
            Ok(Err(_)) => Some(Status::Failed),
            Err(_) => Some(Status::Unavailable),
        };
        cx.update(|cx| {
            view.update(cx, |reply, cx| {
                if reply.generation == generation {
                    if let Some(card) = reply.cards.get_mut(index) {
                        card.saving = false;
                        card.status = status;
                        cx.notify();
                    }
                }
            });
            cx.refresh_windows();
        });
    })
    .detach();
}
fn action(
    id: String,
    label: &'static str,
    icon: Option<IconName>,
    enabled: bool,
    t: &UiTokens,
    activate: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    let name = id.clone();
    let activate = Rc::new(activate);
    let on_key = activate.clone();
    let t = *t;
    div()
        .id(SharedString::from(id))
        .debug_selector(move || name.clone())
        .rounded(px(4.))
        .text_size(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .when(icon.is_some(), |s| {
            s.px(px(8.))
                .py(px(4.))
                .gap(px(4.))
                .border_1()
                .border_color(t.border)
                .font_weight(FontWeight::MEDIUM)
        })
        .when(icon.is_none(), |s| s.px(px(4.)).py(px(2.)).underline())
        .when_some(icon, |s, i| s.child(Icon::new(i).size(px(14.))))
        .child(label)
        .when(enabled, |s| {
            s.focusable()
                .tab_index(0)
                .cursor_pointer()
                .focus_visible(move |s| s.bg(t.muted))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    activate(cx);
                })
                .on_key_down(move |e, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        on_key(cx);
                    }
                })
        })
        .when(!enabled, |s| s.opacity(0.6))
}
fn card(
    view: &Entity<Reply>,
    file: &ChatTextFile,
    index: usize,
    row: usize,
    state: &Card,
    labels: netcatty_ui::i18n::Messages,
    t: &UiTokens,
) -> AnyElement {
    let card_id = format!("ai-delivered-file-{row}-{index}");
    let el_id = card_id.clone();
    let toggle = view.clone();
    let save = view.clone();
    let prefix = history_search::prefix(&file.content, 32 * 1024);
    let mut shell = div()
        .id(SharedString::from(card_id))
        .debug_selector(move || el_id.clone())
        .w_full()
        .min_w_0()
        .my(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.border)
        .bg(t.muted.alpha(0.35))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(16.))
                .gap_y(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(86.))
                        .items_start()
                        .gap(px(8.))
                        .text_size(px(14.))
                        .child(
                            Icon::new(IconName::FileText)
                                .mt(px(2.))
                                .size(px(16.))
                                .text_color(t.muted_foreground),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(file.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_color(t.muted_foreground)
                                        .child(labels.text("ai.chat.deliveredTextFile.source")),
                                ),
                        ),
                )
                .child(action(
                    format!("ai-delivered-preview-{row}-{index}"),
                    labels.text(if state.preview {
                        "ai.chat.deliveredTextFile.hidePreview"
                    } else {
                        "ai.chat.deliveredTextFile.preview"
                    }),
                    None,
                    true,
                    t,
                    move |cx| {
                        toggle.update(cx, |v, cx| {
                            v.cards[index].preview = !v.cards[index].preview;
                            cx.notify();
                        });
                        cx.refresh_windows();
                    },
                ))
                .child(action(
                    format!("ai-delivered-save-{row}-{index}"),
                    labels.text(if state.saving {
                        "ai.chat.deliveredTextFile.saving"
                    } else {
                        "ai.chat.deliveredTextFile.save"
                    }),
                    Some(IconName::Download),
                    !state.saving,
                    t,
                    move |cx| choose(save.clone(), index, cx),
                )),
        );
    if let Some(status) = state.status {
        let id = format!(
            "ai-delivered-status-{row}-{index}-{}",
            status.key().rsplit('.').next().unwrap()
        );
        shell = shell.child(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .mt(px(8.))
                .text_size(px(14.))
                .child(labels.text(status.key())),
        );
    }
    if state.preview {
        let id = format!("ai-delivered-content-{row}-{index}");
        shell = shell.child(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .mt(px(8.))
                .max_h(px(256.))
                .overflow_y_scroll()
                .overflow_x_hidden()
                .rounded(px(4.))
                .border_1()
                .border_color(t.border)
                .bg(t.background)
                .px(px(8.))
                .py(px(4.))
                .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                .text_size(px(12.))
                .child(prefix.to_owned()),
        );
        if prefix.len() < file.content.len() {
            shell = shell.child(
                div()
                    .id("partial")
                    .debug_selector(|| "ai-delivered-partial".into())
                    .mt(px(4.))
                    .text_size(px(14.))
                    .text_color(t.muted_foreground)
                    .child(labels.text("ai.chat.deliveredTextFile.previewPartial")),
            );
        }
    }
    shell.into_any_element()
}
pub(super) fn render(
    text: &str,
    msg_id: &str,
    session: &str,
    row: usize,
    t: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> (SharedString, Vec<AnyElement>) {
    let id = SharedString::from(format!("ai-delivered:{}:{session}:{msg_id}", session.len()));
    let view = window.use_keyed_state(id, cx, |_, _| Reply::new(text, 0));
    if view.read(cx).source != text {
        view.update(cx, |reply, _| {
            *reply = Reply::new(text, reply.generation + 1)
        });
    }
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let reply = view.read(cx);
    let cards = reply
        .files
        .iter()
        .zip(&reply.cards)
        .enumerate()
        .map(|(i, (file, s))| card(&view, file, i, row, s, labels, t))
        .collect();
    (reply.markdown.clone(), cards)
}
