//! Prefix and fuzzy history use separate top-five queries. Electron ranks
//! each before discarding duplicates already shown by the other sources.
use super::{Entry, Suggestion};

pub(super) fn append<'a>(
    found: &mut Vec<Suggestion>,
    entries: impl Iterator<Item = &'a Entry> + Clone,
    query: &str,
    command_position: bool,
    now: i64,
) {
    for prefix in [true, false] {
        if !prefix && (!command_position || query.encode_utf16().count() < 2 || found.len() >= 3) {
            break;
        }
        let mut best: Vec<(&Entry, f64)> = Vec::new();
        for entry in entries.clone() {
            let command = entry.command.to_lowercase();
            let weight = if prefix {
                if !command.starts_with(query) {
                    continue;
                }
                1.
            } else if let Some(score) = fuzzy_score(query, &command) {
                score
            } else {
                continue;
            };
            let score = weight * entry.score(now);
            if best.len() == 5 && score <= best[4].1 {
                continue;
            }
            if let Some(i) = best.iter().position(|(e, _)| e.command == entry.command) {
                if best[i].1 >= score {
                    continue;
                }
                best.remove(i);
            }
            let next = best.partition_point(|(_, prior)| *prior >= score);
            best.insert(next, (entry, score));
            best.truncate(5);
        }
        for (entry, _) in best {
            if !prefix && found.iter().any(|row| row.text == entry.command) {
                continue;
            }
            found.push(Suggestion {
                text: entry.command.clone(),
                label: entry.command.clone(),
                detail: String::new(),
                kind: "history",
                score: if prefix { 1000. } else { 500. } + f64::from(entry.frequency),
                frequency: entry.frequency,
                snippet: None,
                history_match: None,
            });
        }
    }
}

// Use the same units as JS string indices, including for astral characters.
// Scan once without allocating an intermediate UTF-16 string.
fn fuzzy_score(query: &str, command: &str) -> Option<f64> {
    let mut units = command.encode_utf16().enumerate();
    let mut previous_match = None;
    let mut boundary = true;
    let mut score = 0.;
    for needle in query.encode_utf16() {
        loop {
            let (i, unit) = units.next()?;
            let at_boundary = boundary;
            boundary = matches!(unit, 32 | 47 | 45 | 95); // space, slash, hyphen, underscore
            if unit == needle {
                score += 1.;
                if i == 0 {
                    score += 10.;
                }
                if previous_match == Some(i) {
                    score += 5.;
                }
                if at_boundary {
                    score += 3.;
                }
                previous_match = Some(i + 1);
                break;
            }
        }
    }
    Some(score)
}
