//! Chat activity, title edits, and deliberate user overrides have distinct clocks.
//! Mirrors chooseAiTitle and protectedTitles in Electron domain/syncMerge.ts.
use serde_json::{Map, Value};

fn clock(row: &Value, name: &str) -> f64 {
    row.get(name).and_then(Value::as_f64).unwrap_or(0.)
}

struct Title<'a> {
    row: &'a Value,
    revision: f64,
    inferred: bool,
}

impl<'a> Title<'a> {
    fn from(row: &'a Value, base: Option<&Value>) -> Self {
        let revision = clock(row, "titleUpdatedAt");
        // Older Electron clients changed title and updatedAt but could leave
        // the inherited title revision untouched.
        let inferred = base.is_some_and(|base| {
            base.get("title").is_some()
                && row.get("title") != base.get("title")
                && revision == clock(base, "titleUpdatedAt")
        });
        Self {
            row,
            revision: if inferred {
                clock(row, "updatedAt")
            } else {
                revision
            },
            inferred,
        }
    }

    fn text(&self) -> &str {
        self.row.get("title").and_then(Value::as_str).unwrap_or("")
    }

    fn timestamp(&self) -> Option<&Value> {
        let existing = clock(self.row, "titleUpdatedAt");
        if self.inferred && self.revision > existing && self.revision > 0. {
            self.row.get("updatedAt")
        } else {
            self.row.get("titleUpdatedAt")
        }
    }
}

fn choose<'a>(newer: Title<'a>, older: Title<'a>, base: Option<&Value>) -> Title<'a> {
    let (n, o) = (newer.revision, older.revision);
    if n != 0. && o != 0. && n != o {
        return if n > o { newer } else { older };
    }
    let (a, b) = (newer.row.get("title"), older.row.get("title"));
    if let Some(title) = base.and_then(|row| row.get("title")).filter(|_| a != b) {
        if a == Some(title) {
            return older;
        }
        if b == Some(title) {
            return newer;
        }
    }
    if n != o {
        return if n > 0. || o <= clock(newer.row, "updatedAt") {
            newer
        } else {
            older
        };
    }
    // ECMAScript orders strings by UTF-16 code units, not UTF-8 bytes.
    if n > 0.
        && older
            .text()
            .encode_utf16()
            .cmp(newer.text().encode_utf16())
            .is_gt()
    {
        older
    } else {
        newer
    }
}

pub(super) fn merge(
    merged: &mut Map<String, Value>,
    newer: &Value,
    older: &Value,
    base: Option<&Value>,
) {
    let chosen = choose(Title::from(newer, base), Title::from(older, base), base);
    if let Some(title) = chosen.row.get("title") {
        merged.insert("title".into(), title.clone());
    }
    if let Some(revision) = chosen.timestamp() {
        merged.insert("titleUpdatedAt".into(), revision.clone());
    } else {
        merged.remove("titleUpdatedAt");
    }

    // Only an explicit user edit competes with another explicit user edit.
    // This overrides the title but does not rewrite the ordinary title clock.
    let protected = [newer, older]
        .into_iter()
        .filter_map(|row| {
            let title = row.get("title")?.as_str()?;
            let timestamp = row.get("userTitleUpdatedAt")?.as_f64()?;
            Some((row, title, timestamp))
        })
        .min_by(|(_, a, x), (_, b, y)| {
            y.partial_cmp(x)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
        });
    if let Some((row, _, _)) = protected {
        for key in ["title", "userTitleUpdatedAt"] {
            merged.insert(key.into(), row[key].clone());
        }
    }
}
