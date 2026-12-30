//! User-managed skill routing and prompt budgets from Electron userSkills.cjs.
use std::collections::HashSet;
#[cfg(test)]
mod tests;

pub struct Skill {
    pub directory: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub warnings: Vec<String>,
}
pub fn slug(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

const MAX_INDEX_SKILLS: usize = 8;
const DESCRIPTION: usize = 160;
const INDEX: usize = 1400;
const EXPLICIT: usize = 4;
const MATCHED: usize = 2;
const BODY: usize = 6000;
const TOTAL: usize = 12000;

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}
// Match JS string budgets without emitting half of a surrogate pair.
fn prefix(s: &str, mut limit: usize) -> &str {
    for (i, c) in s.char_indices() {
        let Some(rest) = limit.checked_sub(c.len_utf16()) else {
            return &s[..i];
        };
        limit = rest;
    }
    s
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| {
        w.len() >= 3
            && !matches!(
                *w,
                "the"
                    | "and"
                    | "for"
                    | "with"
                    | "that"
                    | "this"
                    | "from"
                    | "into"
                    | "when"
                    | "then"
                    | "only"
                    | "your"
                    | "will"
                    | "should"
                    | "have"
                    | "has"
                    | "had"
                    | "using"
                    | "use"
                    | "agent"
                    | "skill"
                    | "skills"
                    | "task"
                    | "file"
                    | "files"
                    | "user"
                    | "about"
            )
    })
}

fn phrase(prompt: &str, name: &str) -> bool {
    let needle = name.trim().to_lowercase();
    !needle.is_empty()
        && prompt.match_indices(&needle).any(|(i, _)| {
            let end = i + needle.len();
            (i == 0 || prompt[..i].ends_with(char::is_whitespace))
                && (end == prompt.len()
                    || prompt[end..]
                        .starts_with(|c: char| c.is_whitespace() || ".,!?;:".contains(c)))
        })
}

fn score(skill: &Skill, prompt: &str, tokens: &HashSet<&str>) -> usize {
    if phrase(prompt, &skill.name) || phrase(prompt, &skill.directory) {
        return 50;
    }
    let text = format!("{} {}", skill.name, skill.description).to_lowercase();
    let count = words(&text).filter(|w| tokens.contains(w)).count();
    count
}

fn index(ready: &[&Skill]) -> String {
    let mut entries = Vec::new();
    let mut used = 0;
    for skill in ready.iter().take(MAX_INDEX_SKILLS) {
        let mut desc = skill
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if units(&desc) > DESCRIPTION {
            desc = format!("{}...", prefix(&desc, DESCRIPTION - 3).trim_end());
        }
        let entry = format!("{}: {desc}", skill.name);
        used += units(&entry) + if entries.is_empty() { 0 } else { 2 };
        if used > INDEX {
            break;
        }
        entries.push(entry);
    }
    let more = ready.len() - entries.len();
    let mut line = entries.join("; ");
    if more > 0 {
        line.push_str(&format!("; and {more} more"))
    }
    format!("Available user skills: {line}.")
}

fn summary(slugs: &[&str]) -> String {
    let mut list = slugs
        .iter()
        .take(4)
        .map(|s| format!("/{s}"))
        .collect::<Vec<_>>()
        .join(", ");
    if slugs.len() > 4 {
        list.push_str(&format!(", and {} more", slugs.len() - 4))
    }
    list
}

fn sections(parts: &mut Vec<String>, skills: &[&Skill]) {
    if skills.is_empty() {
        return;
    }
    parts.push("Matched user-managed skills for this request:".into());
    let mut remaining = TOTAL;
    let mut included = false;
    let mut omitted = vec![];
    let mut stop = skills.len();
    let mut truncated = None;
    for (i, skill) in skills.iter().enumerate() {
        let heading = format!("### {}\n", skill.name);
        let limit = BODY.min(remaining.saturating_sub(units(&heading)));
        let body = skill.body.trim();
        if limit == 0 || body.is_empty() {
            omitted.push(skill.slug.as_str());
            continue;
        }
        if included && units(body) > limit {
            omitted.push(skill.slug.as_str());
            stop = i;
            continue;
        }
        let content = prefix(body, limit);
        if content.is_empty() {
            omitted.push(skill.slug.as_str());
            continue;
        }
        let section = format!("{heading}{content}");
        remaining -= units(&section);
        parts.push(section);
        included = true;
        if content.len() < body.len() {
            truncated = Some(skill.slug.as_str());
            stop = i + 1;
            break;
        }
    }
    // Electron reports the tail starting at the last budget cut, even if
    // a smaller later section fit in the remaining space.
    for skill in &skills[stop..] {
        if !omitted.contains(&skill.slug.as_str()) {
            omitted.push(skill.slug.as_str())
        }
    }
    if let Some(slug) = truncated {
        parts.push(format!("Some matched user-managed skill content was truncated to stay within the prompt budget: /{slug}."));
    }
    if !omitted.is_empty() {
        parts.push(format!("Additional matched user-managed skills were omitted to stay within the prompt budget: {}.",summary(&omitted)));
    }
}

pub fn context(skills: &[Skill], prompt: &str, selected: &[String]) -> Option<String> {
    let ready: Vec<_> = skills.iter().filter(|s| s.warnings.is_empty()).collect();
    if ready.is_empty() {
        return None;
    }
    let mut parts = vec![
        "User-managed skills are installed in Netcatty.".into(),
        index(&ready),
        "Use a user-managed skill only when it clearly matches the current request.".into(),
    ];
    let mut seen = HashSet::new();
    let mut explicit = selected
        .iter()
        .map(|s| slug(s))
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect::<Vec<_>>();
    if explicit.len() > EXPLICIT {
        parts.push(format!("The user selected {} additional Netcatty user skills that were omitted to stay within the prompt budget.",explicit.len()-EXPLICIT));
        explicit.truncate(EXPLICIT);
    }
    let mut chosen = vec![];
    let mut missing = vec![];
    for id in &explicit {
        if let Some(skill) = ready.iter().find(|s| &s.slug == id) {
            chosen.push(*skill)
        } else {
            missing.push(id.as_str())
        }
    }
    if !missing.is_empty() {
        parts.push(format!("The user explicitly selected these Netcatty user skills for this request, but their content is currently unavailable: {}.",summary(&missing)));
    }
    let prompt = prompt.trim().to_lowercase();
    let tokens = words(&prompt).collect();
    let mut scored = ready
        .into_iter()
        .filter(|s| !explicit.contains(&s.slug))
        .map(|s| (score(s, &prompt, &tokens), s))
        .filter(|(score, _)| *score >= 2)
        .collect::<Vec<_>>();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    chosen.extend(scored.into_iter().take(MATCHED).map(|(_, s)| s));
    sections(&mut parts, &chosen);
    Some(parts.join("\n\n"))
}

/// Renderer fallback when the catalog is unavailable or no entries are ready.
pub fn explicit_fallback(selected: &[String]) -> Option<String> {
    if selected.is_empty() {
        return None;
    }
    let ids = selected
        .iter()
        .map(|s| format!("/{s}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("The user explicitly selected these Netcatty user skills for this request: {ids}. Honor those selections even if their expanded skill content is unavailable."))
}
