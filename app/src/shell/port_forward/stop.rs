use super::*;

impl NetcattyShell {
    pub(super) fn finish_forward_stop(
        &mut self,
        id: String,
        expected: Option<u64>,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(&(generation, delete)) = self.stopping_forwards.get(&id) else {
            return;
        };
        if generation != expected {
            return;
        }
        self.stopping_forwards.remove(&id);
        let state = &mut self.vault_subpages.port_forwarding;
        state.pending_stop.remove(&id);
        cx.notify();

        // A stop on another row can finish while the confirmation is open.
        let owns_dialog = delete && state.delete_target.as_ref() == Some(&id);
        if owns_dialog {
            state.deleting = false;
            state.delete_target = None;
        }
        // The shared runtime can finish Stop and accept a restart before this window wakes.
        if state.live.get(&id).is_some_and(|live| Some(live.generation) != expected)
            || self.saved_forwards.read(cx).service.rule_state(&id)
                .is_some_and(|live| Some(live.generation) != expected)
        {
            return;
        }
        let editing = state.editing_id.as_ref() == Some(&id);
        let result = result.and_then(|()| {
            if !owns_dialog {
                return Ok(());
            }
            // Check the stored rules under the same write lock as agent edits.
            // Keep the draft and row intact until the delete has been published.
            let Some(vault) = self.vault_runtime.as_mut() else {
                return Err("Vault unavailable".to_owned());
            };
            let mut rules = vault.payload().port_forwarding_rules.clone();
            rules.retain(|rule| rule.id != id);
            vault.save_agent_forwards(rules).map_err(|err| err.to_string())
        });
        if let Err(failure) = result {
            if editing {
                state.form_error = Some(failure.clone());
            }
            toast_error(failure, None);
        } else if owns_dialog {
            if editing {
                UiInputRegistry::remove_prefix(self.input_owner, PF_FORM_PREFIX, cx);
            }
            state.apply(PortForwardAction::Delete(id));
        }
    }
}
