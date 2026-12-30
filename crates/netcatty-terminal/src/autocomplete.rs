//! Suggestions from recorded commands, saved snippets and the original static Fig specs.
pub(crate) mod cwd;
mod fig;
mod history;
pub(crate) mod snippets;
use crate::ComposeSnippet;
use indexmap::IndexMap;
use netcatty_domain::{completion_history::Entry, models::TerminalSettings};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    sync::{Arc, LazyLock, Mutex},
};

#[derive(Clone)]
pub struct Preferences {
    pub enabled: bool,
    pub ghost: bool,
    pub popup: bool,
    pub debounce_ms: u64,
    pub min_chars: usize,
    pub limit: usize,
    pub host_only: bool,
    pub snippets: bool,
    /// Skip remote/local path listings (`04e-111`, single-channel bastions / network devices).
    pub skip_path_completion: bool,
}
impl gpui_kit::Global for Preferences {}
impl Default for Preferences {
    fn default() -> Self {
        Self::from(&TerminalSettings::default())
    }
}
impl From<&TerminalSettings> for Preferences {
    fn from(v: &TerminalSettings) -> Self {
        let number = |k, default| v.extras.get(k).and_then(|x| x.as_u64()).unwrap_or(default);
        Self {
            enabled: v.autocomplete_enabled,
            ghost: v.autocomplete_ghost_text && !v.autocomplete_popup_menu,
            popup: v.autocomplete_popup_menu,
            debounce_ms: number("autocompleteDebounceMs", 100),
            min_chars: number("autocompleteMinChars", 1) as usize,
            // Electron persisted 8 before a configurable limit existed.
            limit: match number("autocompleteMaxSuggestions", 50) {
                8 => 50,
                n => n.min(1000) as usize,
            },
            host_only: v
                .extras
                .get("autocompleteHistoryScope")
                .and_then(|x| x.as_str())
                != Some("global"),
            snippets: v
                .extras
                .get("autocompleteShowSnippets")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            skip_path_completion: v
                .extras
                .get("autocompleteSkipPathCompletion")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub text: String,
    pub label: String,
    pub detail: String,
    pub kind: &'static str,
    pub score: f64,
    pub snippet: Option<String>,
    pub frequency: u32,
    /// Optional history match classification (e.g. `Some("path-argument")` per `04e-109`/`04e-111`).
    pub history_match: Option<&'static str>,
}

/// Third-party plugin completion provider contract (`TerminalAutocomplete.tsx:101-118`, `04e-003`).
pub trait PluginCompletionProvider: Send + Sync {
    fn is_available(&self) -> bool;
    fn provide_completions(
        &self,
        input: &str,
        session_id: &str,
        cwd: Option<&str>,
    ) -> Vec<Suggestion>;
}

/// Merge plugin completion items into built-in suggestions, preserving built-in
/// precedence on colliding `text`, sorting by score desc + text asc, and capping to `limit`.
pub fn merge_plugin_completions(
    built_in: &mut Vec<Suggestion>,
    plugin_items: Vec<Suggestion>,
    limit: usize,
) {
    if plugin_items.is_empty() {
        return;
    }
    let existing: HashSet<String> = built_in.iter().map(|s| s.text.clone()).collect();
    for mut item in plugin_items {
        if item.text.is_empty() || existing.contains(&item.text) {
            continue;
        }
        item.kind = "plugin";
        built_in.push(item);
    }
    built_in.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.text.cmp(&b.text))
    });
    built_in.truncate(limit);
}
#[derive(Default, Deserialize)]
struct OptionValue {
    #[serde(default, rename = "a")]
    arguments: Vec<(String, String)>,
    #[serde(default, rename = "p")]
    paths: String,
}
#[derive(Default, Deserialize)]
struct Spec {
    #[serde(default, rename = "c")]
    preview_children: Vec<String>,
    #[serde(default, rename = "i")]
    option_groups: Vec<(usize, usize)>,
    #[serde(skip)]
    inherited_order: std::sync::OnceLock<Box<[usize]>>,
    #[serde(default, rename = "t")]
    attached_values: BTreeMap<String, Vec<(String, String)>>,
    #[serde(default, rename = "s")]
    subcommands: IndexMap<String, Spec>,
    #[serde(default, rename = "o")]
    options: Vec<(String, String)>,
    #[serde(default, rename = "a")]
    arguments: Vec<(String, String)>,
    #[serde(default, rename = "p")]
    paths: String,
    #[serde(default, rename = "v")]
    option_values: BTreeMap<String, OptionValue>,
    #[serde(default, rename = "d")]
    description: String,
}
// Equal-score Fig results keep bridge order, including aliases. This
// affects both the ten-command cap and the first inline suggestion.
type Index = BTreeMap<String, IndexMap<String, (usize, usize)>>;
static INDEX: LazyLock<Index> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/autocomplete/index.json"))
        .expect("bundled completion index")
});
// The bridge caches by command and target OS. Two catalog entries can
// reference the same compressed bytes but have independent alias order.
type CacheKey = (&'static str, bool);
static CACHE: Mutex<Vec<(CacheKey, Arc<Spec>)>> = Mutex::new(Vec::new());
fn spec(os: &str, name: &str) -> Option<Arc<Spec>> {
    let mac = os == "macos";
    let (name, &(offset, length)) = INDEX.get(if mac { "macos" } else { "linux" })?.get_key_value(name)?;
    let key = (name.as_str(), mac);
    let mut cache = CACHE.lock().ok()?;
    if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
        let entry = cache.remove(i);
        let result = entry.1.clone();
        cache.push(entry);
        return Some(result);
    }
    let bytes = include_bytes!("../assets/autocomplete/specs.gzpack")
        .get(offset..offset.checked_add(length)?)?;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut data)
        .ok()?;
    let parsed = Arc::new(serde_json::from_slice(&data).ok()?);
    if cache.len() >= 80 {
        cache.remove(0);
    }
    cache.push((key, Arc::clone(&parsed)));
    Some(parsed)
}
#[derive(Deserialize)]
struct DescriptionDictionary {
    translations: BTreeMap<String, String>,
    commands: BTreeMap<String, String>,
}
fn dictionary(data: &[u8]) -> DescriptionDictionary {
    serde_json::from_reader(flate2::read::GzDecoder::new(data))
        .expect("bundled completion translations")
}
pub(crate) fn localize(suggestions: &mut [Suggestion], locale: &str) {
    static CN: LazyLock<DescriptionDictionary> =
        LazyLock::new(|| dictionary(include_bytes!("../assets/autocomplete/zh-CN.json.gz")));
    static TW: LazyLock<DescriptionDictionary> =
        LazyLock::new(|| dictionary(include_bytes!("../assets/autocomplete/zh-TW.json.gz")));
    let dict = match locale {
        "zh-CN" => &*CN,
        "zh-TW" => &*TW,
        _ => return,
    };
    for s in suggestions {
        if s.kind == "command" && s.detail.is_empty() {
            if let Some(description) = dict.commands.get(&s.label) {
                s.detail.clone_from(description)
            }
        } else if matches!(s.kind, "command" | "subcommand" | "option" | "argument") {
            if let Some(translated) = dict.translations.get(&s.detail) {
                s.detail.clone_from(translated)
            }
        }
    }
}
pub(crate) fn shell_words_public(input: &str) -> Vec<&str> {
    shell_words(input)
}

