//! Stream untrusted importer output into a preview. No vault access here.
use crate::plugin_host::package::{invalid, validator};
use crate::types::TransportError;
use serde_json::Value;
use std::sync::{Arc, LazyLock};

// ImporterLimits in the shared contract. The bridge samples at most 128 KiB
// before reducing the base64 payload to fit the provider control message.
pub(super) const MAX_INPUT: usize = 64 * 1024 * 1024;
pub(super) const SAMPLE: usize = 128 * 1024;
const MAX_OUTPUT: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 10_000;
const MAX_NODES: usize = 100_000;
static DETECT: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("ImporterDetectResult"));
static RECORD: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("ImporterRecord"));
static PARSE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("ImporterParseResult"));

pub(super) fn detect(value: &Value) -> Result<(), TransportError> {
    if !DETECT.is_valid(value) {
        return Err(invalid("Invalid importer detection result"));
    }
    if value["confidence"].as_f64().unwrap_or_default() <= 0.0 {
        return Err(invalid(
            value["reason"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("The importer did not recognize this file"),
        ));
    }
    Ok(())
}

pub(in crate::plugin_host) struct Output {
    progress: Arc<dyn Fn(Value) + Send + Sync>,
    pending: Vec<u8>,
    records: Vec<Value>,
    bytes: usize,
    first_line: bool,
    failed: bool,
}

impl Output {
    pub(in crate::plugin_host) fn new(progress: Arc<dyn Fn(Value) + Send + Sync>) -> Self {
        Self {
            progress,
            pending: Vec::new(),
            records: Vec::new(),
            bytes: 0,
            first_line: true,
            failed: false,
        }
    }

    pub(in crate::plugin_host) fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        // A plugin catching a rejected write must not be able to return a
        // successful preview containing only the earlier valid records.
        if self.failed {
            return Err(invalid("Importer output was rejected"));
        }
        self.failed = true;
        // The per-line and whole-stream caps are identical. Charge raw bytes
        // before buffering any incomplete line, including BOM and CRLF.
        if bytes.len() > MAX_OUTPUT - self.bytes {
            return Err(invalid("Importer output is too large"));
        }
        self.bytes += bytes.len();
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if let Some(line) = part.strip_suffix(b"\n") {
                if self.pending.is_empty() {
                    self.consume(line)?;
                } else {
                    self.pending.extend_from_slice(line);
                    let line = std::mem::take(&mut self.pending);
                    self.consume(&line)?;
                }
            } else {
                self.pending.extend_from_slice(part);
            }
        }
        self.failed = false;
        Ok(())
    }

    fn consume(&mut self, line: &[u8]) -> Result<(), TransportError> {
        let line = if std::mem::take(&mut self.first_line) {
            line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line)
        } else {
            line
        };
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Ok(());
        }
        if self.records.len() >= MAX_RECORDS || !within_node_limit(line) {
            return Err(invalid("Importer output exceeds its record limits"));
        }
        let record: Value =
            serde_json::from_slice(line).map_err(|_| invalid("Invalid importer JSONL record"))?;
        if !RECORD.is_valid(&record) {
            return Err(invalid("Invalid importer record"));
        }
        match record["type"].as_str() {
            Some("progress") => {
                if let Some(total) = record["total"].as_f64() {
                    if total < record["completed"].as_f64().unwrap_or_default() {
                        return Err(invalid("Invalid importer progress"));
                    }
                }
                (self.progress)(record.clone());
            }
            Some("warning" | "error")
                if record["message"].as_str().is_some_and(|m| m.contains('\0')) =>
            {
                return Err(invalid("Invalid importer diagnostic"));
            }
            _ => {}
        }
        self.records.push(record);
        Ok(())
    }

    pub(in crate::plugin_host) fn finish(
        mut self,
        result: &Value,
    ) -> Result<Vec<Value>, TransportError> {
        if self.failed || !PARSE.is_valid(result) {
            return Err(invalid("Invalid importer completion"));
        }
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.consume(&line)?;
        }
        for (field, kind) in [
            ("parsed", "draft"),
            ("warnings", "warning"),
            ("errors", "error"),
        ] {
            let count = self
                .records
                .iter()
                .filter(|record| record["type"] == kind)
                .count();
            if result[field].as_f64() != Some(count as f64) {
                return Err(invalid(
                    "Importer completion counts do not match its records",
                ));
            }
        }
        Ok(self.records)
    }
}

