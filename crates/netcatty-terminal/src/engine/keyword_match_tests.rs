use super::*;

fn rule(patterns: &[&str], color: &str) -> KeywordHighlightRule {
    KeywordHighlightRule {
        id: "custom".into(),
        label: "Custom".into(),
        patterns: patterns.iter().map(|s| s.to_string()).collect(),
        color: color.into(),
        enabled: true,
        customized: true,
    }
}

fn spans(text: &str, rules: &[KeywordHighlightRule]) -> Vec<HighlightSpan> {
    let map: Vec<_> = (0..=text.len()).collect();
    match_keyword_highlights_on_row(
        text,
        &map,
        &vec![false; text.len()],
        &compile_highlight_rules(rules),
    )
}

#[test]
fn keyword_nonempty_ranges_respect_start_priority_and_length() {
    let red = rule(&["^", "(?:bC)", "b", ""], "#F8717100");
    let blue = rule(&["abcd", "bcde", "cdef"], "#60A5FA");
    let hits = spans("ABCDEF", &[red.clone(), blue.clone()]);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].col_start, hits[0].col_end), (0, 4));
    assert_eq!(hits[0].color, parse_hex_hsla("#60A5FA").unwrap());
    let hits = spans("BCDEF", &[red, blue]);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].col_start, hits[0].col_end), (0, 2));
    assert_eq!(hits[0].color, parse_hex_hsla("#F87171").unwrap());
    assert!(spans("x", &[rule(&["^", "$"], "#abc"), rule(&["x"], "#abcd")]).is_empty());
}

#[test]
fn keyword_ranges_cover_combining_cells_and_apply_per_pattern_budget() {
    let rules = compile_highlight_rules(&[rule(&["ab"], "#abc")]);
    let hits = match_keyword_highlights_on_row("ab\u{301}", &[0, 1, 4], &[false; 2], &rules);
    assert_eq!((hits[0].col_start, hits[0].col_end), (0, 2));
    let hits = spans(&("a".repeat(300) + "b"), &[rule(&["a", "b"], "#abc")]);
    assert_eq!(hits.len(), 257);
    assert_eq!(hits.last().unwrap().col_start, 300);
}
