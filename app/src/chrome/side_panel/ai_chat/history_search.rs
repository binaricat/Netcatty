//! Source: domain/sessionHistorySearch.ts and domain/searchMatcher.ts.
use super::*;
pub(super) use netcatty_catty_read::history_search::prefix;
use netcatty_catty_read::history_search::{Index, Query, FIELD_LIMIT};
use serde_json::Value;
use std::{collections::HashSet, sync::Weak};

pub(super) const INITIAL_ROWS: usize = 80;

struct CachedIndex {
    record: Weak<Value>,
    title: String,
    index: Arc<Index>,
}
#[derive(Default)]
struct IndexCache {
    rows: HashMap<String, CachedIndex>,
    cost: usize,
}
impl IndexCache {
    fn retain(&mut self, rank: &HashMap<String, usize>) {
        self.rows.retain(|id, entry| {
            let keep = rank.contains_key(id) && entry.record.strong_count() > 0;
            if !keep {
                self.cost -= entry.index.cost();
            }
            keep
        });
    }
    fn remove(&mut self, id: &str) {
        if let Some(entry) = self.rows.remove(id) {
            self.cost -= entry.index.cost();
        }
    }
    fn get(&self, id: &str, record: &Arc<Value>, title: &str) -> Option<Arc<Index>> {
        self.rows
            .get(id)
            .filter(|r| r.record.ptr_eq(&Arc::downgrade(record)) && r.title == title)
            .map(|r| r.index.clone())
    }
    fn insert(
        &mut self,
        id: &str,
        record: &Arc<Value>,
        title: &str,
        index: Arc<Index>,
        rank: &HashMap<String, usize>,
    ) {
        self.remove(id);
        while self.rows.len() >= 64 || self.cost + index.cost() > 4_000_000 {
            let lowest = self
                .rows
                .keys()
                .max_by_key(|key| rank.get(*key).copied().unwrap_or(usize::MAX));
            let Some(victim) = lowest
                .filter(|key| rank.get(*key).copied().unwrap_or(usize::MAX) > rank[id])
                .cloned()
            else {
                return;
            };
            self.remove(&victim);
        }
        self.cost += index.cost();
        self.rows.insert(
            id.to_owned(),
            CachedIndex {
                record: Arc::downgrade(record),
                title: title.to_owned(),
                index,
            },
        );
    }
}
// The last revision distinguishes two live deltas in the same millisecond. Stored
// records keep their shared identity across draws until that record is replaced.
type Version = (i64, usize, Option<u64>);
type Row = (String, Version);

#[derive(Default)]
pub(super) struct Search {
    cache: Arc<Mutex<IndexCache>>,
    query: Option<(String, String)>,
    rows: Vec<Row>,
    decisions: HashMap<Row, bool>,
    generation: u64,
    found: Option<Arc<HashSet<String>>>,
    worker: Option<CancellationToken>,
    pub(super) limit: usize,
}

impl Search {
    pub(super) fn request_reset(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.cancel();
        }
        let next = self.generation.wrapping_add(1);
        *self = Self {
            generation: next,
            ..Default::default()
        };
    }

    fn request(&mut self, text: &str, fallback: &str, rows: Vec<Row>) {
        let query = (text.to_owned(), fallback.to_owned());
        let different = self.query.as_ref() != Some(&query);
        if !different && self.rows == rows {
            return;
        }
        if different {
            if let Some(worker) = self.worker.take() {
                worker.cancel();
            }
            self.generation = self.generation.wrapping_add(1);
            self.decisions.clear();
            self.query = Some(query);
        }
        let current: HashSet<_> = rows.iter().collect();
        self.decisions.retain(|row, _| current.contains(row));
        self.rows = rows;
        self.limit = INITIAL_ROWS;
        self.publish();
    }

    fn accept(&mut self, generation: u64, results: Vec<(Row, bool)>) {
        if self.generation != generation {
            return;
        }
        self.worker = None;
        let current: HashSet<_> = self.rows.iter().collect();
        self.decisions
            .extend(results.into_iter().filter(|(row, _)| current.contains(row)));
        self.publish();
    }

    fn publish(&mut self) {
        self.found = Some(Arc::new(
            self.decisions
                .iter()
                .filter(|(_, hit)| **hit)
                .map(|((id, _), _)| id.clone())
                .collect(),
        ));
    }
}

