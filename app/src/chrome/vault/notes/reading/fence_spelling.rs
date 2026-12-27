use super::*;

// gpui-base imports both $$ display math and unlabelled fences as CodeBlock.
// The serializer cannot distinguish them. Attach the input spelling to the
// editor's stable IDs so undo can revive a removed block's original spelling.
pub(super) struct FenceSpelling {
    source: SharedString,
    order: Vec<BlockId>,
    blocks: HashMap<BlockId, Original>,
}

struct Original {
    span: Span,
    language: Option<SharedString>,
    text: String,
}

fn code_ids(model: &BlockEditorModel) -> Vec<BlockId> {
    model
        .document()
        .leaves()
        .filter(|b| b.kind() == BlockKind::CodeBlock)
        .map(|b| b.id())
        .collect()
}

impl FenceSpelling {
    pub(super) fn capture(source: SharedString, model: &BlockEditorModel) -> Option<Self> {
        let code = Markers::parse(&source)?.code;
        let order = code_ids(model);
        if order.is_empty() || order.len() != code.len() {
            return None;
        }
        let mut blocks = HashMap::new();
        for (&id, (span, language)) in order.iter().zip(code) {
            let Some(span) = span else { continue };
            let raw = source.get(span.start..span.end)?;
            if !["$$", "```", "~~~"]
                .iter()
                .any(|prefix| raw.starts_with(*prefix))
            {
                continue;
            }
            let text = model.document().block(id)?.text()?.to_string();
            blocks.insert(
                id,
                Original {
                    span,
                    language,
                    text,
                },
            );
        }
        Some(Self {
            source,
            order,
            blocks,
        })
    }

    pub(super) fn same_order(&self, model: &BlockEditorModel) -> bool {
        model
            .document()
            .leaves()
            .filter(|b| b.kind() == BlockKind::CodeBlock)
            .map(|b| b.id())
            .eq(self.order.iter().copied())
    }

    pub(super) fn restore(&self, model: &BlockEditorModel, value: &str) -> Option<String> {
        let ids = code_ids(model);
        if self.order == ids {
            // A full undo should restore the entire source, including CRLF.
            if let Some(next) = marker_edit(&self.source, value) {
                return Some(next);
            }
        }
        let spans = Markers::parse(value)?.code;
        if ids.len() != spans.len() {
            return None;
        }
        let mut result = String::with_capacity(value.len());
        let mut cursor = 0;
        for (id, (span, language)) in ids.into_iter().zip(spans) {
            let (Some(old), Some(span)) = (self.blocks.get(&id), span) else {
                continue;
            };
            if language != old.language {
                continue;
            }
            let raw = self.source.get(old.span.start..old.span.end)?;
            let block = model.document().block(id)?;
            let text = block.text()?;
            let replacement = if text == old.text {
                std::borrow::Cow::Borrowed(raw)
            } else {
                // Preserve the original delimiters when the body itself changes.
                let (Some(first), Some(last)) = (raw.find('\n'), raw.rfind('\n')) else {
                    continue;
                };
                if last <= first || !raw[last + 1..].trim_start().starts_with(&raw[..1]) {
                    continue;
                }
                let eol = if raw[..first].ends_with('\r') {
                    "\r\n"
                } else {
                    "\n"
                };
                std::borrow::Cow::Owned(format!(
                    "{}{}{eol}{}",
                    &raw[..=first],
                    text.replace('\n', eol),
                    &raw[last + 1..]
                ))
            };
            result.push_str(value.get(cursor..span.start)?);
            result.push_str(&replacement);
            cursor = span.end;
        }
        if cursor == 0 {
            return None;
        }
        result.push_str(value.get(cursor..)?);
        // Reject ambiguous Markdown (e.g. a new closing delimiter in the
        // middle of the code). Never discard the user's just-edited content.
        (BlockEditorModel::from_markdown(&result, Default::default())
            .ok()?
            .source()
            == value)
            .then_some(result)
    }
}
