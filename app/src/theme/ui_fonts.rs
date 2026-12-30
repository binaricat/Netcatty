//! Interface typefaces and local IDs from infrastructure/config/uiFonts.ts and uiFontStore.ts.
use std::collections::{HashMap, HashSet};

const BUNDLED: &[(&str, &str)] = &[
    ("mona-sans", "Mona Sans"),
    ("space-grotesk", "Space Grotesk"),
    ("system-ui", "System UI"),
    ("inter", "Inter"),
    ("roboto", "Roboto"),
    ("open-sans", "Open Sans"),
    ("lato", "Lato"),
    ("nunito", "Nunito"),
    ("poppins", "Poppins"),
    ("source-sans-pro", "Source Sans Pro"),
    ("ubuntu", "Ubuntu"),
    ("noto-sans", "Noto Sans"),
    ("work-sans", "Work Sans"),
    ("dm-sans", "DM Sans"),
    ("montserrat", "Montserrat"),
    ("raleway", "Raleway"),
    ("quicksand", "Quicksand"),
    ("ibm-plex-sans", "IBM Plex Sans"),
    ("outfit", "Outfit"),
    ("plus-jakarta-sans", "Plus Jakarta Sans"),
    ("segoe-ui", "Segoe UI"),
    ("sf-pro", "SF Pro"),
];

#[derive(Clone)]
pub(crate) struct Choice {
    pub id: String,
    pub name: String,
}

impl Choice {
    fn new(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }
    fn local(name: &str) -> Self {
        let mut id = String::with_capacity(6 + name.len());
        id.push_str("local-");
        let mut first = true;
        for word in name.split_whitespace() {
            if !first {
                id.push('-');
            }
            first = false;
            for ch in word.chars() {
                for lower in ch.to_lowercase() {
                    id.push(lower);
                }
            }
        }
        Self {
            id,
            name: name.to_owned(),
        }
    }
}

pub(crate) fn choices(installed: &[String]) -> Vec<Choice> {
    let mut out = Vec::with_capacity(BUNDLED.len() + installed.len());
    out.extend(BUNDLED.iter().map(|(id, name)| Choice::new(id, name)));
    let bundled: HashSet<_> = BUNDLED.iter().map(|(id, _)| *id).collect();
    let mut local_indexes = HashMap::<String, usize>::with_capacity(installed.len());
    let mut families = HashSet::with_capacity(installed.len());
    for name in installed.iter().filter(|s| !s.trim().is_empty()) {
        if !families.insert(name.as_str()) {
            continue;
        }
        let item = Choice::local(name);
        if bundled.contains(item.id.trim_start_matches("local-")) {
            continue;
        }
        if let Some(&index) = local_indexes.get(&item.id) {
            out[index] = item;
        } else {
            local_indexes.insert(item.id.clone(), out.len());
            out.push(item);
        }
    }
    out
}

pub(crate) fn resolve(saved: &str, installed: &[String]) -> Choice {
    let saved = saved.trim();
    if saved == "system" {
        return Choice::new("system-ui", "System UI");
    }
    if let Some((id, name)) = BUNDLED
        .iter()
        .find(|(id, name)| *id == saved || *name == saved)
    {
        return Choice::new(id, name);
    }
    if let Some(name) = saved.strip_prefix("local-") {
        if let Some(found) = installed
            .iter()
            .rev()
            .map(|s| Choice::local(s))
            .find(|f| f.id == saved)
        {
            return found;
        }
        let recovered = name
            .split('-')
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                let first = chars.next().unwrap();
                format!("{}{}", first.to_uppercase(), chars.as_str())
            })
            .collect::<Vec<_>>()
            .join(" ");
        if !recovered.is_empty() {
            return Choice::new(saved, &recovered);
        }
    }
    // Early GPUI profiles persisted the display name of a freely entered local font.
    if !saved.is_empty()
        && (installed.iter().any(|s| s == saved)
            || saved
                .chars()
                .any(|ch| ch.is_uppercase() || ch.is_whitespace()))
    {
        return Choice::local(saved);
    }
    Choice::new(BUNDLED[0].0, BUNDLED[0].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_legacy_names_original_local_ids_and_bundled_priority() {
        let installed = ["UI Caps", "Mona Sans", "UI-Caps", "UI-Caps"].map(String::from);
        let options = choices(&installed);
        assert_eq!(
            options.iter().filter(|f| f.id == "local-ui-caps").count(),
            1
        );
        assert_eq!(
            options
                .iter()
                .find(|f| f.id == "local-ui-caps")
                .unwrap()
                .name,
            "UI-Caps"
        );
        assert!(!options.iter().any(|f| f.id == "local-mona-sans"));
        assert_eq!(resolve("local-ui-caps", &installed).name, "UI-Caps");
        assert_eq!(resolve("local-an-old-font", &[]).name, "An Old Font");
        assert_eq!(
            resolve("My Legacy Family", &[]).id,
            "local-my-legacy-family"
        );
        assert_eq!(resolve("system", &[]).id, "system-ui");
        assert_eq!(resolve("unavailable-builtin", &[]).id, "mona-sans");
    }
}