fn shell_words(input: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (offset, c) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if quote == Some(c) {
            quote = None;
            continue;
        }
        if quote.is_none() {
            if matches!(c, '\'' | '"') {
                quote = Some(c)
            } else if c.is_whitespace() {
                if start < offset {
                    words.push(&input[start..offset])
                }
                start = offset + c.len_utf8()
            }
        }
    }
    words.push(&input[start..]);
    words
}
pub(crate) fn unquote_arg(word: &str) -> String {
    let word = word.trim();
    let stripped = word
        .strip_prefix(['\'', '"'])
        .unwrap_or(word);
    let stripped = stripped
        .strip_suffix(['\'', '"'])
        .unwrap_or(stripped);
    stripped.replace("\\ ", " ").to_lowercase()
}

fn normalized_name(raw: &str) -> String {
    let lower = raw.rsplit('/').next().unwrap_or(raw).to_lowercase();
    for suffix in [".exe", ".cmd", ".bat", ".sh", ".bash", ".zsh", ".fish"] {
        if let Some(base) = lower.strip_suffix(suffix) {
            return base.into();
        }
    }
    lower
}
struct ResolvedSpecContext<'a> {
    node: Option<&'a Spec>,
    parents: Vec<&'a Spec>,
    subcommands: Option<&'a IndexMap<String, Spec>>,
    fallback_options: Vec<(&'a str, &'a str)>,
    arguments: Option<&'a [(String, String)]>,
    paths: &'a str,
}

