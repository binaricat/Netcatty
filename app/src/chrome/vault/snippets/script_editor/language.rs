use gpui_kit::{
    base::input::{
        DefinitionProvider, Diagnostic, DiagnosticSeverity, EditorState, HoverProvider,
        InputEditsEvent, Rope, RopeExt,
    },
    *,
};
use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};
use std::time::Duration;

use super::semantic::Analysis;
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct Services(RefCell<Option<(Rope, String, Analysis)>>);
impl Services {
    pub(super) fn with<T: Default>(
        &self,
        text: &Rope,
        read: impl FnOnce(&str, &Analysis) -> T,
    ) -> T {
        let mut cache = self.0.borrow_mut();
        if cache.as_ref().is_none_or(|(old, _, _)| old != text) {
            // Larger drafts are parsed only by the debounced background task.
            if text.len() > 256 * 1024 {
                return T::default();
            }
            let source = text.to_string();
            let analysis = Analysis::parse(&source);
            *cache = Some((text.clone(), source, analysis));
        }
        let (_, src, analysis) = cache.as_ref().unwrap();
        read(src, analysis)
    }
}
fn range(text: &Rope, r: std::ops::Range<usize>) -> lsp_types::Range {
    lsp_types::Range::new(
        text.offset_to_position(r.start),
        text.offset_to_position(r.end),
    )
}
impl DefinitionProvider for Services {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Vec<lsp_types::LocationLink>>> {
        let target = self.with(text, |src, analysis| {
            let (origin, decl, _) = analysis.symbol(src, offset)?;
            let selection = range(text, decl);
            Some(lsp_types::LocationLink {
                origin_selection_range: Some(range(text, origin)),
                target_uri: "inmemory:///script.js".parse().ok()?,
                target_range: selection,
                target_selection_range: selection,
            })
        });
        Task::ready(Ok(target.into_iter().collect()))
    }
}
impl HoverProvider for Services {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let local = self.with(text, |src, analysis| {
            if !analysis.in_code(offset) {
                return Some(None);
            }
            let (r, _, tip) = analysis.symbol(src, offset)?;
            Some(Some(Hover {
                range: Some(range(text, r)),
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::PlainText,
                    value: tip,
                }),
            }))
        });
        if let Some(answer) = local {
            return Task::ready(Ok(answer));
        }
        let row = text.offset_to_position(offset).line as usize;
        let start = text.line_start_offset(row);
        let line = text.slice(start..text.line_end_offset(row)).to_string();
        let hovered = netcatty_domain::script_completion::method_at(&line, offset - start).map(
            |(range, method)| Hover {
                range: Some(lsp_types::Range::new(
                    text.offset_to_position(start + range.start),
                    text.offset_to_position(start + range.end),
                )),
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: format!(
                        "`{}` — {}\n\n{}",
                        method.label, method.detail, method.documentation
                    ),
                }),
            },
        );
        Task::ready(Ok(hovered))
    }
}

fn schedule(services: Rc<Services>, editor: &Entity<EditorState>, cx: &mut App) -> Task<()> {
    let text = editor.read(cx).text().clone();
    let weak = editor.downgrade();
    let delay = cx.background_executor().timer(Duration::from_millis(250));
    cx.spawn(async move |cx| {
        delay.await;
        let snapshot = text.clone();
        let (issue, warnings, model) = cx
            .background_executor()
            .spawn(async move {
                if snapshot.len() > 1024 * 1024 {
                    return (None, vec![], None);
                }
                let src = snapshot.to_string();
                let syntax = netcatty_transport::script_runner::javascript_diagnostic(&src);
                let analysis = Analysis::parse(&src);
                let warnings = if syntax.is_none() {
                    analysis.warnings(&src)
                } else {
                    vec![]
                };
                (syntax, warnings, Some((snapshot, src, analysis)))
            })
            .await;
        let _ = weak.update(cx, |state, cx| {
            if state.text() != &text {
                return;
            }
            services.0.replace(model);
            if let Some(diagnostics) = state.diagnostics_mut() {
                diagnostics.clear();
                for (r, message) in warnings {
                    diagnostics.push(
                        Diagnostic::new(
                            text.offset_to_position(r.start)..text.offset_to_position(r.end),
                            message,
                        )
                        .with_severity(DiagnosticSeverity::Warning)
                        .with_source("JavaScript"),
                    );
                }
                if let Some((row, message)) = issue {
                    let from = Position::new(row as u32, 0);
                    let to = text.offset_to_position(text.line_end_offset(row));
                    diagnostics.push(
                        Diagnostic::new(from..to, message)
                            .with_severity(DiagnosticSeverity::Error)
                            .with_source("JavaScript"),
                    );
                }
                cx.notify();
            }
        });
    })
}

pub(super) fn install(
    services: Rc<Services>,
    editor: &Entity<EditorState>,
    window: &mut Window,
    cx: &mut App,
) {
    window.use_keyed_state(("script-diagnostics", editor.entity_id()), cx, |_, cx| {
        let check = schedule(services.clone(), editor, cx);
        let subscription = cx.subscribe(
            editor,
            move |pending: &mut (Task<()>, Subscription), editor, _: &InputEditsEvent, cx| {
                pending.0 = schedule(services.clone(), &editor, cx);
            },
        );
        (check, subscription)
    });
}
