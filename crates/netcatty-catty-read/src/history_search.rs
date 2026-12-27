//! Source: domain/sessionHistorySearch.ts and domain/searchMatcher.ts.
use netcatty_domain::vault_search::{normalized, IPV4, SEPARATORS};
use serde_json::Value;
use std::sync::OnceLock;

pub const FIELD_LIMIT: usize = 20_000;
const SESSION_LIMIT: usize = 64_000;
const SHORT_LIMIT: usize = 2_000;

pub fn prefix(s: &str, limit: usize) -> &str {
    let mut units = 0;
    for (offset, ch) in s.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &s[..offset];
        }
    }
    s
}

pub struct Query {
    text: String,
    tokens: Vec<String>,
    compact: String,
    ipv4: bool,
}
impl Query {
    pub fn new(text: &str) -> Self {
        let text = normalized(prefix(text, 256));
        let tokens = SEPARATORS
            .split(&text)
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let compact = tokens.concat();
        let ipv4 = IPV4.is_match(&text);
        Self {
            text,
            tokens,
            compact,
            ipv4,
        }
    }
}

fn newest(array: &Value) -> impl Iterator<Item = &Value> {
    array.as_array().into_iter().flatten().rev()
}

#[derive(Default)]
struct Fields {
    used: usize,
    texts: Vec<String>,
}
impl Fields {
    fn push(&mut self, text: Option<&str>, limit: usize) {
        let Some(text) = text else { return };
        let text = prefix(text, limit.min(SESSION_LIMIT - self.used)).trim();
        if !text.is_empty() {
            self.used += text.encode_utf16().count();
            self.texts.push(normalized(text));
        }
    }
    fn full(&self) -> bool {
        self.used == SESSION_LIMIT
    }
    fn message(&mut self, msg: &Value) {
        if msg["role"] == "system" {
            return;
        }
        self.push(msg["content"].as_str(), FIELD_LIMIT);
        self.push(msg["thinking"].as_str(), FIELD_LIMIT);
        self.push(msg["statusText"].as_str(), SHORT_LIMIT);
        self.push(msg["errorInfo"]["message"].as_str(), SHORT_LIMIT);
        let files = msg
            .get("attachments")
            .filter(|v| !v.is_null())
            .unwrap_or(&msg["images"]);
        for file in newest(files) {
            if self.full() {
                return;
            }
            self.push(file["vaultNoteTitle"].as_str(), SHORT_LIMIT);
            self.push(file["filename"].as_str(), SHORT_LIMIT);
        }
        for call in newest(&msg["toolCalls"]) {
            if self.full() {
                return;
            }
            self.push(call["name"].as_str(), FIELD_LIMIT);
            if let Some(args) = call.get("arguments").filter(|_| !self.full()) {
                let mut out = Argument::default();
                out.value(args, 12);
                self.push(Some(&out.text), SHORT_LIMIT);
            }
        }
        for result in newest(&msg["toolResults"]) {
            if self.full() {
                return;
            }
            self.push(result["toolName"].as_str(), FIELD_LIMIT);
            self.push(result["content"].as_str(), FIELD_LIMIT);
        }
        for event in newest(&msg["agentActivities"]) {
            if self.full() {
                return;
            }
            match event["type"].as_str() {
                Some("web_search") => self.push(event["query"].as_str(), SHORT_LIMIT),
                Some("warning") => self.push(event["message"].as_str(), SHORT_LIMIT),
                Some(kind @ ("file_change" | "plan_update")) => {
                    let (items, key) = if kind == "file_change" {
                        ("changes", "path")
                    } else {
                        ("items", "text")
                    };
                    for item in newest(&event[items]) {
                        if self.full() {
                            return;
                        }
                        self.push(item[key].as_str(), SHORT_LIMIT);
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Default)]
struct Argument {
    text: String,
    left: Option<usize>,
}
impl Argument {
    fn append(&mut self, s: &str) {
        let left = self.left.unwrap_or(SHORT_LIMIT);
        let part = prefix(s, left);
        self.text.push_str(part);
        self.left = Some(if part.len() < s.len() {
            0
        } else {
            left - part.encode_utf16().count()
        });
    }
    fn quoted(&mut self, s: &str) {
        self.append(&serde_json::to_string(prefix(s, SHORT_LIMIT)).unwrap_or_default());
    }
    fn value(&mut self, v: &Value, depth: usize) {
        if self.left == Some(0) {
            return;
        }
        match v {
            Value::Array(_) | Value::Object(_) if depth == 0 => self.append("null"),
            Value::String(s) => self.quoted(s),
            Value::Array(items) => {
                self.append("[");
                for (i, item) in items.iter().enumerate() {
                    if self.left == Some(0) {
                        break;
                    }
                    if i > 0 {
                        self.append(",");
                    }
                    self.value(item, depth - 1);
                }
                self.append("]");
            }
            Value::Object(items) => {
                self.append("{");
                for (i, (key, item)) in items.iter().enumerate() {
                    if self.left == Some(0) {
                        break;
                    }
                    if i > 0 {
                        self.append(",");
                    }
                    self.quoted(key);
                    self.append(":");
                    self.value(item, depth - 1);
                }
                self.append("}");
            }
            _ => self.append(&v.to_string()),
        }
    }
}
pub struct Index {
    haystack: String,
    compact: String,
    pinyin_title: String,
    readings: OnceLock<Option<(String, String)>>,
    cost: usize,
}
impl Index {
    pub fn new(title: &str, record: &Value) -> Self {
        let mut data = Fields::default();
        data.push(Some(title), FIELD_LIMIT);
        let head = data.texts.len();
        for row in newest(&record["messages"]) {
            if data.full() {
                break;
            }
            data.message(row);
        }
        data.texts[head..].reverse();
        let haystack = data.texts.join(" ");
        let compact = SEPARATORS.replace_all(&haystack, "").into_owned();
        // Same admission budget as Electron, which retains a third copy as individual fields.
        let cost = data
            .texts
            .iter()
            .map(|s| s.encode_utf16().count())
            .sum::<usize>()
            + haystack.encode_utf16().count()
            + compact.encode_utf16().count();
        Self {
            haystack,
            compact,
            cost,
            pinyin_title: normalized(prefix(title, 256)),
            readings: OnceLock::new(),
        }
    }

    pub fn cost(&self) -> usize {
        self.cost
    }

    pub fn matches(&self, query: &Query) -> bool {
        if query.ipv4 {
            return self.haystack.contains(&query.text);
        }
        if query.tokens.is_empty() {
            return false;
        }
        if self.haystack.contains(&query.text)
            || self.compact.contains(&query.compact)
            || query.tokens.iter().all(|t| self.haystack.contains(t))
        {
            return true;
        }
        if !query
            .tokens
            .iter()
            .any(|t| t.bytes().any(|ch| ch.is_ascii_alphabetic()))
        {
            return false;
        }
        let Some((full, initials)) = self.readings.get_or_init(|| {
            let (full, initials) = netcatty_domain::pinyin::search_variants(&self.pinyin_title)?;
            Some((
                SEPARATORS.replace_all(&full, "").into_owned(),
                SEPARATORS.replace_all(&initials, "").into_owned(),
            ))
        }) else {
            return false;
        };
        query
            .tokens
            .iter()
            .all(|t| self.haystack.contains(t) || full.contains(t) || initials.contains(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn matches(q: &Query, title: &str, value: &Value) -> bool {
        Index::new(title, value).matches(q)
    }
    #[test]
    fn search_sees_visible_fields_old_file_labels_and_title_readings_only() {
        let document = json!({"messages":[
            {"role":"system","content":"hidden-policy"},
            {"role":"user","content":"ＣＡＦＥ linux 127.0.0.1",
             "images":[{"filename":"manual.pdf","base64Data":"opaque-encoded-file"}]},
            {"role":"assistant","thinking":"thought","statusText":"in progress","errorInfo":{"message":"network issue"},
             "toolCalls":[{"name":"get_environment","arguments":{"stream":"stdout"}}],
             "toolResults":[{"toolName":"terminal_read_context","content":"output received"}],
             "attachments":[{"vaultNoteTitle":"ssh notes","vaultNoteId":"hidden-vault-id"}],
             "agentActivities":[{"type":"file_change","changes":[{"path":"service.rs"}]},
             {"type":"plan_update","items":[{"text":"prepare backup"}]},{"type":"web_search","query":"nginx"},
             {"type":"warning","message":"warning message"}]}
        ]});
        let title = "重启服务器";
        for q in [
            "chongqi nginx",
            "cqfwq linux",
            "cafe",
            "manual pdf",
            "sshnotes",
            "in progress",
            "network issue",
            "stdout",
            "terminal_read_context",
            "get environment",
            "service.rs",
            "prepare backup",
            "warning message",
            "127.0.0.1",
        ] {
            assert!(matches(&Query::new(q), title, &document), "{q}");
        }
        for q in [
            "hidden-policy",
            "hidden-vault-id",
            "opaque-encoded-file",
            "127.1",
            "!!!",
        ] {
            assert!(!matches(&Query::new(q), title, &document), "{q}");
        }
    }

    #[test]
    fn search_budget_keeps_latest_messages_and_skips_oversized_tails() {
        let mut rows = vec![json!({"role":"user","content":"past budget"})];
        for _ in 0..4 {
            rows.push(json!({"role":"assistant","content":"a".repeat(FIELD_LIMIT)}));
        }
        rows.push(json!({"role":"user","content":"😀".repeat(10_000)+"beyond end",
            "toolCalls":[{"name":"inspection","arguments":{"verbose":"x".repeat(5000)+"outside arg"}}],
            "agentActivities":[{"type":"warning","message":"latest notice"}]}));
        let doc = json!({"messages":rows});
        assert!(matches(&Query::new("latest notice"), "title", &doc));
        for q in ["outside arg", "beyond end", "past budget"] {
            assert!(!matches(&Query::new(q), "title", &doc), "{q}");
        }
        assert_eq!(prefix("a😀", 2), "a");
    }
}
