//! Streamdown's GFM table actions. Keep the original Markdown for rendering and rich copy.
use super::*;
#[path = "table/fullscreen.rs"]
mod fullscreen;
use gpui_kit::base::text::{
    markdown_ast::Node, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
};
use std::sync::RwLock;
use std::time::Instant;

pub enum TableExport {
    Copy {
        text: String,
        html: String,
    },
    Download {
        filename: &'static str,
        text: String,
    },
}
pub type ExportTable = fn(TableExport, &mut App) -> bool;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Markdown,
    Csv,
    Tsv,
}
impl Format {
    fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
        }
    }
    fn cell(self, cell: &str) -> String {
        match self {
            Self::Markdown => cell.replace('\\', "\\\\").replace('|', "\\|"),
            Self::Csv if cell.contains([',', '\n', '"']) => {
                format!("\"{}\"", cell.replace('"', "\"\""))
            }
            Self::Tsv => cell
                .replace('\t', "\\t")
                .replace('\n', "\\n")
                .replace('\r', "\\r"),
            _ => cell.into(),
        }
    }
}

struct Table {
    source: SharedString,
    rows: Vec<Vec<String>>,
    rich: Vec<Vec<String>>,
    align: Vec<gpui_kit::base::text::markdown_ast::AlignKind>,
    offset: usize,
}
fn cell_text(node: &Node, output: &mut String) {
    if matches!(
        node,
        Node::Html(_) | Node::Image(_) | Node::ImageReference(_) | Node::Break(_)
    ) {
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            cell_text(child, output);
        }
    } else {
        output.push_str(&node.to_string());
    }
}
fn parse(node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
    let Node::Table(t) = node else { return None };
    let columns = t.align.len();
    let mut rows = Vec::with_capacity(t.children.len());
    let mut rich = Vec::with_capacity(t.children.len());
    for row in &t.children {
        let Node::TableRow(row) = row else { continue };
        let mut values: Vec<_> = row
            .children
            .iter()
            .take(columns)
            .map(|cell| {
                let mut value = String::new();
                cell_text(cell, &mut value);
                value.trim().to_string()
            })
            .collect();
        values.resize(columns, String::new());
        rows.push(values);
        let mut formatted: Vec<String> = row
            .children
            .iter()
            .take(columns)
            .map(|cell| {
                let Some(children) = cell.children() else {
                    return String::new();
                };
                let Some((first, last)) = children.first().zip(children.last()) else {
                    return String::new();
                };
                first
                    .position()
                    .zip(last.position())
                    .and_then(|(a, b)| cx.source().get(a.start.offset..b.end.offset))
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        formatted.resize(columns, String::new());
        rich.push(formatted);
    }
    let source: SharedString = cx.node_source(node)?.into();
    let offset = cx.offset() + node.position()?.start.offset;
    let table = Arc::new(Table {
        source: source.clone(),
        rows,
        rich,
        align: t.align.clone(),
        offset,
    });
    let text = table.text(Format::Tsv);
    Some(
        MarkdownNode::new("netcatty-table", table)
            .text(text)
            .markdown(source),
    )
}
impl Table {
    fn text(&self, format: Format) -> String {
        let delim = match format {
            Format::Markdown => " | ",
            Format::Csv => ",",
            Format::Tsv => "\t",
        };
        let mut out = Vec::with_capacity(self.rows.len() + 1);
        for (i, row) in self.rows.iter().enumerate() {
            let value = row
                .iter()
                .map(|c| format.cell(c))
                .collect::<Vec<_>>()
                .join(delim);
            if format == Format::Markdown {
                out.push(format!("| {value} |"));
                if i == 0 {
                    out.push(format!("| {} |", vec!["---"; row.len()].join(delim)));
                }
            } else {
                out.push(value);
            }
        }
        out.join("\n")
    }
    fn export(&self, format: Format, copy: bool) -> Option<TableExport> {
        let text = self.text(format);
        if copy {
            let html =
                ::markdown::to_html_with_options(&self.source, &::markdown::Options::gfm()).ok()?;
            Some(TableExport::Copy {
                text,
                html: html.trim().to_owned(),
            })
        } else {
            Some(TableExport::Download {
                filename: match format {
                    Format::Csv => "table.csv",
                    Format::Markdown => "table.md",
                    Format::Tsv => return None,
                },
                text,
            })
        }
    }
}

pub(super) fn register(
    layout: super::blocks::CurrentLayout,
    config: Arc<RwLock<Options>>,
) -> MarkdownExtensions {
    let parser_layout = layout.clone();
    MarkdownExtensions::default()
        .block_parser(move |node, cx| {
            let table = parse(node, cx)?;
            parser_layout.prepare_table(cx.offset() + node.position()?.start.offset);
            Some(table)
        })
        .block_renderer("netcatty-table", move |node, w, cx| {
            let Some(table) = node.data::<Arc<Table>>() else {
                return div().into_any_element();
            };
            let options = config.read().unwrap().clone();
            layout.wrap(table.offset, render(table.clone(), options, w, cx))
        })
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Command {
    Copy,
    Download,
    Fullscreen,
    Exit,
}
impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Download => "download",
            Self::Fullscreen => "fullscreen",
            Self::Exit => "exit",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Copy => "Copy table",
            Self::Download => "Download table",
            Self::Fullscreen => "View fullscreen",
            Self::Exit => "Exit fullscreen",
        }
    }
}
#[derive(Default)]
struct Controls {
    menu: Option<(Command, Bounds<Pixels>)>,
    fullscreen: bool,
    return_focus: Option<FocusHandle>,
    dialog_focus: Option<FocusHandle>,
    grid_widths: Option<fullscreen::Widths>,
    copied_until: Option<Instant>,
}
fn exit(state: &Entity<Controls>, w: &mut Window, cx: &mut App) {
    if let Some(handle) = state.update(cx, |s, _| {
        s.menu = None;
        s.fullscreen = false;
        s.return_focus.take()
    }) {
        handle.focus(w, cx);
    }
    w.refresh();
}
fn button(
    command: Command,
    id: String,
    state: &Entity<Controls>,
    o: &Options,
    cx: &App,
) -> AnyElement {
    let t = o.tokens;
    let icon = match command {
        Command::Copy
            if state
                .read(cx)
                .copied_until
                .is_some_and(|deadline| cx.background_executor().now() < deadline) =>
        {
            IconName::Check
        }
        Command::Copy => IconName::Copy,
        Command::Download => IconName::Download,
        Command::Fullscreen => IconName::Maximize2,
        Command::Exit => IconName::X,
    };
    let local = state.clone();
    let activate: MenuTrigger = Box::new(move |bounds, w, cx| {
        if command == Command::Exit {
            exit(&local, w, cx);
            return;
        }
        local.update(cx, |s, cx| match command {
            Command::Fullscreen => {
                s.menu = None;
                s.fullscreen = true;
                s.return_focus = w.focused(cx);
                let f = cx.focus_handle();
                f.focus(w, cx);
                s.dialog_focus = Some(f.clone());
                w.on_next_frame(move |w, cx| {
                    if f.is_rendered(w) {
                        f.focus(w, cx);
                    }
                });
            }
            _ => {
                s.menu = if s.menu.is_some_and(|(current, _)| current == command) {
                    None
                } else {
                    Some((command, bounds))
                };
            }
        });
        w.refresh();
    });
    let selector = id.clone();
    let mut el = div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(command.title())
        .size(px(if command == Command::Exit { 28. } else { 22. }))
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.muted_foreground)
        .hover(move |e| e.text_color(t.foreground))
        .child(Icon::new(icon).size(px(if command == Command::Exit { 20. } else { 14. })));
    if !o.streaming || command == Command::Exit {
        el = bind_menu_trigger(el.cursor_pointer(), activate);
    } else {
        use gpui_kit::base::A11yDisabledExt as _;
        return el.opacity(0.5).a11y_disabled(true).into_any_element();
    }
    el.into_any_element()
}
fn toolbar(
    table: &Table,
    state: &Entity<Controls>,
    o: &Options,
    full: bool,
    cx: &App,
) -> AnyElement {
    let context = if full { "full" } else { "inline" };
    let streaming = o.streaming;
    div()
        .debug_selector(move || {
            if streaming {
                "ai-table-controls-streaming".into()
            } else {
                "ai-table-controls-ready".into()
            }
        })
        .w_full()
        .flex()
        .justify_end()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .children(
            [
                Command::Copy,
                Command::Download,
                if full {
                    Command::Exit
                } else {
                    Command::Fullscreen
                },
            ]
            .into_iter()
            .map(|command| {
                button(
                    command,
                    format!("ai-table-{context}-{}-{}", table.offset, command.name()),
                    state,
                    o,
                    cx,
                )
            }),
        )
        .into_any_element()
}
fn popup(
    table: &Arc<Table>,
    state: &Entity<Controls>,
    options: &Options,
    fullscreen: bool,
    cx: &App,
) -> Option<AnyElement> {
    let (command, anchor) = state.read(cx).menu?;
    let t = options.tokens;
    let copy = command == Command::Copy;
    let formats: &[Format] = if copy {
        &[Format::Markdown, Format::Csv, Format::Tsv]
    } else {
        &[Format::Csv, Format::Markdown]
    };
    let dismiss = state.clone();
    let menu = div()
        .id("ai-table-format-menu")
        .debug_selector(|| "ai-table-format-menu".into())
        .role(Role::Menu)
        .occlude()
        .min_w(px(120.))
        .flex()
        .flex_col()
        .rounded(px(6.))
        .overflow_hidden()
        .border_1()
        .border_color(t.border)
        .bg(t.background)
        .shadow_lg()
        .on_mouse_down_out(move |ev, w, cx| {
            if ev.button == MouseButton::Left && !anchor.contains(&ev.position) {
                dismiss.update(cx, |s, _| s.menu = None);
                w.refresh();
            }
        })
        .children(formats.iter().copied().map(|format| {
            let id = format!("ai-table-format-{}", format.label());
            let selector = id.clone();
            let activate = state.clone();
            let table = table.clone();
            let write = options.export;
            let select = Rc::new(move |w: &mut Window, cx: &mut App| {
                let Some(output) = table.export(format, copy) else {
                    return;
                };
                if !write(output, cx) {
                    return;
                }
                activate.update(cx, |s, cx| {
                    s.menu = None;
                    if s.fullscreen {
                        if let Some(focus) = &s.dialog_focus {
                            focus.focus(w, cx);
                        }
                    }
                    if copy {
                        let duration = Duration::from_secs(2);
                        s.copied_until = Some(cx.background_executor().now() + duration);
                        let timer = cx.background_executor().timer(duration);
                        cx.spawn(async move |_, cx| {
                            timer.await;
                            cx.update(|cx| cx.refresh_windows());
                        })
                        .detach();
                    }
                });
                w.refresh();
            });
            let key = select.clone();
            div()
                .id(SharedString::from(id))
                .debug_selector(move || selector.clone())
                .role(Role::MenuItem)
                .aria_label(format.label())
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(t.foreground)
                .hover(move |s| s.bg(t.muted.alpha(0.4)))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    select(w, cx);
                })
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        key(w, cx);
                    }
                })
                .child(format.label())
        }));
    Some(
        deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .position(point(anchor.right(), anchor.bottom() + px(4.)))
                .snap_to_window_with_margin(px(4.))
                .child(menu),
        )
        .with_priority(if fullscreen {
            netcatty_ui::overlay::Z_DIALOG + 1
        } else {
            netcatty_ui::overlay::Z_POPOVER
        })
        .into_any_element(),
    )
}
fn body(table: &Table, o: &Options, full: bool, w: &Window) -> AnyElement {
    let link = o.link.clone();
    TextView::markdown(
        (
            SharedString::from(if full { "full-table" } else { "inline-table" }),
            table.offset,
        ),
        table.source.clone(),
    )
    .style(super::style(o.tokens, w))
    .text_size(px(13.))
    .line_height(px(21.125))
    .selectable(true)
    .on_link_click(move |url, event, w, cx| {
        if event.standard_click() {
            link(url, w, cx);
        }
    })
    .into_any_element()
}
fn render(table: Arc<Table>, options: Options, w: &mut Window, cx: &mut App) -> AnyElement {
    let t = options.tokens;
    let state = w.use_keyed_state(("chat-table-controls", table.offset), cx, |_, _| {
        Controls::default()
    });
    let fullscreen = state.read(cx).fullscreen;
    let mut frame = div()
        .id(("chat-table", table.offset))
        .debug_selector(|| "ai-markdown-table".into())
        .w_full()
        .min_w_0()
        .p(px(8.))
        .gap(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.card)
        .flex()
        .flex_col()
        .child(toolbar(&table, &state, &options, false, cx))
        .child(body(&table, &options, false, w));
    if fullscreen {
        let size = w.viewport_size();
        let close = state.clone();
        let focus = state.read(cx).dialog_focus.clone();
        let full = div()
            .id("ai-table-fullscreen")
            .debug_selector(|| "ai-table-fullscreen".into())
            .role(Role::Dialog)
            .aria_label("View fullscreen")
            .when_some(focus, |el, f| el.track_focus(&f))
            .occlude()
            .w(size.width)
            .h(size.height)
            .p(px(16.))
            .gap(px(16.))
            .flex()
            .flex_col()
            .bg(t.background)
            .on_key_down(move |e, w, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    exit(&close, w, cx);
                }
            })
            .child(toolbar(&table, &state, &options, true, cx))
            .child(fullscreen::grid(&table, &options, &state, w, cx));
        frame = frame.child(
            deferred(anchored().position(point(px(0.), px(0.))).child(full))
                .with_priority(netcatty_ui::overlay::Z_DIALOG),
        );
    }
    frame
        .children(popup(&table, &state, &options, fullscreen, cx))
        .into_any_element()
}
