//! Local command frequency and recency, separate from the last-used history rows.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub command: String,
    pub host_id: String,
    pub os: String,
    pub frequency: u32,
    pub created_at: i64,
    pub last_used_at: i64,
}
impl Entry {
    pub fn score(&self, now: i64) -> f64 {
        f64::from(self.frequency)
            * 0.5_f64.powf(now.saturating_sub(self.last_used_at).max(0) as f64 / 86_400_000.)
    }
}
pub fn record(entries: &mut Vec<Entry>, command: &str, host: &str, os: &str, now: i64) {
    let command = command.trim();
    if command.is_empty() || command.chars().count() > 2000 {
        return;
    }
    if let Some(row) = entries
        .iter_mut()
        .find(|row| row.command == command && row.host_id == host)
    {
        row.frequency = row.frequency.saturating_add(1);
        row.last_used_at = now;
        return;
    }
    entries.push(Entry {
        command: command.to_string(),
        host_id: host.to_string(),
        os: os.to_string(),
        frequency: 1,
        created_at: now,
        last_used_at: now,
    });
    if entries.iter().filter(|r| r.host_id == host).count() > 5000 {
        if let Some((i, _)) = entries
            .iter()
            .enumerate()
            .filter(|(_, r)| r.host_id == host)
            .min_by(|(_, a), (_, b)| a.score(now).total_cmp(&b.score(now)))
        {
            entries.remove(i);
        }
    }
    if entries.len() > 10000 {
        entries.sort_by(|a, b| b.score(now).total_cmp(&a.score(now)));
        entries.truncate(10000);
    }
}
