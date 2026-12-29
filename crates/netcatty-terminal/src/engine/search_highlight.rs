use super::*;

/// Regex keyword highlight rule matching official `domain/models/terminal.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeywordHighlightRule {
    pub id: String,
    pub label: String,
    pub patterns: Vec<String>,
    pub color: String,
    pub enabled: bool,
    #[serde(default)]
    pub customized: bool,
}

/// Built-in Netcatty keyword highlight presets.
pub fn default_keyword_highlight_rules() -> Vec<KeywordHighlightRule> {
    vec![
        KeywordHighlightRule {
            id: "error".into(),
            label: "Error".into(),
            patterns: vec![
                r"(?i)\[err(?:or)?\]".into(),
                r"(?i)\b(?:error|fail(?:ed)?|fatal|critical|exception)\b".into(),
            ],
            color: "#F87171".into(),
            enabled: true,
            customized: false,
        },
        KeywordHighlightRule {
            id: "warning".into(),
            label: "Warning".into(),
            patterns: vec![
                r"(?i)\[warn(?:ing)?\]".into(),
                r"(?i)\b(?:warn(?:ing)?|caution|deprecated)\b".into(),
            ],
            color: "#FBBF24".into(),
            enabled: true,
            customized: false,
        },
        KeywordHighlightRule {
            id: "ok".into(),
            label: "OK".into(),
            patterns: vec![
                r"(?i)\[ok\]".into(),
                r"(?i)\b(?:ok|success(?:ful)?|passed|completed|done)\b".into(),
            ],
            color: "#34D399".into(),
            enabled: true,
            customized: false,
        },
        KeywordHighlightRule {
            id: "info".into(),
            label: "Info".into(),
            patterns: vec![
                r"(?i)\[(?:info|notice|note)\]".into(),
                r"(?i)\b(?:notice|note)\b".into(),
            ],
            color: "#3B82F6".into(),
            enabled: true,
            customized: false,
        },
        KeywordHighlightRule {
            id: "debug".into(),
            label: "Debug".into(),
            patterns: vec![
                r"(?i)\[(?:debug|trace|verbose)\]".into(),
                r"(?i)\b(?:debug|trace|verbose)\b".into(),
            ],
            color: "#A78BFA".into(),
            enabled: true,
            customized: false,
        },
        KeywordHighlightRule {
            id: "ip-mac".into(),
            label: "URL, IP & MAC".into(),
            patterns: vec![
                r#"https?://[^\s<>"'`]+"#.into(),
                r"\b(?:\d{1,3}\.){3}\d{1,3}\b".into(),
                r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b".into(),
            ],
            color: "#EC4899".into(),
            enabled: true,
            customized: false,
        },
    ]
}

/// Pre-compiled highlight rule for zero-overhead per-row matching.
#[derive(Debug, Clone)]
pub struct CompiledHighlightRule {
    pub regexes: Vec<Regex>,
    lookarounds: Vec<&'static (Regex, fancy_regex::Regex)>,
    pub color: gpui_kit::Hsla,
}

pub fn compile_highlight_rules(rules: &[KeywordHighlightRule]) -> Vec<CompiledHighlightRule> {
    use netcatty_settings_core::keyword_patterns::*;
    // Only shipped expressions may use backtracking on the paint thread. Match
    // the exact pattern, since users can edit a preset without changing its id.
    // A cheap necessary condition skips the VM on unrelated rows.
    static LOOKAROUNDS: std::sync::LazyLock<[(Regex, fancy_regex::Regex); 4]> =
        std::sync::LazyLock::new(|| {
            [
                (r"(?i)://|www\.", URL_PATTERN),
                (r"\d\.\d", IPV4_PATTERN),
                (r"::|(?:[[:xdigit:]]{1,4}:){2}", IPV6_PATTERN),
                (r"/", UNIX_PATH_PATTERN),
            ]
            .map(|(candidate, pattern)| {
                let regex = fancy_regex::RegexBuilder::new(pattern)
                    .case_insensitive(true)
                    .build()
                    .expect("valid built-in terminal pattern");
                (Regex::new(candidate).unwrap(), regex)
            })
        });

    rules
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| {
            // Xterm writes a 24-bit foreground. Only #RGB, #RRGGBB and
            // #RRGGBBAA are accepted, and the alpha byte is discarded.
            let raw = trim_highlight_field(&r.color);
            if !matches!(raw.len(), 4 | 7 | 9) {
                return None;
            }
            let mut color = parse_hex_hsla(raw)?;
            color.a = 1.;
            let mut regexes = Vec::new();
            let mut lookarounds = Vec::new();
            for pat in r.patterns.iter().filter(|pat| !pat.is_empty()) {
                if let Ok(re) = regex::RegexBuilder::new(pat).case_insensitive(true).build() {
                    regexes.push(re);
                } else if let Some(re) = LOOKAROUNDS.iter().find(|(_, re)| re.as_str() == pat) {
                    lookarounds.push(re);
                }
            }
            if regexes.is_empty() && lookarounds.is_empty() {
                None
            } else {
                Some(CompiledHighlightRule { regexes, lookarounds, color })
            }
        })
        .collect()
}

/// A highlighted column span on a single terminal row.
#[derive(Debug, Clone, PartialEq)]
pub struct HighlightSpan {
    pub col_start: usize,
    pub col_end: usize,
    pub color: gpui_kit::Hsla,
}