fn live_reply<'a>(panel: &'a LiveAiPanelRuntime, id: &str) -> Option<&'a ChatReply> {
    if panel.active_session_id.as_deref() == Some(id) {
        panel.reply.cancel.as_ref().map(|_| &panel.reply)
    } else {
        panel.background_replies.get(id)
    }
}

pub(super) fn filter(
    runtime: &Arc<Mutex<LiveAiPanelRuntime>>,
    sessions: &[&LiveChatSession],
    text: &str,
    fallback: &str,
    cx: &mut App,
) -> (Option<Arc<HashSet<String>>>, usize, bool) {
    let mut panel = runtime.lock();
    if text.trim().is_empty() {
        // The unfiltered list only needs its visible limit. Don't duplicate
        // every chat ID on every draw or keep old full-text indexes alive.
        let search = &mut panel.history_search;
        if search.query.is_some() {
            search.request_reset();
        }
        search.limit = search.limit.max(INITIAL_ROWS);
        return (None, search.limit, false);
    }
    let rows = sessions
        .iter()
        .map(|s| {
            (
                s.id.clone(),
                (
                    s.updated_at,
                    s.source.as_ref().map_or(0, |v| Arc::as_ptr(v) as usize),
                    live_reply(&panel, &s.id).map(|r| r.revision),
                ),
            )
        })
        .collect();
    panel.history_search.request(text, fallback, rows);
    let state = &panel.history_search;
    if state.worker.is_none() && state.decisions.len() < sessions.len() {
        let stop = CancellationToken::new();
        let generation = state.generation;
        let query = Query::new(text);
        let rank: HashMap<_, _> = sessions
            .iter()
            .enumerate()
            .map(|(n, s)| (s.id.clone(), n))
            .collect();
        let inputs = sessions
            .iter()
            .zip(&state.rows)
            .filter(|(_, row)| !state.decisions.contains_key(*row))
            .map(|(s, row)| {
                let title = if s.title.is_empty() {
                    fallback
                } else {
                    &s.title
                };
                let live = live_reply(&panel, &s.id)
                    .map(|reply| {
                        let mut current = (**s).clone();
                        current.messages.clone_from(&reply.messages);
                        current
                    })
                    .or_else(|| s.source.is_none().then(|| (**s).clone()));
                (
                    row.clone(),
                    prefix(title, FIELD_LIMIT).to_owned(),
                    s.source.clone(),
                    s.deferred,
                    live,
                )
            })
            .collect::<Vec<_>>();
        let cache = state.cache.clone();
        let store = panel.history_store.clone();
        let scope = panel.plugin.is_some().then(|| panel.scope.clone());
        let settings = panel.settings_dir.clone();
        panel.history_search.worker = Some(stop.clone());
        let task = cx.background_executor().spawn(async move {
            cache.lock().retain(&rank);
            let cap = settings
                .as_deref()
                .map_or(Some(200), SettingsRuntime::message_cap_in_dir);
            let mut error = None;
            let mut decisions = Vec::with_capacity(inputs.len());
            for (row, title, stored, deferred, live) in inputs {
                if stop.is_cancelled() {
                    break;
                }
                let matched = if let Some(live) = live {
                    // A live response can change before the vault saves the turn.
                    Index::new(&title, &live.record(&ChatScope::default())).matches(&query)
                } else {
                    let record = stored.unwrap_or_else(|| Arc::new(Value::Null));
                    let cached = cache.lock().get(&row.0, &record, &title);
                    let index = if let Some(index) = cached {
                        index
                    } else {
                        // Keep only the bounded search index, never the loaded attachments.
                        let body = if deferred {
                            match store.as_ref().map(|store| store.read_one(&row.0)) {
                                Some(Ok(Some(body)))
                                    if scope
                                        .as_ref()
                                        .is_none_or(|s| plugin_panel::owns_record(s, &body)) =>
                                {
                                    netcatty_catty_core::project_retained_messages(
                                        Arc::new(body),
                                        cap,
                                    )
                                }
                                other => {
                                    if let Some(Err(e)) = other {
                                        error = Some(e.to_string());
                                    }
                                    decisions.push((row, false));
                                    continue;
                                }
                            }
                        } else {
                            record.clone()
                        };
                        let index = Arc::new(Index::new(&title, &body));
                        if !stop.is_cancelled() {
                            cache
                                .lock()
                                .insert(&row.0, &record, &title, index.clone(), &rank);
                        }
                        index
                    };
                    index.matches(&query)
                };
                decisions.push((row, matched));
            }
            (decisions, error)
        });
        let runtime = Arc::downgrade(runtime);
        cx.spawn(async move |cx| {
            let (results, error) = task.await;
            if let Some(runtime) = runtime.upgrade() {
                let mut panel = runtime.lock();
                if panel.history_search.generation == generation {
                    if error.is_some() {
                        panel.panel_command_note = error;
                    }
                    panel.history_search.accept(generation, results);
                    drop(panel);
                    cx.update(|cx| cx.refresh_windows());
                }
            }
        })
        .detach();
    }
    let state = &panel.history_search;
    (state.found.clone(), state.limit, state.worker.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn changing_one_chat_does_not_restart_the_entire_history_scan() {
        let row = |id: &str, version: u64| (id.to_owned(), (0, 0, Some(version)));
        let a = row("live", 0);
        let b = row("archived", 0);
        let c = row("deleted", 0);
        let mut search = Search::default();
        search.request("needle", "untitled", vec![a.clone(), b.clone(), c.clone()]);
        let started = search.generation;
        let worker = CancellationToken::new();
        search.worker = Some(worker.clone());
        for version in 1..40 {
            search.request("needle", "untitled", vec![b.clone(), row("live", version)]);
        }
        assert!(!worker.is_cancelled());
        search.accept(started, vec![(a, true), (b.clone(), true), (c, true)]);
        assert_eq!(search.decisions, HashMap::from([(b.clone(), true)]));
        let newest = row("live", 39);
        search.accept(started, vec![(newest.clone(), false)]);
        assert_eq!(search.decisions.get(&newest), Some(&false));
        search.request("changed", "untitled", vec![newest.clone(), b.clone()]);
        search.accept(started, vec![(b, true), (newest, true)]);
        assert!(search.decisions.is_empty());
    }
    #[::core::prelude::v1::test]
    fn cache_keeps_recent_chats_and_replaces_a_changed_snapshot() {
        let mut cache = IndexCache::default();
        let record = Arc::new(json!({"messages":[]}));
        let ids = (0..80).map(|i| i.to_string()).collect::<Vec<_>>();
        let ranks = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect::<HashMap<_, _>>();
        for id in ids.iter().rev() {
            cache.insert(
                id,
                &record,
                "Test",
                Arc::new(Index::new("Test", &record)),
                &ranks,
            );
            assert!(cache.rows.len() <= 64 && cache.cost <= 4_000_000);
        }
        assert!(cache.get("0", &record, "Test").is_some());
        assert!(cache.get("79", &record, "Test").is_none());
        let updated = Arc::new(json!({"messages":[{"content":"updated"}]}));
        assert!(cache.get("0", &updated, "Test").is_none());
        cache.insert(
            "0",
            &updated,
            "New",
            Arc::new(Index::new("New", &updated)),
            &ranks,
        );
        drop(record);
        cache.retain(&ranks);
        assert_eq!(cache.rows.len(), 1);
        assert!(cache
            .get("0", &updated, "New")
            .unwrap()
            .matches(&Query::new("updated")));
    }
}
