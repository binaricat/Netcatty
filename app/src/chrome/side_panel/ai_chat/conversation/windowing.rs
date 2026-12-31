//! Keep the scroll handle's child indices and measured heights intact. Only
//! materialize message bodies inside the viewport and a small prefetch band.
use super::*;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Measurements {
    width: Pixels,
    pub(super) resizing: bool,
    rem: Pixels,
    first: usize,
    rows: Vec<RowKey>,
}

// Store no transcripts, files, code blocks or event handlers in the layout cache.
#[derive(PartialEq)]
struct RowKey {
    id: SharedString,
    role: AiMessageRole,
    bytes: usize,
    thinking: usize,
    expanded: (bool, bool, bool),
    tools: usize,
    activities: usize,
    streaming: bool,
}

impl RowKey {
    fn new(m: &LiveChatMessage, previous: Option<&Self>) -> Self {
        Self {
            id: previous
                .filter(|prev| prev.id.as_ref() == m.id.as_str())
                .map(|prev| prev.id.clone())
                .unwrap_or_else(|| m.id.clone().into()),
            role: m.role,
            bytes: m.content.len(),
            thinking: m.thinking.as_ref().map_or(0, String::len),
            expanded: (
                m.thinking_expanded,
                m.tool_group_expanded,
                m.activities_expanded,
            ),
            tools: m.tool_calls.len(),
            activities: m.activities.len(),
            streaming: m.streaming,
        }
    }
}

pub(super) enum Row {
    Spacer(SharedString, Pixels),
    Message(Box<LiveChatMessage>),
}

impl Row {
    pub(super) fn id(&self) -> &str {
        match self {
            Self::Spacer(id, _) => id,
            Self::Message(m) => &m.id,
        }
    }
}

impl Measurements {
    pub(super) fn snapshot(
        &mut self,
        messages: Vec<Cow<'_, LiveChatMessage>>,
        first: usize,
        scroll: &ScrollHandle,
        rem: Pixels,
        reset: bool,
        resizing: bool,
    ) -> Vec<Row> {
        let width = scroll.bounds().size.width;
        let visible = scroll.top_item().saturating_sub(1)..=scroll.bottom_item().saturating_add(1);
        let count = messages.len() - first;
        // During a live drag, offscreen heights are estimates. Measure every row
        // on release, even if the pointer came back to the original width.
        let reuse = !reset
            && count > 12
            && (resizing || (!self.resizing && self.width == width))
            && width > px(0.)
            && self.rem == rem
            && self.first == first
            && self.rows.len() == count;
        let mut keys = Vec::with_capacity(count);
        let rows = messages
            .into_iter()
            .skip(first)
            .enumerate()
            .map(|(i, m)| {
                let item = i + usize::from(first != 0);
                let key = RowKey::new(&m, self.rows.get(i));
                let placeholder = reuse
                    && !visible.contains(&item)
                    && !m.streaming
                    && m.status_text.is_none()
                    && self.rows[i] == key
                    && !m.tool_calls.iter().any(|call| {
                        matches!(
                            call.status,
                            AiToolCallStatus::PendingApproval
                                | AiToolCallStatus::Running
                                | AiToolCallStatus::Approved
                        )
                    });
                let height = placeholder
                    .then(|| scroll.bounds_for_item(item))
                    .flatten()
                    .map(|bounds| bounds.size.height)
                    .filter(|h| *h > px(0.));
                let row = match height {
                    Some(h) => Row::Spacer(key.id.clone(), h),
                    None => Row::Message(Box::new(m.into_owned())),
                };
                keys.push(key);
                row
            })
            .collect();
        *self = Self {
            width,
            resizing,
            rem,
            first,
            rows: keys,
        };
        rows
    }
}

// Only immutable stored records can reuse fork eligibility. Never keep the
// record alive, and never grant a fork based on the id of a replaced record.
#[derive(Default)]
pub(super) struct Forks {
    source: Weak<serde_json::Value>,
    ids: Arc<HashSet<String>>,
}
impl Forks {
    pub(super) fn for_record(&mut self, record: &Arc<serde_json::Value>) -> Arc<HashSet<String>> {
        let key = Arc::downgrade(record);
        if !self.source.ptr_eq(&key) {
            self.source = key;
            self.ids = Arc::new(fork::eligible(record));
        }
        self.ids.clone()
    }
}