impl Spec {
    // A child flag without a value must also shadow a value-taking parent.
    fn option_owner<'a>(&'a self, parents: &[&'a Spec], name: &str) -> Option<&'a Spec> {
        std::iter::once(self).chain(parents.iter().copied())
            .find(|node| node.options.iter().any(|(label, _)| label == name))
    }
}

fn merge_option_lists<'a>(parents: &[&'a Spec]) -> Vec<(&'a str, &'a str)> {
    let mut merged = Vec::new();
    let mut seen = HashSet::new();
    for parent in parents {
        parent.prepare_inherited_order();
        for (label, detail) in parent.ordered_options() {
            if seen.insert(label.as_str()) {
                merged.push((label.as_str(), detail.as_str()));
            }
        }
    }
    merged
}

/// Walk the Fig spec subcommand tree following consumed tokens, skipping
/// required option argument values (`skip_next`), exposing option `args` when
/// cursor is at an option's argument slot, and inheriting deduplicated parent
/// options as `fallback_options` (`completionEngine.ts:616-700`, `04e-115`).
fn resolve_spec_context<'a>(spec: &'a Spec, consumed_tokens: &[&str]) -> ResolvedSpecContext<'a> {
    let mut current: &'a Spec = spec;
    let mut parents: Vec<&Spec> = Vec::new();
    let mut skip_next = false;
    let mut last_option_spec: Option<&'a OptionValue> = None;

    for token in consumed_tokens {
        if skip_next {
            skip_next = false;
            last_option_spec = None;
            continue;
        }
        if token.starts_with('-') {
            let opt_spec = current.option_owner(&parents, token)
                .and_then(|node| node.option_values.get(*token));
            if let Some(opt) = opt_spec {
                skip_next = true;
                last_option_spec = Some(opt);
            }
            continue;
        }
        if let Some(sub) = current.subcommands.get(*token) {
            parents.push(current);
            current = sub;
            continue;
        }
        break;
    }

    let inherited_options = merge_option_lists(&parents);
    if skip_next {
        if let Some(opt_spec) = last_option_spec {
            return ResolvedSpecContext {
                node: None,
                parents,
                subcommands: None,
                fallback_options: inherited_options,
                arguments: Some(&opt_spec.arguments),
                paths: opt_spec.paths.as_str(),
            };
        }
    }

    ResolvedSpecContext {
        node: Some(current),
        parents,
        subcommands: Some(&current.subcommands),
        fallback_options: inherited_options,
        arguments: Some(&current.arguments),
        paths: current.paths.as_str(),
    }
}
pub(crate) fn suggest(
    input: &str,
    os: &str,
    host: &str,
    history: &[Entry],
    snippets: &[ComposeSnippet],
    prefs: &Preferences,
) -> Vec<Suggestion> {
    if input.trim().is_empty() {
        return Vec::new();
    }
    let lower = input.to_lowercase();
    let now = chrono::Utc::now().timestamp_millis();
    let mut found = Vec::new();
    let matches = history.iter().filter(|e| {
        (!prefs.host_only || e.host_id == host)
            && e.command != input
            && !e.command.contains(char::is_control)
    });
    // skip_path_completion only suppresses filesystem I/O in the popup.
    // Network devices still match history against the last argument.
    let path = PathQuery::for_os(input, os);
    let words = shell_words(input);
    let token = words.last().copied().unwrap_or_default();
    let result_limit = if path.is_some() {
        prefs.limit.max(24)
    } else {
        prefs.limit
    };
    if path.is_some() {
        let command = normalized_name(words[0]);
        let prefix = unquote_arg(token);
        let mut recent = matches
            .clone()
            .filter(|e| {
                let saved_command = e.command.split(' ').next().unwrap_or_default();
                saved_command.to_lowercase() == command
                    && (prefix.is_empty()
                        || shell_words(&e.command)
                            .last()
                            .is_some_and(|arg| unquote_arg(arg).starts_with(&prefix)))
            })
            .collect::<Vec<_>>();
        recent.sort_by_key(|e| std::cmp::Reverse(e.last_used_at));
        let mut used = HashSet::new();
        for (i, e) in recent
            .into_iter()
            .filter(|e| used.insert(&e.command))
            .take(5)
            .enumerate()
        {
            found.push(Suggestion {
                text: e.command.clone(),
                label: e.command.clone(),
                detail: String::new(),
                kind: "history",
                score: 720. - i as f64,
                frequency: e.frequency,
                snippet: None,
                history_match: Some("path-argument"),
            });
        }
    }
    let needle = token.to_lowercase();
    fig::append(&mut found, input, os, &words, token, &needle);
    if path.is_none() {
        history::append(&mut found, matches, &lower, words.len() == 1, now);
    }
    if prefs.snippets && !snippets.is_empty() {
        let argument = words.len() > 1;
        let query = if argument {
            needle.trim()
                .trim_start_matches(['\'', '"'])
                .trim_end_matches(['\'', '"'])
                .replace("\\ ", " ")
        } else {
            lower.trim().to_owned()
        };
        if !query.is_empty() && (!argument || (path.is_none() && query.encode_utf16().count() >= 2)) {
            for s in snippets {
                let prefix = s.label.to_lowercase().starts_with(&query);
                if !prefix && !snippets::matches(s, &query, argument) {
                    continue;
                }
                found.push(Suggestion {
                    text: s.label.clone(),
                    label: s.label.clone(),
                    detail: s.command.clone(),
                    kind: "snippet",
                    score: 2000. + if prefix { 100. } else { 0. },
                    frequency: 0,
                    snippet: Some(s.id.clone()),
                    history_match: None,
                })
            }
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut seen = HashSet::new();
    found.retain(|s| seen.insert(s.text.clone()));
    found.truncate(result_limit);
    found
}

/// Clamp directory listing limit to `1..=200` (`remotePathCompleter.ts:342-345`, `04e-127`).
pub fn clamp_path_listing_limit(limit: usize) -> usize {
    limit.clamp(1, 200)
}

/// Components parsed from a typed path argument (`remotePathCompleter.ts:135-177`, `04e-126`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPathComponents {
    pub dir_to_list: String,
    pub filter_prefix: String,
    pub path_prefix: String,
    pub quote_suffix: String,
}

fn decode_shell_path_fragment(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut escaped = false;
    for ch in value.chars() {
        if escaped {
            result.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        result.push(ch);
    }
    if escaped {
        result.push('\\');
    }
    result
}

fn strip_wrapping_quotes(value: &str) -> &str {
    let s = value
        .strip_prefix('"')
        .or_else(|| value.strip_prefix('\''))
        .unwrap_or(value);
    s.strip_suffix('"')
        .or_else(|| s.strip_suffix('\''))
        .unwrap_or(s)
}

/// Normalize a POSIX-like path preserving leading `/`, `~/` root, and trailing `/`
/// (`remotePathCompleter.ts:377-426`, `04e-126`).
pub fn normalize_posix_like_path(input: &str) -> String {
    if input.is_empty() {
        return ".".to_owned();
    }
    let has_leading_slash = input.starts_with('/');
    let has_tilde_root = input == "~" || input.starts_with("~/");
    let has_trailing_slash = input.len() > 1 && input.ends_with('/');
    let fixed_root_segments = usize::from(has_tilde_root);
    let raw = if has_leading_slash {
        &input[1..]
    } else if has_tilde_root {
        input.get(2..).unwrap_or("")
    } else {
        input
    };
    let mut segments: Vec<&str> = if has_tilde_root { vec!["~"] } else { Vec::new() };
    for segment in raw.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if segments.len() > fixed_root_segments && segments.last() != Some(&"..") {
                segments.pop();
            } else if !has_leading_slash || has_tilde_root {
                segments.push("..");
            }
            continue;
        }
        segments.push(segment);
    }
    let mut result = if has_leading_slash {
        let joined = format!("/{}", segments.join("/"));
        if joined == "/" {
            return joined;
        }
        joined
    } else if !segments.is_empty() {
        segments.join("/")
    } else if has_tilde_root {
        "~".to_owned()
    } else {
        ".".to_owned()
    };
    if has_trailing_slash && result != "/" && result != "." && result != "~" {
        result.push('/');
    } else if has_trailing_slash && result == "~" {
        result = "~/".to_owned();
    }
    result
}

