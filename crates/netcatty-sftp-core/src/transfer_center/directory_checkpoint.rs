//! Directory history reads both Electron manifest versions and emits v2. A compact local
//! table retains IDs, times and endpoint fingerprints for GPUI's additional
//! destination checks. Never infer that a file completed from a count alone.
use super::*;
use sha2::{Digest, Sha256};

const MIN_CHILDREN: usize = 16;
const MAX_CHILDREN: usize = 200_000;

fn hex_digest(data: String) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(data).iter() {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

fn identity(row: &Value) -> String {
    let data = json!([
        row["sourcePath"],
        row["targetPath"],
        row["totalBytes"].as_u64().unwrap_or(0),
        row["sourceLastModified"].as_u64().unwrap_or(0)
    ]);
    hex_digest(data.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryCheckpoint {
    pub version: u8,
    pub covered: usize,
    pub completed: usize,
    pub manifest: String,
}

impl DirectoryCheckpoint {
    pub(super) fn parse(value: &Value) -> Option<Self> {
        let version = u8::try_from(value.get("version")?.as_u64()?).ok()?;
        let covered = usize::try_from(value.get("coveredEntries")?.as_u64()?).ok()?;
        let completed = usize::try_from(value.get("completedEntries")?.as_u64()?).ok()?;
        let manifest = value.get("manifestHash")?.as_str()?;
        (matches!(version, 1 | 2)
            && covered <= MAX_CHILDREN
            && completed <= covered
            && manifest.len() == 64
            && manifest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        .then(|| Self {
            version,
            covered,
            completed,
            manifest: manifest.to_owned(),
        })
    }
    pub(super) fn json(&self) -> Value {
        json!({"version": self.version, "coveredEntries": self.covered,
               "completedEntries": self.completed, "manifestHash": self.manifest})
    }
    /// Return the verified prefix in directory-first traversal order. No
    /// per-entry success is inferred here: retained exception rows win.
    pub fn verify_prefix(&self, files: &mut [(String, String, u64, u64)]) -> bool {
        if self.covered > files.len() {
            return false;
        }
        files.sort_by(|a, b| traversal::compare(&a.0, &b.0));
        if self.matches_sorted_prefix(files) {
            return true;
        }
        // Older native journals used byte order. Accept it only after the
        // same full prefix check, leaving the matching order for restoration.
        files.sort_by(|a, b| traversal_key(&a.0).cmp(traversal_key(&b.0)));
        self.matches_sorted_prefix(files)
    }

    fn matches_sorted_prefix(&self, files: &[(String, String, u64, u64)]) -> bool {
        let identities = files
            .iter()
            .take(self.covered)
            .map(|entry| hex_digest(json!(entry).to_string()));
        manifest(self.version, identities) == self.manifest
    }
}

fn manifest(version: u8, identities: impl Iterator<Item = String>) -> String {
    extend_manifest(version, None, identities)
}

fn extend_manifest(version: u8, initial: Option<&str>, identities: impl Iterator<Item = String>) -> String {
    if version == 1 {
        let mut state = initial.map(str::to_owned).unwrap_or_else(|| "0".repeat(64));
        for id in identities {
            state = hex_digest(format!("{state}:{id}"));
        }
        return state;
    }
    // Each identity is exactly one 64-byte block of lowercase ASCII hex.
    // Electron persists the running state without SHA-256 final padding.
    let mut state = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    if let Some(hex) = initial {
        for (word, octet) in state.iter_mut().zip(hex.as_bytes().chunks_exact(8)) {
            *word = u32::from_str_radix(std::str::from_utf8(octet).unwrap(), 16).unwrap();
        }
    }
    for id in identities {
        let block: &[u8; 64] = id.as_bytes().try_into().expect("hex SHA-256 identity");
        sha2::block_api::compress256(&mut state, std::slice::from_ref(block));
    }
    state.into_iter().map(|n| format!("{n:08x}")).collect()
}

fn traversal_key(path: &str) -> impl Iterator<Item = (bool, &str)> {
    let mut parts = path.split(['/', '\\']).filter(|p| !p.is_empty()).peekable();
    std::iter::from_fn(move || {
        let part = parts.next()?;
        Some((parts.peek().is_none(), part))
    })
}

mod traversal;
mod indexed;
pub(super) use indexed::compact_indexed;

pub(super) fn compact(rows: &mut Vec<Value>) {
    if rows.len() <= MIN_CHILDREN {
        return;
    }
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if let Some(parent) = row["parentTaskId"].as_str() {
            groups.entry(parent.to_owned()).or_default().push(i);
        }
    }
    for parent in 0..rows.len() {
        let row = &rows[parent];
        if !row["directoryResumeCheckpoint"].is_null()
            || row["isDirectory"] != true
            || !row["parentTaskId"].is_null()
            || !row["status"]
                .as_str()
                .and_then(TransferTaskStatus::from_str_opt)
                .is_some_and(|s| !s.is_terminal())
        {
            continue;
        }
        let Some(mut ids) = groups.remove(row["id"].as_str().unwrap_or("")) else {
            continue;
        };
        if !(MIN_CHILDREN..=MAX_CHILDREN).contains(&ids.len())
            || ids.iter().any(|&i| !rows[i]["directoryEntryIndex"].is_null())
        {
            continue;
        }
        ids.sort_by(|&i, &j| traversal::compare(
            rows[i]["sourcePath"].as_str().unwrap_or(""),
            rows[j]["sourcePath"].as_str().unwrap_or(""),
        ));
        let covered = ids
            .iter()
            .take_while(|&&i| {
                let child = &rows[i];
                child["status"] == "completed"
                    && child["warning"].is_null()
                    && child["isDirectory"] == false
                    && child["error"].is_null()
            })
            .count();
        if covered < MIN_CHILDREN {
            continue;
        }
        let hash = manifest(2, ids[..covered].iter().map(|&i| identity(&rows[i])));
        // A common column is stored once. Optional or varying fields remain
        // per child, so interrupted/failed exceptions are never elided.
        let mut common = rows[ids[0]].as_object().unwrap().clone();
        for &i in &ids[1..covered] {
            common.retain(|key, value| rows[i].get(key) == Some(value));
        }
        let mut table = Vec::with_capacity(covered);
        for (index, i) in ids.into_iter().enumerate() {
            let child = &mut rows[i];
            if index >= covered {
                child["directoryEntryIndex"] = json!(index);
                child["directoryEntryIdentity"] = Value::String(identity(child));
                continue;
            }
            let mut item = child.take();
            item.as_object_mut()
                .unwrap()
                .retain(|k, _| !common.contains_key(k));
            table.push(json!([i, item]));
        }
        rows[parent]["directoryResumeCheckpoint"] = json!({
            "version": 2, "coveredEntries": covered, "completedEntries": covered,
            "manifestHash":hash,
        });
        rows[parent]["completedFileTable"] = json!({"common":common,"rows":table});
    }
    rows.retain(|row| !row.is_null());
}

pub(super) fn expand(parent: &Value) -> Option<Vec<(usize, Value)>> {
    let table = parent.get("completedFileTable")?;
    let checkpoint = DirectoryCheckpoint::parse(parent.get("directoryResumeCheckpoint")?)?;
    let rows = table.get("rows")?.as_array()?;
    let common = table.get("common")?.as_object()?;
    if rows.is_empty()
        || rows.len() > MAX_CHILDREN
        || checkpoint.covered != rows.len()
        || checkpoint.completed != rows.len()
        || parent["isDirectory"] != true
        || parent["id"].as_str()?.is_empty()
        || *common.get("parentTaskId")? != parent["id"]
        || common.get("status")? != "completed"
    {
        return None;
    }
    let mut children = Vec::with_capacity(rows.len());
    for row in rows {
        let index = usize::try_from(row.get(0)?.as_u64()?).ok()?;
        let mut fields = row.get(1)?.as_object()?.clone();
        fields.extend(common.clone());
        let child = Value::Object(fields);
        if child["isDirectory"] != false || !child["warning"].is_null() {
            return None;
        }
        children.push((index, child));
    }
    (manifest(
        checkpoint.version,
        children.iter().map(|(_, child)| identity(child)),
    ) == checkpoint.manifest)
        .then_some(children)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_electron_legacy_checkpoint() {
        let checkpoint = DirectoryCheckpoint::parse(&json!({
            "version":1, "completedEntries":2, "coveredEntries":2,
            "manifestHash":"d1de328038e92362c187e4237f19427654bf24bd08f129be2502c05697e8ec65"
        }))
        .unwrap();
        let mut files =
            ["中.txt", "a"].map(|name| (format!("/src/{name}"), format!("/dst/{name}"), 10, 101));
        assert!(checkpoint.verify_prefix(&mut files));
    }

    #[test]
    fn matches_electron_v2_on_utf8_and_rejects_changed_files() {
        // Produced with domain/sftpDirectoryCheckpoint.ts from Netcatty@3ff1dc911.
        let checkpoint = DirectoryCheckpoint::parse(&json!({
            "version":2, "completedEntries":2, "coveredEntries":2,
            "manifestHash":"2d2a1dba849312258b54d948133d2424e3d7f5ee4a156b7bd95995e25da62f63"
        }))
        .unwrap();
        let mut files =
            ["中.txt", "a"].map(|name| (format!("/src/{name}"), format!("/dst/{name}"), 10, 101));
        assert!(checkpoint.verify_prefix(&mut files));
        files[1].3 += 1;
        assert!(!checkpoint.verify_prefix(&mut files));
        assert!(!checkpoint.verify_prefix(&mut files[..1]));
    }
}

impl DirectoryCheckpoint {
    /// Reconstruct the omitted completed files only after the full covered
    /// prefix matches a fresh scan and every exception has been accounted for.
    pub fn restored_children(
        &self,
        parent: &PersistedTransferTask,
        files: &mut [(String, String, u64, u64)],
        retained: &HashMap<(String, String), PersistedTransferTask>,
    ) -> Option<Vec<PersistedTransferTask>> {
        if !self.verify_prefix(files) {
            return None;
        }
        let mut children = Vec::with_capacity(self.completed);
        for (index, (source, target, size, modified)) in files[..self.covered].iter().enumerate() {
            if retained.contains_key(&(source.clone(), target.clone())) {
                continue;
            }
            let mut child = parent.clone();
            child.id = format!("{}:restored:{index}", parent.id);
            child.parent_task_id = Some(parent.id.clone());
            child.is_directory = false;
            child.directory_checkpoint = None;
            child.directory_entry_index = Some(index as u64);
            child.directory_entry_identity = Some(hex_digest(json!([source, target, size, modified]).to_string()));
            child.source_path = source.clone();
            child.target_path = target.clone();
            child.file_name = posix_basename(target);
            child.source_last_modified = Some(*modified);
            child.status = TransferTaskStatus::Completed;
            child.speed = 0;
            child.progress_mode = Some("bytes".into());
            child.total_bytes = *size;
            child.transferred_bytes = *size;
            child.checkpoint_bytes = Some(*size);
            child.phase = None;
            child.warning = None;
            child.error = None;
            child.reconnect_required = None;
            child.conflict = None;
            children.push(child);
        }
        (children.len() == self.completed).then_some(children)
    }
}
