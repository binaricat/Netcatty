//! Port of `domain/searchMatcher.ts` `getHostSearchMatch`: scores a host against a
//! query over independent label, group, hostname and tag fields.
use crate::collation::js_whitespace;
use crate::vault_search::{normalized, IPV4, SEPARATORS};
use regex::Regex;
use std::sync::LazyLock;

static SEARCH_QUERY_PUNCT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"[\p{Pd}_/\\|.,，。;；:：!！?？()（）\[\]{}<>《》、"'`~·]"#).unwrap()
});

const PHASE_BONUS_STRICT: i64 = 1_000_000;
const PHASE_BONUS_LOOSE: i64 = 100_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Label,
    Hostname,
    Group,
    Tag,
}

impl Field {
    fn score(self) -> i64 {
        match self {
            Field::Label => 500,
            Field::Hostname => 380,
            Field::Group => 280,
            Field::Tag => 220,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Literal,
    Compact,
    PinyinFull,
    PinyinInitials,
}

impl Method {
    fn score(self) -> i64 {
        match self {
            Method::Literal => 50,
            Method::Compact => 25,
            Method::PinyinFull => 12,
            Method::PinyinInitials => 8,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Strict,
    Loose,
}

#[derive(Clone, Copy)]
struct Detail {
    field: Field,
    method: Method,
    phase: Phase,
}

impl Detail {
    fn score(self) -> i64 {
        self.field.score() + self.method.score()
    }
}

struct Source {
    field: Field,
    allow_pinyin: bool,
    text: String,
    compact: String,
}

impl Source {
    fn new(field: Field, allow_pinyin: bool, text: String) -> Self {
        let compact = compact(&text);
        Self {
            field,
            allow_pinyin,
            text,
            compact,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSearchMatch {
    pub score: i64,
    pub details: usize,
}

pub struct HostSearchFields<'a> {
    pub label: &'a str,
    pub group: &'a str,
    pub hostname: &'a str,
    pub tags: &'a [String],
}

fn compact(text: &str) -> String {
    SEPARATORS.replace_all(&normalized(text), "").into_owned()
}

fn pinyin_variants(text: &str) -> (String, String) {
    crate::pinyin::search_variants(text)
        .map(|(full, initials)| (compact(&full), compact(&initials)))
        .unwrap_or_default()
}

fn match_segment(segment: &str, source: &Source) -> Option<Detail> {
    let detail = |method, phase| Detail {
        field: source.field,
        method,
        phase,
    };
    if source.text.contains(segment) {
        return Some(detail(Method::Literal, Phase::Strict));
    }
    if SEARCH_QUERY_PUNCT.is_match(segment) {
        return None;
    }
    let compact_segment = compact(segment);
    if !compact_segment.is_empty()
        && source.field != Field::Hostname
        && source.compact.contains(&compact_segment)
    {
        return Some(detail(Method::Compact, Phase::Loose));
    }
    if !source.allow_pinyin || !segment.chars().any(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    if source.text.chars().all(|ch| (' '..='~').contains(&ch)) {
        return None;
    }
    let (full, initials) = pinyin_variants(&source.text);
    if full.contains(&compact_segment) {
        return Some(detail(Method::PinyinFull, Phase::Loose));
    }
    if initials.contains(&compact_segment) {
        return Some(detail(Method::PinyinInitials, Phase::Loose));
    }
    None
}

fn evaluate_sources(segments: &[&str], sources: &[Source]) -> Option<HostSearchMatch> {
    if sources.is_empty() {
        return None;
    }
    let mut details = Vec::with_capacity(segments.len());
    for segment in segments {
        let mut best: Option<Detail> = None;
        for source in sources {
            let Some(candidate) = match_segment(segment, source) else {
                continue;
            };
            if best.is_none_or(|current| candidate.score() > current.score()) {
                best = Some(candidate);
            }
        }
        details.push(best?);
    }
    let strict = details.iter().all(|detail| detail.phase == Phase::Strict);
    let base: i64 = details.iter().map(|detail| detail.score()).sum();
    let bonus = if strict {
        PHASE_BONUS_STRICT
    } else {
        PHASE_BONUS_LOOSE
    };
    Some(HostSearchMatch {
        score: base + bonus,
        details: details.len(),
    })
}

fn select_better(left: Option<HostSearchMatch>, right: Option<HostSearchMatch>) -> Option<HostSearchMatch> {
    match (left, right) {
        (None, right) => right,
        (left, None) => left,
        (Some(left), Some(right)) => {
            if left.score != right.score {
                Some(if left.score > right.score { left } else { right })
            } else if left.details != right.details {
                Some(if left.details < right.details { left } else { right })
            } else {
                Some(left)
            }
        }
    }
}

pub fn host_search_match(query: &str, host: &HostSearchFields) -> Option<HostSearchMatch> {
    let normalized_query = normalized(query);
    if normalized_query.is_empty() {
        return Some(HostSearchMatch {
            score: PHASE_BONUS_STRICT,
            details: 0,
        });
    }
    let segments: Vec<&str> = normalized_query.split(js_whitespace)
        .filter(|segment| !segment.is_empty()).collect();

    let mut human = Vec::new();
    let label = normalized(host.label);
    if !label.is_empty() {
        human.push(Source::new(Field::Label, true, label));
    }
    let group = normalized(host.group);
    if !group.is_empty() {
        human.push(Source::new(Field::Group, true, group));
    }
    for tag in host.tags.iter().filter(|tag| !tag.trim_matches(js_whitespace).is_empty()) {
        human.push(Source::new(Field::Tag, true, normalized(tag)));
    }
    let hostname = normalized(host.hostname);
    let network: Vec<Source> = if hostname.is_empty() {
        Vec::new()
    } else {
        vec![Source::new(Field::Hostname, false, hostname)]
    };

    select_better(
        evaluate_sources(&segments, &human),
        evaluate_sources(&segments, &network),
    )
}

/// Port of `matchesSearchQuery` (`domain/searchMatcher.ts`) with default options:
/// token and substring matching over every non-empty field, compact and pinyin fallbacks.
pub fn matches_search_query(query: &str, fields: &[&str]) -> bool {
    let normalized_query = normalized(query);
    if normalized_query.is_empty() {
        return true;
    }
    let normalized_fields: Vec<String> = fields
        .iter()
        .filter(|field| !field.trim_matches(js_whitespace).is_empty())
        .map(|field| normalized(field))
        .collect();
    if normalized_fields.is_empty() {
        return false;
    }
    if IPV4.is_match(&normalized_query) {
        return normalized_fields
            .iter()
            .any(|field| field.contains(&normalized_query));
    }
    let tokens: Vec<&str> = SEPARATORS
        .split(&normalized_query)
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }
    let haystack = normalized_fields.join(" ");
    if haystack.contains(&normalized_query) {
        return true;
    }
    let compact_query = compact(&normalized_query);
    if !compact_query.is_empty() && compact(&haystack).contains(&compact_query) {
        return true;
    }
    if tokens.iter().all(|token| haystack.contains(token)) {
        return true;
    }
    if !tokens.iter().any(|token| token.chars().any(|ch| ch.is_ascii_alphabetic())) {
        return false;
    }
    let (full, initials) = pinyin_variants(&haystack);
    if full.is_empty() && initials.is_empty() {
        return false;
    }
    tokens.iter().all(|token| {
        if haystack.contains(token) {
            return true;
        }
        let compact_token = compact(token);
        (!full.is_empty() && full.contains(&compact_token))
            || (!initials.is_empty() && initials.contains(&compact_token))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host<'a>(label: &'a str, group: &'a str, hostname: &'a str, tags: &'a [String]) -> HostSearchFields<'a> {
        HostSearchFields {
            label,
            group,
            hostname,
            tags,
        }
    }

    fn score(query: &str, fields: &HostSearchFields) -> Option<i64> {
        host_search_match(query, fields).map(|m| m.score)
    }

    #[test]
    fn empty_query_matches_strictly_without_details() {
        let fields = host("web", "", "", &[]);
        assert_eq!(
            host_search_match("   ", &fields),
            Some(HostSearchMatch {
                score: PHASE_BONUS_STRICT,
                details: 0,
            })
        );
    }

    #[test]
    fn literal_label_match_is_strict_and_scores_label_plus_literal() {
        let fields = host("prod-web", "", "", &[]);
        assert_eq!(
            score("prod", &fields),
            Some(PHASE_BONUS_STRICT + 500 + 50)
        );
    }

    #[test]
    fn literal_match_ranks_label_above_group_above_tag() {
        let tags = vec!["edge".to_owned()];
        let by_label = host("api-edge", "", "", &[]);
        let by_group = host("api", "edge-zone", "", &[]);
        let by_tag = host("api", "", "", &tags);
        let label_score = score("edge", &by_label).unwrap();
        let group_score = score("edge", &by_group).unwrap();
        let tag_score = score("edge", &by_tag).unwrap();
        assert!(label_score > group_score && group_score > tag_score);
        assert_eq!(group_score, PHASE_BONUS_STRICT + 280 + 50);
        assert_eq!(tag_score, PHASE_BONUS_STRICT + 220 + 50);
    }

    #[test]
    fn compact_match_ignores_separators_and_is_loose() {
        let fields = host("db prod 01", "", "", &[]);
        assert_eq!(score("db-prod", &fields), None);
        let fields = host("D-B Prod", "", "", &[]);
        assert_eq!(score("db prod", &fields), Some(PHASE_BONUS_LOOSE + 500 + 25 + 500 + 50));
    }

    #[test]
    fn punctuation_segments_never_use_compact_fallback() {
        let fields = host("api_v2", "", "", &[]);
        assert_eq!(score("api-v2", &fields), None);
        assert_eq!(score("api_v", &fields), Some(PHASE_BONUS_STRICT + 500 + 50));
    }

    #[test]
    fn hostname_matches_literally_only() {
        let fields = host("", "", "10.9.9.9", &[]);
        assert_eq!(score("10.9.9.9", &fields), Some(PHASE_BONUS_STRICT + 380 + 50));
        assert_eq!(score("109", &fields), None);
    }

    #[test]
    fn every_segment_must_match_somewhere_in_the_human_fields() {
        let fields = host("alpha", "beta", "", &[]);
        assert_eq!(score("alpha beta", &fields), Some(PHASE_BONUS_STRICT + 550 + 330));
        assert_eq!(score("alpha gamma", &fields), None);
    }

    #[test]
    fn human_and_hostname_fields_never_mix_for_one_query() {
        let fields = host("shandong", "", "10.6.1.8", &[]);
        assert_eq!(score("shandong 6", &fields), None);
    }

    #[test]
    fn username_and_notes_are_not_searched() {
        let fields = host("web", "", "", &[]);
        assert_eq!(score("root", &fields), None);
    }

    #[test]
    fn pinyin_full_and_initials_match_chinese_labels_loosely() {
        let fields = host("生产数据库", "", "", &[]);
        let full = host_search_match("shengchan", &fields).unwrap();
        assert_eq!(full.details, 1);
        assert_eq!(full.score, PHASE_BONUS_LOOSE + 500 + 12);
        let initials = host_search_match("scsjk", &fields).unwrap();
        assert_eq!(initials.score, PHASE_BONUS_LOOSE + 500 + 8);
    }

    #[test]
    fn hostname_source_never_uses_pinyin_or_compact() {
        let fields = host("", "", "服务器", &[]);
        assert_eq!(score("fuwuqi", &fields), None);
    }

    #[test]
    fn strict_match_outranks_loose_match_across_hosts() {
        let strict = host("db", "", "", &[]);
        let loose = host("d b", "", "", &[]);
        assert!(score("db", &strict).unwrap() > score("db", &loose).unwrap());
    }

    #[test]
    fn matches_search_query_matches_tab_and_shell_fields() {
        let vault = ["Vaults", "vault", "hosts", "connections"];
        assert!(matches_search_query("vault", &vault));
        assert!(matches_search_query("hosts", &vault));
        assert!(!matches_search_query("sftp", &vault));
        assert!(matches_search_query("", &vault));
        assert!(!matches_search_query("x", &[]));
    }

    #[test]
    fn matches_search_query_uses_pinyin_and_ipv4_contiguous_rules() {
        assert!(matches_search_query("shengchan", &["生产环境"]));
        assert!(matches_search_query("schj", &["生产环境"]));
        assert!(matches_search_query("10.9", &["10.9.9.9"]));
        assert!(!matches_search_query("10.99", &["10.9.9.9"]));
    }

    #[test]
    fn matches_search_query_token_and_compact_matching() {
        assert!(matches_search_query("bash zsh", &["zsh", "bash"]));
        assert!(!matches_search_query("bash fish", &["zsh", "bash"]));
        assert!(matches_search_query("zsh-bash", &["zshbash"]));
    }
}
