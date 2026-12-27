//! Guest-owned condition keys live exactly as long as this package worker.
//! Values are used for matching only, never forwarded as invocation arguments.
use super::*;
use crate::plugin_host::{
    context_keys::{Evaluator, Snapshot},
    DefaultPluginHostService,
};
use tokio::sync::watch;

#[derive(Clone)]
pub(super) struct Changes {
    changed: watch::Sender<()>,
    snapshot: Arc<Mutex<Snapshot>>,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            changed: watch::channel(()).0,
            snapshot: Default::default(),
        }
    }
}

impl DefaultPluginHostService {
    pub fn contribution_changes(&self) -> watch::Receiver<()> {
        self.workers.changes.changed.subscribe()
    }
}

pub(super) struct Keys {
    owner: String,
    values: Mutex<Option<Arc<Json>>>,
    changes: Changes,
}

impl Keys {
    pub(super) fn new(changes: &Changes, owner: &str) -> Self {
        Self {
            owner: owner.to_owned(),
            values: Mutex::default(),
            changes: changes.clone(),
        }
    }
    pub(super) fn evaluator(&self) -> Evaluator {
        Evaluator::with_keys(self.changes.snapshot.lock().clone())
    }
    pub(super) fn clear(&self) {
        let Some(previous) = self.values.lock().take() else {
            return;
        };
        let mut snapshot = self.changes.snapshot.lock();
        // A late exit from the old worker must not erase its replacement.
        if snapshot
            .0
            .get(&self.owner)
            .is_some_and(|current| Arc::ptr_eq(current, &previous))
        {
            Arc::make_mut(&mut snapshot.0).remove(&self.owner);
            drop(snapshot);
            self.changes.changed.send_replace(());
        }
    }
    fn set(&self, stop: &CancellationToken, key: String, raw: &str) -> bool {
        let plugin = self.owner.as_str();
        // Same single-segment suffix as Electron's assertPluginContextKey.
        let Some(suffix) = key.strip_prefix(plugin).and_then(|s| s.strip_prefix('.')) else {
            return false;
        };
        if key.len() > 256
            || suffix.is_empty()
            || raw.len() > 65536
            || !suffix.bytes().enumerate().all(|(i, b)| {
                b.is_ascii_alphanumeric() || b == b'_' || (i > 0 && matches!(b, b':' | b'-'))
            })
        {
            return false;
        }
        let Ok(value) = serde_json::from_str::<Json>(raw) else {
            return false;
        };
        let mut slot = self.values.lock();
        if stop.is_cancelled() {
            return false;
        }
        if slot.as_ref().and_then(|m| m.get(&key)) == Some(&value) {
            return true;
        }
        let mut next = slot.as_deref().cloned().unwrap_or_else(|| json!({}));
        next[&key] = value;
        if next.as_object().unwrap().len() > 256 || next.to_string().len() > 65536 {
            return false;
        }
        let next = Arc::new(next);
        Arc::make_mut(&mut self.changes.snapshot.lock().0).insert(self.owner.clone(), next.clone());
        *slot = Some(next);
        drop(slot);
        self.changes.changed.send_replace(());
        true
    }
}

impl Pool {
    pub(in crate::plugin_host) fn conditions(&self) -> Evaluator {
        Evaluator::with_keys(self.changes.snapshot.lock().clone())
    }
}

pub(super) fn install<'js>(
    cx: &Ctx<'js>,
    api: &Object<'js>,
    bridge: &Rc<rpc::Bridge<'js>>,
) -> Result<()> {
    let weak = Rc::downgrade(bridge);
    let write = Function::new(cx.clone(), move |key: String, raw: String| {
        weak.upgrade().is_some_and(|bridge| {
            let link = &bridge.link;
            link.keys.set(&link.stop, key, &raw)
        })
    })?;
    let build: Function = cx.eval(
        r#"(write => Object.freeze({
        async set(key,value) {
            if (typeof key !== 'string' || value === undefined || !write(key,JSON.stringify(value)))
                throw new TypeError('Invalid plugin context key or value');
        }
    }))"#,
    )?;
    api.set("contextKeys", build.call::<_, Object>((write,))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_keys_stay_within_the_host_and_late_cleanup_preserves_the_new_owner() {
        let host = Changes::default();
        let first = Keys::new(&host, "org.example.source");
        let observer = Keys::new(&host, "org.example.consumer");
        let separate = Keys::new(&Changes::default(), "org.example.consumer");
        let stop = CancellationToken::new();
        let key = "org.example.source.mode";
        let check = |worker: &Keys| {
            worker.evaluator().evaluate(
                &json!("org.example.source.mode == 'ready' && 'ssh' in org.example.consumer.types"),
                &json!({"org.example.source.mode":"fallback"}),
            )
        };
        for consumer in [&observer, &separate] {
            assert!(consumer.set(&stop, "org.example.consumer.types".into(), r#"["ssh"]"#));
            assert!(!consumer.set(&stop, key.into(), r#""ready""#));
        }
        assert!(first.set(&stop, key.into(), r#""ready""#));
        assert!(check(&observer));
        assert!(!check(&separate));
        let replacement = Keys::new(&host, "org.example.source");
        assert!(replacement.set(&stop, key.into(), r#""ready""#));
        first.clear();
        assert!(check(&observer));
        assert!(replacement.set(&stop, key.into(), r#""busy""#));
        assert!(!check(&observer));
        replacement.clear();
        assert!(!observer.evaluator().evaluate(&json!(key), &json!({})));
    }

    #[test]
    fn bounded_owned_keys_reject_other_names_and_drop_on_teardown() {
        let changes = Changes::default();
        let mut rx = changes.changed.subscribe();
        let keys = Keys::new(&changes, "org.example.test");
        let stop = CancellationToken::new();
        let set = |key: &str, s: &str| keys.set(&stop, key.into(), s);
        for name in [
            "other.plugin.flag",
            "netcatty.surface",
            "org.example.test.",
            "org.example.test.deep.flag",
            "org.example.test.-bad",
            "org.example.test.foo bar",
        ] {
            assert!(!set(name, "true"));
        }
        assert!(!rx.has_changed().unwrap());
        let key = "org.example.test.flag";
        assert!(set(key, "true"));
        assert!(rx.has_changed().unwrap());
        rx.borrow_and_update();
        assert!(set(key, "true"));
        assert!(!rx.has_changed().unwrap());
        assert!(keys.evaluator().evaluate(&json!(key), &json!({})));
        assert!(!set(key, &json!("x".repeat(65536)).to_string()));
        for i in 1..256 {
            assert!(set(&format!("org.example.test.flag{i}"), "1"));
        }
        assert!(!set("org.example.test.more", "2"));
        assert!(set(key, "false"));
        assert!(!keys.evaluator().evaluate(&json!(key), &json!({})));
        let snapshot = keys.values.lock().as_ref().map(Arc::downgrade).unwrap();
        stop.cancel();
        keys.clear();
        assert!(snapshot.upgrade().is_none());
        assert!(!set(key, "true"));
    }
}