fn resolve_dir_lookup(path_token: &str, cwd: Option<&str>, prefer_relative_cwd: bool) -> String {
    if path_token.is_empty() {
        return if prefer_relative_cwd {
            ".".to_owned()
        } else {
            cwd.filter(|c| !c.is_empty()).unwrap_or(".").to_owned()
        };
    }
    if path_token.starts_with('/') || path_token == "~" || path_token.starts_with("~/") {
        return normalize_posix_like_path(path_token);
    }
    if prefer_relative_cwd {
        return normalize_posix_like_path(path_token);
    }
    if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        return normalize_posix_like_path(&format!("{cwd}/{path_token}"));
    }
    normalize_posix_like_path(path_token)
}

/// Parse a typed path argument into directory-to-list, decoded filter prefix,
/// visible prefix, and matching quote suffix (`remotePathCompleter.ts:135-177`, `04e-126`).
pub fn resolve_path_components(
    current_word: &str,
    cwd: Option<&str>,
    prefer_relative_cwd: bool,
) -> ResolvedPathComponents {
    let quote_prefix = if current_word.starts_with('"') {
        "\""
    } else if current_word.starts_with('\'') {
        "'"
    } else {
        ""
    };
    let quote_suffix = if !quote_prefix.is_empty() && current_word.ends_with(quote_prefix) && current_word.len() > 1 {
        quote_prefix
    } else {
        ""
    };
    let unquoted = strip_wrapping_quotes(current_word);

    if unquoted.is_empty() || matches!(unquoted, "." | "~" | "..") {
        let dir = if unquoted == "~" {
            "~".to_owned()
        } else if unquoted == ".." {
            resolve_dir_lookup("../", cwd, prefer_relative_cwd)
        } else {
            resolve_dir_lookup("", cwd, prefer_relative_cwd)
        };
        let path_prefix = if unquoted.is_empty() {
            quote_prefix.to_owned()
        } else {
            format!("{quote_prefix}{unquoted}/")
        };
        return ResolvedPathComponents {
            dir_to_list: dir,
            filter_prefix: String::new(),
            path_prefix,
            quote_suffix: quote_suffix.to_owned(),
        };
    }

    if let Some(last_slash) = unquoted.rfind('/') {
        let dir_part = &unquoted[..=last_slash];
        let filter_part = &unquoted[last_slash + 1..];
        let decoded_dir = if quote_prefix == "'" {
            dir_part.to_owned()
        } else {
            decode_shell_path_fragment(dir_part)
        };
        let decoded_filter = if quote_prefix == "'" {
            filter_part.to_owned()
        } else {
            decode_shell_path_fragment(filter_part)
        };
        let dir_to_list = resolve_dir_lookup(&decoded_dir, cwd, prefer_relative_cwd);
        return ResolvedPathComponents {
            dir_to_list,
            filter_prefix: decoded_filter,
            path_prefix: format!("{quote_prefix}{dir_part}"),
            quote_suffix: quote_suffix.to_owned(),
        };
    }

    let decoded_filter = if quote_prefix == "'" {
        unquoted.to_owned()
    } else {
        decode_shell_path_fragment(unquoted)
    };
    ResolvedPathComponents {
        dir_to_list: resolve_dir_lookup("", cwd, prefer_relative_cwd),
        filter_prefix: decoded_filter,
        path_prefix: quote_prefix.to_owned(),
        quote_suffix: quote_suffix.to_owned(),
    }
}

