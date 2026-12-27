use super::{normalized_name, resolve_spec_context, spec, Spec, Suggestion, INDEX};

pub(super) fn append(
    found: &mut Vec<Suggestion>,
    input: &str,
    os: &str,
    words: &[&str],
    token: &str,
    needle: &str,
) {
    let Some(index) = INDEX.get(if os == "macos" { "macos" } else { "linux" }) else {
        return;
    };
    // Electron rebuilds a replacement by joining the parsed words. This
    // collapses separators but preserves spaces inside quotes and escapes.
    let prefix = words[..words.len().saturating_sub(1)].join(" ");
    let separator = if prefix.is_empty() { "" } else { " " };
    let before = &format!("{prefix}{separator}");
    let mut offer = |name: &str, detail: &str, kind, score| {
        found.push(row(format!("{before}{name}"), name, detail, kind, score));
    };
    if words.len() <= 1 {
        if let Some(tree) = spec(os, needle) {
            preview(found, input, &tree, &[], false);
            return;
        }
        if needle.is_empty() {
            return;
        }
        // Nested specs such as aws/s3 are not executable names.
        for name in index
            .keys()
            .filter(|name| name.starts_with(needle))
            .filter(|name| !name.contains('/') && !name.contains(char::is_control))
            .take(10)
        {
            offer(name, "", "command", 600.);
        }
        return;
    }
    let Some(tree) = spec(os, &normalized_name(words[0])) else {
        return;
    };
    let ctx = resolve_spec_context(&tree, &words[1..words.len() - 1]);
    if !token.is_empty() && ctx.subcommands.is_some_and(|subs| subs.contains_key(token)) {
        // Some specs list options as subcommands (e.g. brew --prefix).
        // Resolve the full token stream to select the actual preview scope.
        let resolved = resolve_spec_context(&tree, &words[1..]);
        if let Some(node) = resolved.node {
            preview(found, input, node, &resolved.parents, true);
        } else {
            preview(found, input, &Spec::default(), &resolved.parents, true);
        }
        return;
    }
    let matches =
        |name: &str| name != token && name.starts_with(token) && !name.contains(char::is_control);
    if let Some(subs) = ctx.subcommands {
        for (name, sub) in subs {
            if matches(name) {
                offer(name, &sub.description, "subcommand", 800.);
            }
        }
    }
    let mut direct = false;
    for (name, description) in ctx.node.into_iter().flat_map(Spec::ordered_options) {
        if matches(name) {
            direct = true;
            offer(name, description, "option", 700.);
        }
    }
    if !direct {
        for (name, description) in &ctx.fallback_options {
            if matches(name) {
                offer(name, description, "option", 700.);
            }
        }
    }
    for (name, description) in ctx.arguments.unwrap_or_default() {
        if matches(name) {
            offer(name, description, "argument", 600.);
        }
    }

    if !token.starts_with('-') {
        return;
    }
    if !ctx
        .node
        .is_some_and(|node| attached(found, before, token, node))
        && !ctx
            .fallback_options
            .iter()
            .any(|(name, _)| name.starts_with(token))
    {
        for parent in ctx.parents {
            attached(found, before, token, parent);
        }
    }
}

fn preview(
    found: &mut Vec<Suggestion>,
    input: &str,
    node: &Spec,
    parents: &[&Spec],
    options: bool,
) {
    let start = found.len();
    for name in &node.preview_children {
        if let Some(child) = node.subcommands.get(name) {
            found.push(row(
                format!("{input} {name}"),
                name,
                &child.description,
                "subcommand",
                800.,
            ));
        }
    }
    if !options {
        return;
    }
    let inherited = node.options.is_empty();
    let sources = if inherited {
        parents
    } else {
        std::slice::from_ref(&node)
    };
    let mut seen = std::collections::HashSet::new();
    for source in sources {
        for &(first, end) in &source.option_groups {
            if found.len() - start >= 15 {
                return;
            }
            let Some((name, detail)) = source.ordered_options().nth(first) else {
                continue;
            };
            // Inherited flags merge identical alias groups. Direct previews
            // take the first 15 rows before the final text deduplication.
            if inherited
                && !seen.insert(
                    source
                        .ordered_options()
                        .skip(first)
                        .take(end - first)
                        .map(|(label, _)| label)
                        .collect::<Vec<_>>(),
                )
            {
                continue;
            }
            found.push(row(format!("{input} {name}"), name, detail, "option", 700.));
        }
    }
}

fn attached(found: &mut Vec<Suggestion>, before: &str, token: &str, node: &Spec) -> bool {
    if node.attached_values.is_empty()
        || node.options.iter().any(|(name, _)| name.starts_with(token))
    {
        return false;
    }
    let start = found.len();
    for (name, values) in &node.attached_values {
        let Some(rest) = token.strip_prefix(name) else {
            continue;
        };
        let typed = if name.starts_with("--") && name.len() > 2 {
            let Some(value) = rest.strip_prefix('=') else {
                continue;
            };
            value
        } else if name.len() == 2 && name.as_bytes()[1].is_ascii_alphanumeric() && !rest.is_empty()
        {
            rest
        } else {
            continue;
        };
        let prefix = &token[..token.len() - typed.len()];
        for (value, detail) in values {
            if value.starts_with(typed) && value != typed {
                found.push(row(
                    format!("{before}{prefix}{value}"),
                    value,
                    detail,
                    "argument",
                    600.,
                ));
            }
        }
    }
    found.len() != start
}

fn row(text: String, label: &str, detail: &str, kind: &'static str, score: f64) -> Suggestion {
    Suggestion {
        text,
        label: label.into(),
        detail: detail.into(),
        kind,
        score,
        frequency: 0,
        snippet: None,
        history_match: None,
    }
}

impl Spec {
    // mergeOptionLists in the renderer sorts each alias group in the cached
    // spec on first descent. Keep only the permutation, not cloned strings.
    pub(super) fn prepare_inherited_order(&self) {
        if !self
            .option_groups
            .iter()
            .any(|(start, end)| end - start > 1)
        {
            return;
        }
        self.inherited_order.get_or_init(|| {
            let mut order: Vec<_> = (0..self.options.len()).collect();
            for &(first, end) in &self.option_groups {
                order[first..end].sort_unstable_by_key(|&i| &self.options[i].0);
            }
            order.into_boxed_slice()
        });
    }

    pub(super) fn ordered_options(&self) -> impl Iterator<Item = &(String, String)> {
        let order = self.inherited_order.get();
        self.options
            .iter()
            .enumerate()
            .map(move |(i, item)| order.map_or(item, |order| &self.options[order[i]]))
    }
}
