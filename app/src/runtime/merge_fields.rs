//! Merge local edits with fields saved by another window or process.
use netcatty_domain::DomainError;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
fn conflict() -> DomainError {
    DomainError::Storage(
        "Another window changed the same item. Reopen it before saving again.".into(),
    )
}

pub(crate) fn merge_field(
    field: &str,
    base: Option<&Value>,
    local: Option<&Value>,
    disk: Option<&Value>,
) -> Result<Option<Value>, DomainError> {
    if local == base || local == disk {
        return Ok(disk.cloned());
    }
    if disk == base {
        return Ok(local.cloned());
    }
    match (base, local, disk) {
        (Some(Value::Object(b)), Some(Value::Object(l)), Some(Value::Object(d))) => {
            let keys: BTreeSet<_> = b.keys().chain(l.keys()).chain(d.keys()).collect();
            let mut merged = Map::new();
            for key in keys {
                if let Some(v) = merge_field(key, b.get(key), l.get(key), d.get(key))? {
                    merged.insert(key.clone(), v);
                }
            }
            Ok(Some(Value::Object(merged)))
        }
        (b, Some(Value::Array(l)), Some(Value::Array(d)))
            if b.is_none() || b.is_some_and(Value::is_array) =>
        {
            let empty = Vec::new();
            Ok(Some(Value::Array(merge_rows(
                field,
                b.and_then(Value::as_array).unwrap_or(&empty),
                l,
                d,
            )?)))
        }
        (_, Some(l), Some(d)) if field == "syncedAt" && l.is_i64() && d.is_i64() => Ok(Some(
            Value::from(l.as_i64().unwrap().max(d.as_i64().unwrap())),
        )),
        _ => Err(conflict()),
    }
}

fn row_key(field: &str, row: &Value) -> Option<String> {
    if let Some(s) = row.as_str() {
        return Some(s.to_owned());
    }
    let key = match field {
        "groupConfigs" => "path",
        "completionHistory" => {
            return Some(
                serde_json::to_string(&(
                    row.get("hostId")?.as_str()?,
                    row.get("command")?.as_str()?,
                ))
                .ok()?,
            )
        }
        _ => "id",
    };
    row.get(key)?.as_str().map(str::to_owned)
}

fn keys(field: &str, rows: &[Value]) -> Result<Vec<String>, DomainError> {
    let ordered: Vec<_> = rows
        .iter()
        .map(|r| row_key(field, r).ok_or_else(conflict))
        .collect::<Result<_, _>>()?;
    if ordered.iter().collect::<BTreeSet<_>>().len() != ordered.len() {
        return Err(conflict());
    }
    Ok(ordered)
}

fn merge_rows(
    field: &str,
    base: &[Value],
    local: &[Value],
    disk: &[Value],
) -> Result<Vec<Value>, DomainError> {
    let b = keys(field, base)?;
    let l = keys(field, local)?;
    let d = keys(field, disk)?;
    fn index<'a>(keys: &'a [String], rows: &'a [Value]) -> BTreeMap<&'a String, &'a Value> {
        keys.iter().zip(rows).collect()
    }
    let (bi, li, di) = (index(&b, base), index(&l, local), index(&d, disk));
    let mut records = BTreeMap::new();
    for id in bi
        .keys()
        .chain(li.keys())
        .chain(di.keys())
        .copied()
        .collect::<BTreeSet<_>>()
    {
        if let Some(row) = merge_field(
            "",
            bi.get(id).copied(),
            li.get(id).copied(),
            di.get(id).copied(),
        )? {
            records.insert(id, row);
        }
    }
    // Resolve reorders only among rows that exist on all three sides.
    let common = |s: &[String]| {
        s.iter()
            .filter(|k| bi.contains_key(k) && li.contains_key(k) && di.contains_key(k))
            .cloned()
            .collect::<Vec<_>>()
    };
    let (bc, lc, dc) = (common(&b), common(&l), common(&d));
    if lc != bc && dc != bc && lc != dc {
        return Err(conflict());
    }
    let (primary, other) = if lc != bc { (&l, &d) } else { (&d, &l) };
    let primary_ids: BTreeSet<_> = primary.iter().collect();
    // Keep newly inserted rows next to their nearest surviving right-hand neighbour.
    let mut before: BTreeMap<Option<&String>, Vec<&String>> = BTreeMap::new();
    let mut anchor = None;
    for id in other.iter().rev().filter(|id| records.contains_key(id)) {
        if primary_ids.contains(id) {
            anchor = Some(id);
        } else {
            before.entry(anchor).or_default().push(id);
        }
    }
    let mut out = Vec::with_capacity(records.len());
    for next in primary.iter().map(Some).chain(std::iter::once(None)) {
        for id in before.remove(&next).into_iter().flatten().rev().chain(next) {
            if let Some(row) = records.remove(id) {
                out.push(row);
            }
        }
    }
    Ok(out)
}
