//! Outstanding automatic title requests are scoped to one saved conversation.
use super::chat_sessions::ChatSessionStore;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;

type Key = (PathBuf, String);
static PENDING: LazyLock<Mutex<HashMap<Key, CancellationToken>>> = LazyLock::new(Default::default);

pub(crate) struct TitleRequest {
    key: Key,
    pub cancel: CancellationToken,
}
impl Drop for TitleRequest {
    fn drop(&mut self) {
        PENDING.lock().remove(&self.key);
    }
}
impl ChatSessionStore {
    pub(crate) fn opening_title_request(
        &self,
        id: &str,
        turn: &CancellationToken,
    ) -> Option<TitleRequest> {
        let key = (self.0.root_dir().to_owned(), id.to_owned());
        let mut pending = PENDING.lock();
        if pending.contains_key(&key) || turn.is_cancelled() {
            return None;
        }
        let cancel = turn.child_token();
        pending.insert(key.clone(), cancel.clone());
        Some(TitleRequest { key, cancel })
    }
    pub(super) fn cancel_opening_title(&self, id: &str) {
        if let Some(token) = PENDING
            .lock()
            .get(&(self.0.root_dir().to_owned(), id.to_owned()))
        {
            token.cancel();
        }
    }
}