/// Compute keyword highlight spans for a row while skipping cells that already
/// carry non-default ANSI foreground/background colors (regression #3941).
pub fn match_keyword_highlights_on_row(
    row_text: &str,
    col_byte_map: &[usize],
    cell_has_ansi_color: &[bool],
    compiled: &[CompiledHighlightRule],
) -> Vec<HighlightSpan> {
    if row_text.is_empty() || compiled.is_empty() {
        return Vec::new();
    }
    // Electron collects nonempty ranges before splitting around ANSI
    // cells. An overlapping lower-priority match must not color its tail.
    let mut matches = Vec::new();
    for (priority, rule) in compiled.iter().enumerate() {
        for re in &rule.regexes {
            for m in re.find_iter(row_text).filter(|m| !m.is_empty()).take(256) {
                matches.push((m.start(), priority, std::cmp::Reverse(m.end())));
            }
        }
        for (candidate, re) in &rule.lookarounds {
            if !candidate.is_match(row_text) {
                continue;
            }
            for m in re.find_iter(row_text).map_while(Result::ok).take(256) {
                matches.push((m.start(), priority, std::cmp::Reverse(m.end())));
            }
        }
    }
    matches.sort_unstable();
    let mut spans = Vec::new();
    let mut accepted_end = 0;
    for (start, priority, std::cmp::Reverse(end)) in matches {
        if start < accepted_end {
            continue;
        }
        accepted_end = end;
        // The byte immediately before the exclusive end belongs to the
        // last matched cell, including any combining marks on that cell.
        let start_col = col_byte_map.partition_point(|&b| b <= start).saturating_sub(1);
        let end_col = col_byte_map.partition_point(|&b| b < end).min(cell_has_ansi_color.len());
        let mut col = start_col;
        while col < end_col {
            if cell_has_ansi_color[col] {
                col += 1;
                continue;
            }
            let first = col;
            while col < end_col && !cell_has_ansi_color[col] {
                col += 1;
            }
            spans.push(HighlightSpan {
                col_start: first,
                col_end: col,
                color: compiled[priority].color,
            });
        }
    }
    spans
}

#[cfg(test)]
#[path = "keyword_match_tests.rs"]
mod keyword_match_tests;

/// A search match location in grid coordinates (absolute line index: negative = scrollback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    pub line: i32,
    pub end_line: i32,
    pub col_start: usize,
    pub col_end: usize,
}

/// Terminal search bar state.
#[derive(Debug, Clone, Default)]
pub struct SearchState {
    pub open: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    /// Navigable positions, including intersecting literal occurrences.
    pub matches: Arc<[SearchMatch]>,
    /// xterm decorates only disjoint occurrences (at most 1000). Keep the
    /// original navigation list shared unless the two sets differ.
    pub(crate) decorations: Option<Arc<[SearchMatch]>>,
    pub(crate) overlapping: usize,
    pub(crate) last_search_revision: (u64, u64),
    /// Screen generation and scroll position at the time of the last scan.
    pub(crate) paint_origin: (u64, i64),
    // A weak reference to the hit slice would retain its full allocation after close.
    pub(crate) marker_lifetime: Option<Arc<()>>,
    pub active_index: usize,
    pub regex_error: Option<String>,
    /// Monotonic token incremented when Cmd+F / Ctrl+F is pressed while search is already open (#1789).
    pub focus_token: u64,
}

impl SearchState {
    pub fn match_count(&self) -> usize {
        self.matches.len().saturating_sub(self.overlapping)
    }

    pub(crate) fn painted_matches(&self) -> Arc<[SearchMatch]> {
        self.decorations.as_ref().unwrap_or(&self.matches).clone()
    }

    pub fn active_match(&self) -> Option<&SearchMatch> {
        self.matches.get(self.active_index)
    }

    pub fn next_match(&mut self) -> Option<&SearchMatch> {
        if self.matches.is_empty() {
            return None;
        }
        let active = self.active_match()?;
        let end = (active.end_line,active.col_end);
        self.active_index = self.matches.partition_point(|m| (m.line,m.col_start) < end) % self.matches.len();
        self.matches.get(self.active_index)
    }

    pub fn prev_match(&mut self) -> Option<&SearchMatch> {
        if self.matches.is_empty() {
            return None;
        }
        let active = self.active_match()?;
        let start = (active.line,active.col_start);
        self.active_index = self.matches.partition_point(|m| (m.end_line,m.col_end)<=start)
            .checked_sub(1).unwrap_or(self.matches.len()-1);
        self.matches.get(self.active_index)
    }

    /// Clear search highlights and query state when closing the search bar (`useTerminalSearch.ts`).
    pub fn reset(&mut self) {
        self.query.clear();
        self.matches = Arc::default();
        self.marker_lifetime = None;
        self.decorations = None;
        self.overlapping = 0;
        self.active_index = 0;
        self.regex_error = None;
    }
}

/// Official `notifyTerminalSearchTermChange` (`components/terminal/TerminalSearchBar.tsx:30-37`).
pub fn notify_terminal_search_term_change<F>(
    term: &str,
    previous_term: &str,
    mut on_search: F,
) -> String
where
    F: FnMut(&str) -> bool,
{
    if term == previous_term {
        return previous_term.to_string();
    }
    let _ = on_search(term);
    term.to_string()
}

/// Official `shouldResetOnSharedSearchClose` (`components/terminal/hooks/useTerminalSearch.ts`).
pub fn should_reset_on_shared_search_close(query: &str) -> bool {
    !query.is_empty()
}

