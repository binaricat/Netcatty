//! Host-owned semantic views. Decode and commit each batch atomically.
//! Immutable node payloads are shared across revisions, including grid data.

mod generated;
#[cfg(test)]
mod tests;

use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_NODES: usize = 4096;
const MAX_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 32;
const MAX_INTEGER: u64 = (1 << 53) - 1;
const ROOT: &str = "~";

type Props = Map<String, Value>;
type Result<T> = std::result::Result<T, InvalidUpdate>;

#[derive(Debug, PartialEq, Eq)]
pub enum InvalidUpdate {
    Payload,
    Sequence,
    Limit,
    Structure,
    Attributes,
    Rate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Batch {
    kind: String,
    instance_id: String,
    sequence: u64,
    #[serde(default)]
    acknowledged_event: u64,
    ops: Vec<Operation>,
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Operation {
    Insert {
        parent_id: String,
        index: usize,
        node: Incoming,
    },
    Remove {
        parent_id: String,
        index: usize,
    },
    ReplaceProps {
        node_id: String,
        props: Props,
        #[serde(default)]
        events: Vec<String>,
    },
    SetText {
        node_id: String,
        text: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Incoming {
    id: String,
    kind: String,
    // Missing properties are distinct from explicit null.
    #[serde(default, deserialize_with = "present")]
    text: Option<String>,
    #[serde(default, deserialize_with = "present")]
    props: Option<Props>,
    #[serde(default, deserialize_with = "present")]
    events: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    children: Option<Vec<Incoming>>,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn asset(src: &str) -> bool {
    let Some(path) = src.strip_prefix("asset:") else {
        return false;
    };
    path.len() <= 256
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}

fn percentage(value: &str) -> bool {
    let Some(value) = value.strip_suffix('%') else {
        return false;
    };
    let digits =
        |v: &str, max| (1..=max).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit());
    value == "100"
        || match value.split_once('.') {
            Some((whole, frac)) => digits(whole, 2) && digits(frac, 3),
            None => digits(value, 2),
        }
}

fn safe_json(value: &Value, depth: usize) -> bool {
    if depth > 12 {
        return false;
    }
    match value {
        Value::Object(map) => map.iter().all(|(k, v)| {
            !matches!(k.as_str(), "__proto__" | "constructor" | "prototype")
                && safe_json(v, depth + 1)
        }),
        Value::Array(a) => a.iter().all(|v| safe_json(v, depth + 1)),
        _ => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: Arc<str>,
    pub kind: String,
    pub props: Arc<Value>,
    pub events: Vec<String>,
    pub text: String,
    pub children: Vec<Arc<str>>,
    depth: usize,
    bytes: usize,
}

// The schema checks each scalar. Charge the final tree as well as each
// surface, so splitting paths across many nodes cannot bypass the limit.
fn drawing_size(layout: &Value, dashes: &mut usize) -> Result<usize> {
    let Some(commands) = layout["drawing"].as_array() else {
        return Ok(0);
    };
    let mut total = 0;
    for command in commands {
        let count = command["points"]
            .as_array()
            .ok_or(InvalidUpdate::Attributes)?
            .len();
        let min = match command["kind"].as_str() {
            Some("fill") => 6,
            Some("stroke") => 4,
            Some("dots") => 2,
            _ => return Err(InvalidUpdate::Attributes),
        };
        if count < min || count % 2 != 0 {
            return Err(InvalidUpdate::Attributes);
        }
        if command.get("endColorRgba").is_some() && command["kind"] != "fill" {
            return Err(InvalidUpdate::Attributes);
        }
        // A pair of points can expand into thousands of stroke outlines.
        // Account for the painted pieces across all retained drawings.
        if let Some(pattern) = command.get("dash") {
            if command["kind"] != "stroke" || count != 4 {
                return Err(InvalidUpdate::Attributes);
            }
            let scalar = |v: &Value| v.as_f64().ok_or(InvalidUpdate::Attributes);
            let xy = &command["points"];
            let dx = scalar(&xy[2])? - scalar(&xy[0])?;
            let dy = scalar(&xy[3])? - scalar(&xy[1])?;
            let period = scalar(&pattern[0])? + scalar(&pattern[1])?;
            let pieces = (dx.hypot(dy) / period).ceil() as usize;
            if pieces > 2048 || *dashes + pieces > 16_384 {
                return Err(InvalidUpdate::Limit);
            }
            *dashes += pieces;
        }
        total += count;
        if total > 16_384 {
            return Err(InvalidUpdate::Limit);
        }
    }
    Ok(total)
}

impl Node {
    fn replace(&mut self, props: Props, events: Vec<String>) -> Result<()> {
        if events.len() > 32
            || events
                .iter()
                .enumerate()
                .any(|(i, e)| events[..i].contains(e))
            || !generated::valid(&self.kind, &props, &events)
            || !props.values().all(|v| safe_json(v, 1))
        {
            return Err(InvalidUpdate::Attributes);
        }
        self.bytes = serde_json::to_vec(&(&props, &events))
            .map_err(|_| InvalidUpdate::Attributes)?
            .len();
        self.props = Arc::new(Value::Object(props));
        self.events = events;
        Ok(())
    }

    fn set_text(&mut self, text: String) -> Result<()> {
        if self.kind != "text" || text.chars().count() > 131072 {
            return Err(InvalidUpdate::Attributes);
        }
        self.bytes = text.len();
        self.text = text;
        Ok(())
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Tree {
    roots: Vec<Arc<str>>,
    nodes: HashMap<Arc<str>, Arc<Node>>,
    bytes: usize,
}

impl Tree {
    fn children(&mut self, id: &str) -> Result<(&mut Vec<Arc<str>>, usize)> {
        if id == ROOT {
            return Ok((&mut self.roots, 0));
        }
        let node = Arc::make_mut(self.nodes.get_mut(id).ok_or(InvalidUpdate::Structure)?);
        if node.kind == "text" {
            return Err(InvalidUpdate::Structure);
        }
        Ok((&mut node.children, node.depth))
    }

    fn add(&mut self, raw: Incoming, depth: usize) -> Result<Arc<str>> {
        if depth > MAX_DEPTH || self.nodes.len() >= MAX_NODES {
            return Err(InvalidUpdate::Limit);
        }
        if !valid_id(&raw.id) || self.nodes.contains_key(raw.id.as_str()) {
            return Err(InvalidUpdate::Structure);
        }
        let id: Arc<str> = raw.id.into();
        let mut node = Node {
            id: id.clone(),
            kind: raw.kind,
            depth,
            bytes: 0,
            events: vec![],
            children: vec![],
            text: String::new(),
            props: Arc::default(),
        };
        if let Some(text) = raw.text {
            if raw.props.is_some() || raw.events.is_some() || raw.children.is_some() {
                return Err(InvalidUpdate::Attributes);
            }
            node.set_text(text)?;
        } else {
            node.replace(
                raw.props.ok_or(InvalidUpdate::Attributes)?,
                raw.events.unwrap_or_default(),
            )?;
        }
        self.bytes += node.bytes;
        self.nodes.insert(id.clone(), Arc::new(node));
        if let Some(children) = raw.children {
            let mut ids = Vec::with_capacity(children.len().min(MAX_NODES));
            for child in children {
                ids.push(self.add(child, depth + 1)?);
            }
            Arc::make_mut(self.nodes.get_mut(&id).unwrap()).children = ids;
        }
        Ok(id)
    }

    fn discard(&mut self, id: &str) {
        if let Some(node) = self.nodes.remove(id) {
            self.bytes -= node.bytes;
            for child in &node.children {
                self.discard(child);
            }
        }
    }

    fn apply(&mut self, op: Operation) -> Result<()> {
        match op {
            Operation::Insert {
                parent_id,
                index,
                node,
            } => {
                let (children, depth) = self.children(&parent_id)?;
                if index > children.len() || index >= MAX_NODES {
                    return Err(InvalidUpdate::Structure);
                }
                let id = self.add(node, depth + 1)?;
                self.children(&parent_id)?.0.insert(index, id);
            }
            Operation::Remove { parent_id, index } => {
                let (children, _) = self.children(&parent_id)?;
                if index >= children.len() {
                    return Err(InvalidUpdate::Structure);
                }
                let id = children.remove(index);
                self.discard(&id);
            }
            Operation::ReplaceProps {
                node_id,
                props,
                events,
            } => {
                let node = Arc::make_mut(
                    self.nodes
                        .get_mut(node_id.as_str())
                        .ok_or(InvalidUpdate::Structure)?,
                );
                self.bytes -= node.bytes;
                node.replace(props, events)?;
                self.bytes += node.bytes;
            }
            Operation::SetText { node_id, text } => {
                let node = Arc::make_mut(
                    self.nodes
                        .get_mut(node_id.as_str())
                        .ok_or(InvalidUpdate::Structure)?,
                );
                self.bytes -= node.bytes;
                node.set_text(text)?;
                self.bytes += node.bytes;
            }
        }
        if self.bytes > MAX_BYTES {
            return Err(InvalidUpdate::Limit);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticView {
    instance_id: String,
    sequence: u64,
    acknowledged: u64,
    updates: VecDeque<Instant>,
    // An acknowledgement can advance without changing the node index.
    // Share it with the displayed frame until a non-empty batch commits.
    tree: Arc<Tree>,
}

impl SemanticView {
    pub fn new(instance_id: String) -> Self {
        Self {
            instance_id,
            sequence: 0,
            acknowledged: 0,
            updates: VecDeque::new(),
            tree: Arc::default(),
        }
    }
    pub fn roots(&self) -> &[Arc<str>] {
        &self.tree.roots
    }
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.tree.nodes.get(id).map(Arc::as_ref)
    }
    pub fn acknowledged(&self) -> u64 {
        self.acknowledged
    }

    pub fn apply(&mut self, bytes: &[u8], now: Instant, last_event: u64) -> Result<()> {
        use InvalidUpdate::*;
        if bytes.len() > MAX_BYTES {
            return Err(Limit);
        }
        while self
            .updates
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(1))
        {
            self.updates.pop_front();
        }
        if self.updates.len() >= 120 {
            return Err(Rate);
        }
        self.updates.push_back(now);
        let batch: Batch = serde_json::from_slice(bytes).map_err(|_| Payload)?;
        if batch.kind != "host-ui.v2.update"
            || batch.instance_id != self.instance_id
            || !(1..=128).contains(&batch.instance_id.chars().count())
        {
            return Err(Payload);
        }
        if batch.ops.len() > MAX_NODES {
            return Err(Limit);
        }
        if batch.sequence != self.sequence + 1
            || batch.sequence > MAX_INTEGER
            || !(self.acknowledged..=last_event.min(MAX_INTEGER))
                .contains(&batch.acknowledged_event)
        {
            return Err(Sequence);
        }
        if !batch.ops.is_empty() {
            let mut next = self.tree.as_ref().clone();
            for op in batch.ops {
                next.apply(op)?;
            }
            // All measured boxes fit in one bounded event per frame.
            if next
                .nodes
                .values()
                .filter(|n| n.events.iter().any(|e| e == "measure"))
                .count()
                > 256
            {
                return Err(Limit);
            }
            let mut coordinates = 0;
            let mut dashes = 0;
            for layout in next
                .nodes
                .values()
                .filter_map(|node| node.props.get("layout"))
            {
                coordinates += drawing_size(layout, &mut dashes)?;
                if coordinates > 65_536 {
                    return Err(Limit);
                }
            }
            // A rotated glyph needs outline tessellation. Bound the retained
            // work across incremental batches, including text-only changes.
            let mut rotated_glyphs = 0;
            for label in next
                .nodes
                .values()
                .filter(|n| n.props["textRotationDeg"].as_f64().is_some_and(|a| a != 0.))
            {
                if label.props["noWrap"] != true {
                    return Err(Attributes);
                }
                let mut count = 0;
                for id in &label.children {
                    let child = next.nodes.get(id).ok_or(Attributes)?;
                    if child.kind != "text" || child.text.contains(['\r', '\n', '\t']) {
                        return Err(Attributes);
                    }
                    count += child.text.chars().count();
                }
                rotated_glyphs += count;
                if count > 128 || rotated_glyphs > 4096 {
                    return Err(Limit);
                }
            }
            // A sparse Table can expand a tiny update into hundreds of thousands
            // of native cells. Charge all tables together before committing.
            let mut cells = 0;
            for node in next.nodes.values().filter(|node| node.kind == "Table") {
                let columns = node.props["columns"].as_array().ok_or(Attributes)?;
                let rows = node.props["rows"].as_array().ok_or(Attributes)?;
                if columns.is_empty()
                    || columns
                        .iter()
                        .map(|c| &c["key"])
                        .collect::<std::collections::HashSet<_>>()
                        .len()
                        != columns.len()
                {
                    return Err(Attributes);
                }
                cells += columns.len() * rows.len();
                if cells > MAX_NODES {
                    return Err(Limit);
                }
            }
            self.tree = Arc::new(next);
        }
        self.acknowledged = batch.acknowledged_event;
        self.sequence = batch.sequence;
        Ok(())
    }
}