/// Resolve and join a path token against `cwd` (`remotePathCompleter.ts:179-193`, `04e-126`).
pub fn normalize_path_token_for_lookup(
    token: &str,
    cwd: Option<&str>,
    prefer_relative_cwd: bool,
) -> String {
    let parts = resolve_path_components(token, cwd, prefer_relative_cwd);
    if parts.filter_prefix.is_empty() {
        return parts.dir_to_list;
    }
    if parts.dir_to_list.is_empty() || parts.dir_to_list == "." {
        return parts.filter_prefix;
    }
    let sep = if parts.dir_to_list.ends_with('/') { "" } else { "/" };
    format!("{}{sep}{}", parts.dir_to_list, parts.filter_prefix)
}

#[derive(Clone)]
pub struct PathQuery {
    pub directory: String,
    pub prefix: String,
    pub folders_only: bool,
    leading: String,
    quoted: Option<char>,
    closing_quote: Option<char>,
}

pub struct PathListingRequest {
    pub directory: String,
    pub cwd: Option<String>,
    pub prefix: String,
    pub folders_only: bool,
    pub limit: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PathEntryKind {
    Directory,
    DirectorySymlink,
    Symlink,
    File,
}

impl PathQuery {
    // Path replies arrive after limit_suggestions_for_prompt has filtered the
    // initial rows. Never start that second source at a program read prompt.
    pub(crate) fn for_prompt(input: &str, os: &str, prompt: &str) -> Option<Self> {
        if crate::autocomplete_prompt::is_program_input_prompt_text(prompt) {
            return None;
        }
        Self::for_os(input, os)
    }


