use super::*;

// ============================================================================
// Optimistic Local-Input Buffering & `settled` Reconciliation (`rdplug-118`)
// ============================================================================

#[derive(Debug, Default)]
pub struct LocalInputBuffer {
    pending_text: HashMap<String, (String, u64)>,
    pending_checked: HashMap<String, (bool, u64)>,
}

impl LocalInputBuffer {
    /// Record a local user edit while awaiting ordered plugin acknowledgement (`settled = false`).
    pub fn record_local_input(&mut self, node_id: &str, value: String, event_seq: u64) {
        self.pending_text
            .insert(node_id.to_string(), (value, event_seq));
    }

    pub fn record_local_checked(&mut self, node_id: &str, checked: bool, event_seq: u64) {
        self.pending_checked
            .insert(node_id.to_string(), (checked, event_seq));
    }

    /// Reconcile an incoming remote value against local optimistic state:
    /// while `ack_seq < local_seq` (`settled == false`), keep local value so plugin
    /// round-trips never clobber user typing! Once `ack_seq >= local_seq`, settle cleanly.
    pub fn reconcile_text<'a>(
        &'a mut self,
        node_id: &str,
        remote_value: &'a str,
        ack_seq: u64,
    ) -> String {
        if let Some((local_val, local_seq)) = self.pending_text.get(node_id).cloned() {
            if ack_seq < local_seq {
                return local_val;
            }
            self.pending_text.remove(node_id);
        }
        remote_value.to_string()
    }

    pub fn reconcile_checked(&mut self, node_id: &str, remote_checked: bool, ack_seq: u64) -> bool {
        if let Some((local_checked, local_seq)) = self.pending_checked.get(node_id).copied() {
            if ack_seq < local_seq {
                return local_checked;
            }
            self.pending_checked.remove(node_id);
        }
        remote_checked
    }

    pub fn on_node_unmounted(&mut self, node_id: &str) {
        self.pending_text.remove(node_id);
        self.pending_checked.remove(node_id);
    }
}