// Enforce the wire node budget *before* deserialization. A single 64 MiB
// line filled with [0,0,...] would otherwise allocate over a GiB of Values.
// A nonempty container has one child plus one per unquoted comma. JSON
// syntax, UTF-8 and nesting depth are checked by serde_json immediately after.
fn within_node_limit(line: &[u8]) -> bool {
    if line.len() < MAX_NODES {
        return true;
    }
    let mut nodes = 1;
    let mut first_child = false;
    let mut quoted = false;
    let mut bytes = line.iter().copied();
    while let Some(b) = bytes.next() {
        if quoted {
            match b {
                b'\\' => {
                    bytes.next();
                }
                b'"' => quoted = false,
                _ => {}
            }
            continue;
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b',' || (first_child && !matches!(b, b']' | b'}')) {
            nodes += 1;
            if nodes > MAX_NODES {
                return false;
            }
        }
        quoted = b == b'"';
        first_child = matches!(b, b'[' | b'{');
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn empty() -> Value {
        json!({"parsed":0,"warnings":0,"errors":0})
    }

    fn output() -> Output {
        Output::new(Arc::new(|_| {}))
    }

    #[test]
    fn limits_match_shared_schema_and_detection_is_strict() {
        let schema: Value = serde_json::from_str(include_str!("../contract.json")).unwrap();
        assert_eq!(
            schema["$defs"]["ImporterLimits"]["const"],
            json!({
                "maxInputBytes":MAX_INPUT,"maxOutputBytes":MAX_OUTPUT,
                "maxRecordBytes":MAX_OUTPUT,"maxRecords":MAX_RECORDS
            })
        );
        assert!(detect(&json!({"confidence":0.1,"format":"sample"})).is_ok());
        assert!(detect(&json!({"confidence":1})).is_ok());
        for bad in [
            json!(null),
            json!({"confidence":0,"reason":"format not recognized"}),
            json!({"confidence":"1"}),
            json!({"confidence":1.1}),
            json!({"confidence":1,"unexpected":true}),
            json!({"confidence":1,"reason":"X".repeat(2049)}),
        ] {
            assert!(detect(&bad).is_err());
        }
    }

    #[test]
    fn preview_accepts_split_utf8_crlf_and_final_record_without_newline() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut preview = Output::new(Arc::new(move |p| tx.send(p).unwrap()));
        let progress = json!({"type":"progress","completed":1,"total":2,"message":"读取"});
        let input = format!(
            "\u{feff}{progress}\r\n\n{}\r\n{}\n{}",
            json!({"type":"draft","draft":{"kind":"host","value":{"hostname":"sample.test"}}}),
            json!({"type":"warning","message":"测试"}),
            json!({"type":"error","message":"Missing name"}),
        );
        for byte in input.as_bytes().chunks(1) {
            preview.write(byte).unwrap();
        }
        assert_eq!(rx.try_recv().unwrap(), progress);
        assert!(rx.try_recv().is_err());
        let records = preview
            .finish(&json!({"parsed":1,"warnings":1,"errors":1}))
            .unwrap();
        assert_eq!(records.len(), 4);
        assert_eq!(records[2]["message"], "测试");
    }

    #[test]
    fn malformed_line_invalidates_all_records_even_if_plugin_catches_error() {
        for bad in [
            br#"{"type":"progress","completed":2,"total":1}"#.as_slice(),
            br#"{"type":"progress","completed":9007199254740992}"#,
            br#"{"type":"warning","message":"a\u0000b"}"#,
            br#"{"type":"draft","draft":{"kind":"group","value":{}}}"#,
            br#"{"type":"draft","draft":{"kind":"host","value":{"hostname":"a","password":"x"}}}"#,
            br#"{"type":"draft","draft":{"kind":"host","value":{"hostname":"a","startupCommand":"x"}}}"#,
            b"{\"type\":\"warning\",\"message\":\"\xff\"}",
            b"{}",
            b" ",
        ] {
            let mut preview = output();
            preview.write(b"{\"type\":\"progress\",\"completed\":0}\n").unwrap();
            preview.write(bad).unwrap();
            assert!(preview.write(b"\n").is_err());
            assert!(preview.write(b"").is_err());
            assert!(preview.finish(&empty()).is_err());
        }
        let mut preview = output();
        preview.write(b"\xef\xbb").unwrap();
        assert!(preview.finish(&empty()).is_err());
    }

    #[test]
    fn completion_cannot_forge_counts_or_extra_fields() {
        for bad in [
            json!({"parsed":1,"warnings":0,"errors":0}),
            json!({"parsed":0,"warnings":1,"errors":0}),
            json!({"parsed":0,"warnings":0,"errors":1}),
            json!({"parsed":0,"warnings":0,"errors":0,"data":[]}),
            json!({"parsed":0,"warnings":0}),
        ] {
            assert!(output().finish(&bad).is_err());
        }
    }

    #[test]
    fn bounded_before_allocating_untrusted_records() {
        let mut stream = output();
        stream.bytes = MAX_OUTPUT - 1;
        stream.write(b"\n").unwrap();
        assert!(stream.write(b"x").is_err());
        let mut full = output();
        full.records.resize(MAX_RECORDS, Value::Null);
        assert!(full
            .write(b"{\"type\":\"progress\",\"completed\":0}\n")
            .is_err());
        let line = format!("[{}0]", "0,".repeat(MAX_NODES - 2));
        assert!(within_node_limit(line.as_bytes()));
        assert!(!within_node_limit(format!("[{line}]").as_bytes()));
        assert!(within_node_limit(
            json!({"foo":"[\"]\\,".repeat(MAX_NODES)})
                .to_string()
                .as_bytes()
        ));
    }

    #[test]
    fn repeated_previews_release_callbacks_on_success_error_and_cancel() {
        let progress: Arc<dyn Fn(Value) + Send + Sync> = Arc::new(|_| {});
        let rows = b"{\"type\":\"draft\",\"draft\":{\"kind\":\"group\",\"value\":\"group\"}}\n"
            .repeat(100);
        let counts = json!({"parsed":100,"warnings":0,"errors":0});
        for _ in 0..100 {
            let mut preview = Output::new(progress.clone());
            for chunk in rows.chunks(64) {
                preview.write(chunk).unwrap();
            }
            assert_eq!(preview.finish(&counts).unwrap().len(), 100);
            let mut cancelled = Output::new(progress.clone());
            cancelled.write(&rows[..rows.len() - 2]).unwrap();
            drop(cancelled);
            let mut failed = Output::new(progress.clone());
            failed.write(&rows).unwrap();
            assert!(failed.finish(&empty()).is_err());
            assert_eq!(Arc::strong_count(&progress), 1);
        }
    }
}
