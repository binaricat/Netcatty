use super::*;

// ============================================================================
// Retained Plugin View Instance Cache (max 16 per window, 5-min idle TTL)
// ============================================================================

#[derive(Debug, Clone)]
pub struct RetainedPluginViewEntry {
    pub instance_id: String,
    pub plugin_id: String,
    pub plugin_version: String,
    pub view_id: String,
    pub state_scope: PluginViewStateScope,
    pub visible: bool,
    pub last_active_at: Instant,
}

#[derive(Debug, Default)]
pub struct RetainedPluginViewCache {
    entries: HashMap<String, RetainedPluginViewEntry>,
    state_kv: HashMap<(String, String, PluginViewStateScope), serde_json::Value>,
}

impl RetainedPluginViewCache {
    pub fn activate(
        &mut self,
        instance_id: String,
        plugin_id: String,
        plugin_version: String,
        view_id: String,
        state_scope: PluginViewStateScope,
        params: Option<&serde_json::Value>,
        now: Instant,
    ) -> Result<bool, SurfaceValidationError> {
        if let Some(p) = params {
            let bytes = serde_json::to_vec(p).map(|v| v.len()).unwrap_or(0);
            if bytes > PLUGIN_UI_MAX_ACTIVATE_PARAMS_BYTES {
                return Err(SurfaceValidationError::ActivateParamsTooLarge(bytes));
            }
        }
        self.evict_expired(now);
        if let Some(existing) = self.entries.get_mut(&instance_id) {
            existing.visible = true;
            existing.last_active_at = now;
            return Ok(true); // reused retained instance without remount
        }
        // Evict oldest hidden instance if at 16-instance ceiling
        if self.entries.len() >= PLUGIN_UI_MAX_RETAINED_INSTANCES {
            if let Some(evict_id) = self
                .entries
                .values()
                .filter(|e| !e.visible)
                .min_by_key(|e| e.last_active_at)
                .map(|e| e.instance_id.clone())
                .or_else(|| {
                    self.entries
                        .values()
                        .min_by_key(|e| e.last_active_at)
                        .map(|e| e.instance_id.clone())
                })
            {
                self.entries.remove(&evict_id);
            }
        }
        self.entries.insert(
            instance_id.clone(),
            RetainedPluginViewEntry {
                instance_id,
                plugin_id,
                plugin_version,
                view_id,
                state_scope,
                visible: true,
                last_active_at: now,
            },
        );
        Ok(false)
    }

    pub fn hide(&mut self, instance_id: &str, now: Instant) {
        if let Some(entry) = self.entries.get_mut(instance_id) {
            entry.visible = false;
            entry.last_active_at = now;
        }
    }

    pub fn evict_expired(&mut self, now: Instant) -> usize {
        let ttl = Duration::from_secs(PLUGIN_UI_IDLE_TTL_SECS);
        let before = self.entries.len();
        self.entries
            .retain(|_, e| e.visible || now.saturating_duration_since(e.last_active_at) < ttl);
        before - self.entries.len()
    }

    /// Dispose all instances belonging to a plugin on disable/uninstall/crash (`rdplug-106`).
    pub fn dispose_plugin(&mut self, plugin_id: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, e| e.plugin_id != plugin_id);
        before - self.entries.len()
    }

    pub fn get_state(
        &self,
        plugin_id: &str,
        view_id: &str,
        scope: PluginViewStateScope,
    ) -> Option<&serde_json::Value> {
        self.state_kv
            .get(&(plugin_id.to_string(), view_id.to_string(), scope))
    }

    pub fn set_state(
        &mut self,
        plugin_id: &str,
        view_id: &str,
        scope: PluginViewStateScope,
        value: serde_json::Value,
    ) {
        self.state_kv
            .insert((plugin_id.to_string(), view_id.to_string(), scope), value);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[::core::prelude::v1::test]
fn retained_instance_preserves_plugin_identity_and_scope() {
    let mut cache = RetainedPluginViewCache::default();
    cache.activate(
        "instance".into(), "author.plugin".into(), "1.0.0".into(), "view".into(),
        PluginViewStateScope::Window, None, Instant::now(),
    ).unwrap();
    let entry = &cache.entries["instance"];
    assert_eq!(entry.plugin_id, "author.plugin");
    assert_eq!(entry.plugin_version, "1.0.0");
    assert_eq!(entry.view_id, "view");
    assert_eq!(entry.state_scope, PluginViewStateScope::Window);
}