    pub fn for_os(input: &str, os: &str) -> Option<Self> {
        let words = shell_words(input);
        let template = if words.len() > 1 {
            spec(os, &normalized_name(words[0]))
                .map(|tree| resolve_spec_context(&tree, &words[1..words.len() - 1]).paths.to_owned())
        } else {
            None
        };
        Self::parse_template(input, template.as_deref())
    }
    pub fn parse(input: &str) -> Option<Self> {
        Self::parse_template(input, None)
    }
    /// Resolve `directory` against an optional shell `cwd` using POSIX normalization (`04e-126`).
    pub fn resolved_lookup_directory(&self, cwd: Option<&str>, prefer_relative_cwd: bool) -> String {
        resolve_dir_lookup(&self.directory, cwd, prefer_relative_cwd)
    }
    pub(crate) fn listing_request(
        &self,
        cwd: Option<String>,
        prompt_base: Option<&str>,
        limit: usize,
    ) -> PathListingRequest {
        PathListingRequest {
            directory: self.resolved_lookup_directory(prompt_base, prompt_base.is_none()),
            cwd,
            prefix: self.prefix.clone(),
            folders_only: self.folders_only,
            limit: clamp_path_listing_limit(limit),
        }
    }
    fn parse_template(input: &str, template: Option<&str>) -> Option<Self> {
        const COMMANDS: &str = "cd pushd ls ll la dir tree exa eza lsd cat less more head tail bat tac nl tee vim vi nvim nano emacs code subl micro helix hx joe mcedit cp mv rm mkdir rmdir touch ln install shred chmod chown chgrp stat file lsattr chattr find rg grep egrep fgrep ag fd locate wc sort uniq cut awk sed tar zip unzip gzip gunzip bzip2 bunzip2 xz unxz zstd 7z rar unrar scp rsync diff cmp patch source . bash sh zsh fish python python3 node ruby perl php rustc gcc g++ deno bun tsx ts-node du df chroot realpath readlink basename dirname md5sum sha256sum xxd hexdump xdg-open open start";
        let mut start = 0;
        let mut quoted = None;
        let mut last_close = None;
        let mut escaped = false;
        for (i, c) in input.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' && quoted != Some('\'') {
                escaped = true;
                continue;
            }
            if quoted == Some(c) {
                quoted = None;
                last_close = Some(i);
                continue;
            }
            if quoted.is_none() {
                if c == '\'' || c == '"' {
                    quoted = Some(c)
                } else if c.is_whitespace() {
                    start = i + c.len_utf8()
                }
            }
        }
        if start == 0 {
            return None;
        }
        let command = normalized_name(input.split_whitespace().next()?);
        let raw_token = &input[start..];
        let mut raw = raw_token;
        let closing_quote = raw.chars().next().filter(|q| {
            matches!(q, '\'' | '"')
                && raw.ends_with(*q)
                && last_close == Some(input.len() - q.len_utf8())
        });
        let quote = raw.chars().next().filter(|q| Some(*q) == quoted || Some(*q) == closing_quote);
        if let Some(q) = quote {
            raw = &raw[q.len_utf8()..]
        }
        if let Some(q) = closing_quote {
            raw = &raw[..raw.len() - q.len_utf8()];
        }
        if raw.contains(char::is_control) {
            return None;
        }
        let directory_command = matches!(command.as_str(), "cd" | "pushd" | "mkdir" | "rmdir");
        let typed_path = raw.starts_with('/')
            || raw.starts_with("./")
            || raw.starts_with("../")
            || raw.starts_with("~/")
            || matches!(raw, "." | ".." | "~");
        // Electron's shouldDoPathCompletion gives explicit paths precedence over
        // Fig. A leading dash excludes only the fallback command list.
        let folders_only = match template {
            _ if typed_path => directory_command,
            Some("folders") => true,
            Some("files") => false,
            _ if !raw.starts_with('-') && COMMANDS.split_whitespace().any(|s| s == command) => {
                directory_command
            }
            _ => return None,
        };
        if matches!(raw, "." | ".." | "~") {
            let dir = format!("{raw}/");
            let leading = format!("{}{}", &input[..start], if let Some(q) = quote { format!("{q}{dir}") } else { dir.clone() });
            return Some(Self {
                directory: dir,
                prefix: String::new(),
                folders_only,
                leading,
                quoted: quote,
                closing_quote,
            });
        }
        let pos = raw.rfind('/').map_or(0, |i| i + 1);
        let decode = |part: &str| {
            if quote == Some('\'') {
                part.to_owned()
            } else {
                decode_shell_path_fragment(part)
            }
        };
        Some(Self {
            directory: decode(&raw[..pos]),
            prefix: decode(&raw[pos..]),
            folders_only,
            leading: input[..start + quote.map_or(0, char::len_utf8) + pos].to_string(),
            quoted: quote,
            closing_quote,
        })
    }
    pub(crate) fn extend(
        &self,
        found: &mut Vec<Suggestion>,
        paths: Vec<(String, PathEntryKind)>,
        limit: usize,
    ) {
        let clamped_listing_limit = clamp_path_listing_limit(limit);
        let needle = self.prefix.to_lowercase();
        let mut added = 0usize;
        for (name, kind) in paths {
            if added >= clamped_listing_limit {
                break;
            }
            if self.folders_only && !matches!(kind, PathEntryKind::Directory | PathEntryKind::DirectorySymlink)
                || matches!(name.as_str(), "" | "." | "..")
                || !name.to_lowercase().starts_with(&needle)
                || name.contains(char::is_control)
                || name.contains('/')
            {
                continue;
            }
            let mut text = self.leading.clone();
            for c in name.chars() {
                if self.quoted == Some('\'') && c == '\'' {
                    text.push_str("'\\''");
                    continue;
                }
                let escape = match self.quoted {
                    Some('"') => matches!(c, '$' | '\\' | '\x60' | '"'),
                    Some(_) => false,
                    None => {
                        !c.is_alphanumeric()
                            && !matches!(c, '_' | '-' | '.' | '/' | '+' | ',' | ':' | '@')
                    }
                };
                if escape {
                    text.push('\\')
                }
                text.push(c)
            }
            let folder = kind == PathEntryKind::Directory;
            if folder {
                text.push('/')
            }
            if let Some(quote) = self.closing_quote {
                text.push(quote);
            }
            found.push(Suggestion {
                text,
                label: format!("{name}{}", if folder { "/" } else { "" }),
                detail: String::new(),
                kind: match kind {
                    PathEntryKind::Directory => "folder",
                    PathEntryKind::DirectorySymlink | PathEntryKind::Symlink => "symlink",
                    PathEntryKind::File => "file",
                },
                score: 750.,
                frequency: 0,
                snippet: None,
                history_match: None,
            });
            added += 1;
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut seen = HashSet::new();
        found.retain(|s| seen.insert(s.text.clone()));
        found.truncate(limit.max(24));
    }
}

#[cfg(test)]
#[path = "autocomplete_tests.rs"]
mod tests;
