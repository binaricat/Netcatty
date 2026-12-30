use super::*;

#[test]
fn clearing_a_long_session_releases_timestamp_capacity_but_preserves_the_prompt() {
    let engine = TerminalEngine::new(30, 5, 20_000);
    engine.feed_bytes(&b"history\r\n".repeat(16_384));
    engine.feed_bytes(b"prompt>");
    {
        let mut inner = engine.inner.lock();
        let top = inner.total_scrolled_lines;
        let line = top + i64::from(inner.term.grid().cursor.point.line.0);
        for n in 0..=line {
            inner.line_timestamps.insert(n, n + 1);
        }
        assert!(inner.line_timestamps.0.capacity() >= 16_384);
    }
    assert!(engine.clear_viewport(true));
    let inner = engine.inner.lock();
    assert_eq!(extract_line_trimmed(inner.term.grid(), 0), "prompt>");
    assert!(
        inner.line_timestamps.0.capacity() <= 5,
        "{} timestamps still reserved",
        inner.line_timestamps.0.capacity()
    );
}
