//! OSC 7 directory intervals. Never infer a directory from input or a later prompt.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(in crate::engine) struct Markers {
    origin: i64,
    entries: VecDeque<Entry>,
}

struct Entry {
    at: (i64, usize),
    host: String,
    path: String,
}

fn parse(data: &str) -> Option<(String, String)> {
    if data.chars().any(char::is_control) || data.contains('\\') {
        return None;
    }
    if data.starts_with('/') {
        return Some((String::new(), data.to_owned()));
    }
    data.strip_prefix("file://")?;
    let url = url::Url::parse(data).ok()?;
    let path = url.path();
    for (ix, _) in path.match_indices('%') {
        if !path
            .as_bytes()
            .get(ix + 1..ix + 3)?
            .iter()
            .all(u8::is_ascii_hexdigit)
        {
            return None;
        }
    }
    let decoded = crate::engine::osc_and_snapshot::percent_decode(path);
    if !decoded.starts_with('/') || decoded.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    Some((url.host_str().unwrap_or("").to_owned(), decoded))
}

impl Markers {
    pub(in crate::engine) fn note(&mut self, term: &Term<TermEventProxy>, data: &str) {
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let Some((host, path)) = parse(data) else {
            self.entries.clear();
            return;
        };
        let grid = term.grid();
        let cursor = &grid.cursor;
        let line = self.origin + i64::from(cursor.point.line.0);
        while self.entries.back().is_some_and(|entry| entry.at.0 >= line) {
            self.entries.pop_back();
        }
        self.entries.push_back(Entry {
            at: (
                line,
                cursor.point.column.0 + usize::from(cursor.input_needs_wrap),
            ),
            host,
            path,
        });
        if self.entries.len() > 5000 {
            self.entries.pop_front();
        }
    }

    pub(in crate::engine) fn scroll(
        &mut self,
        term: &Term<TermEventProxy>,
        region: Option<&Range<i32>>,
    ) {
        if self.entries.is_empty() || term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let grid = term.grid();
        let end = region.map_or(grid.screen_lines() as i32, |r| r.end);
        if grid.cursor.point.line.0 + 1 != end {
            return;
        }
        if region.is_some_and(|r| r.start != 0 || r.end != grid.screen_lines() as i32) {
            self.entries.clear();
            return;
        }
        self.origin += 1;
        let cap = grid.history_size() + 1;
        while self
            .entries
            .front()
            .is_some_and(|entry| entry.at.0 < self.origin - cap as i64)
        {
            self.entries.pop_front();
        }
    }

    /// Both endpoints must still be in the same interval, and on the latest host.
    pub(super) fn directory(
        &self,
        first: (i32, usize),
        last: (i32, usize),
        history: usize,
        absolute: bool,
    ) -> Option<Option<&str>> {
        let index = |(line, col): (i32, usize)| {
            self.entries
                .partition_point(|e| e.at <= (self.origin + i64::from(line), col))
        };
        let i = index(first);
        if i != index(last) {
            return None;
        }
        let Some(start) = i
            .checked_sub(1)
            .and_then(|n| self.entries.get(n))
            .filter(|e| e.at.0 >= self.origin - history as i64)
        else {
            return absolute.then_some(None);
        };
        if self.entries.back()?.host != start.host {
            return None;
        }
        let end = self.entries.get(i);
        if end.is_some_and(|e| e.host != start.host) {
            return None;
        }
        if absolute {
            return Some(None);
        }
        (start.path == end?.path).then_some(Some(start.path.as_str()))
    }
}
