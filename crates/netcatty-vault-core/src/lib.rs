//! Vault host group paths. Stored paths and editable target paths have different separator rules.
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub enum GroupRenameError {
    Required,
    InvalidChars,
    DuplicatePath,
}

/// ECMAScript String.trim and /\s/ include BOM but exclude NEXT LINE.
pub fn js_whitespace(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// Rename only the final segment, preserving the stored parent verbatim.
pub fn renamed_group_path(
    target_path: &str,
    raw_name: &str,
    existing_groups: &[String],
) -> Result<String, GroupRenameError> {
    let trimmed = raw_name.trim_matches(js_whitespace);
    if trimmed.is_empty() {
        return Err(GroupRenameError::Required);
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err(GroupRenameError::InvalidChars);
    }
    let next_path = match target_path.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{trimmed}"),
        None => trimmed.to_string(),
    };
    if next_path != target_path && existing_groups.contains(&next_path) {
        return Err(GroupRenameError::DuplicatePath);
    }
    Ok(next_path)
}

/// Normalize a slash-delimited group path (trims whitespace & leading/trailing slashes).
pub fn normalize_group_path(raw: &str) -> String {
    raw.split('/')
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// Ancestor group paths from outermost to leaf (e.g. `"Prod/US/Web"` -> `["Prod", "Prod/US", "Prod/US/Web"]`).
pub fn ancestor_group_paths(path: &str) -> Vec<String> {
    collect_ancestors(path.split('/').map(str::trim))
}

/// Preserve the supplied spelling of each nonempty segment for work editor choices.
pub fn collect_ancestors<'a>(segments: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut acc = String::new();
    for seg in segments.filter(|s| !s.is_empty()) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        out.push(acc.clone());
    }
    out
}

pub fn normalize_group_target_path(value: &str) -> String {
    normalize_group_path(&value.replace('\\', "/"))
}

/// Group pickers preserve the exact stored path on an unrelated edit (legacy
/// paths can have their own connection defaults). New choices use canonical paths.
pub fn host_group_for_save(value: &str, original: Option<&str>) -> Option<String> {
    if Some(value) == original {
        return original.map(str::to_owned);
    }
    let path = normalize_group_target_path(value);
    (!path.is_empty()).then_some(path)
}

pub fn normalize_group_target_paths<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in values {
        let norm = normalize_group_target_path(raw);
        if !norm.is_empty() && seen.insert(norm.clone()) {
            out.push(norm);
        }
    }
    out
}

pub fn is_path_at_or_below(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{root}/"))
}

/// Minimize a set of selected group paths by dropping redundant descendants
/// (`domain/vaultGroupDeletion.ts:7-15`).
pub fn minimize_vault_group_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut unique: Vec<String> = paths
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(ToOwned::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    unique.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    let mut roots: Vec<String> = Vec::new();
    for path in unique {
        if !roots.iter().any(|root| is_path_at_or_below(&path, root)) {
            roots.push(path);
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancestors_keep_literal_backslashes_in_stored_names() {
        let path = r" / Lab\East // New / ";
        assert_eq!(normalize_group_path(path), r"Lab\East/New");
        assert_eq!(ancestor_group_paths(path), [r"Lab\East", r"Lab\East/New"]);
    }

    #[test]
    fn targets_deduplicate_after_normalization_in_first_seen_order() {
        assert_eq!(
            normalize_group_target_paths([r"Z\One", " / ", "A", " Z // One ", "a"]),
            ["Z/One", "A", "a"]
        );
    }

    #[test]
    fn deletion_roots_drop_descendants_but_keep_prefix_siblings() {
        assert_eq!(
            minimize_vault_group_paths(["Lab/New", "Lab2", " Lab ", "Lab", "", "Lab2/X"]),
            ["Lab", "Lab2"]
        );
        assert_eq!(
            minimize_vault_group_paths(["Lab/A", "Lab/a", r"Lab/A\B"]),
            ["Lab/A", "Lab/a", r"Lab/A\B"]
        );
    }

    #[test]
    fn group_rename_rejects_empty_segments_and_separators() {
        for name in ["", "  ", "\u{feff} \t"] {
            assert_eq!(
                renamed_group_path("Prod", name, &[]),
                Err(GroupRenameError::Required)
            );
        }
        for name in ["Prod/Bad", r"Prod\Bad"] {
            assert_eq!(
                renamed_group_path("Prod", name, &[]),
                Err(GroupRenameError::InvalidChars)
            );
        }
    }

    #[test]
    fn group_rename_checks_full_sibling_paths_except_self() {
        assert_eq!(renamed_group_path("Prod/EU", "\u{feff} APAC \u{feff}", &[]).unwrap(), "Prod/APAC");
        assert_eq!(renamed_group_path("Prod/EU", "\u{85}", &[]).unwrap(), "Prod/\u{85}");
        let groups = [
            "Prod".into(),
            "Prod/EU".into(),
            "Prod/US".into(),
            "APAC".into(),
        ];
        for (path, name) in [("Prod", "APAC"), ("Prod/EU", " US ")] {
            assert_eq!(
                renamed_group_path(path, name, &groups),
                Err(GroupRenameError::DuplicatePath)
            );
        }
        assert_eq!(
            renamed_group_path("Prod/EU", " EU ", &groups).unwrap(),
            "Prod/EU"
        );
        assert_eq!(
            renamed_group_path("Prod/EU", " APAC ", &groups).unwrap(),
            "Prod/APAC"
        );
    }

    #[test]
    fn group_picker_preserves_original_path_only_on_unchanged_edits() {
        let legacy = " prod / web ";
        assert_eq!(
            host_group_for_save(legacy, Some(legacy)).as_deref(),
            Some(legacy)
        );
        assert_eq!(
            host_group_for_save(legacy.trim(), Some(legacy)).as_deref(),
            Some("prod/web")
        );
        assert_eq!(
            host_group_for_save(r"stage\ // web", None).as_deref(),
            Some("stage/web")
        );
        assert_eq!(host_group_for_save("", Some(legacy)), None);
        assert_eq!(host_group_for_save("", None), None);
        assert_eq!(host_group_for_save("", Some("")).as_deref(), Some(""));
    }
}
