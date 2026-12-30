use super::*;
use crate::chrome::vault::proxies::{ProxiesState, PROXIES_FORM_PREFIX};

fn default_id(page: &ProxiesState) -> Option<&str> {
    page.profiles
        .iter()
        .find(|p| p.is_global_default)
        .map(|p| p.id.as_str())
}

impl NetcattyShell {
    /// Keep the current list and draft until the vault and staged credentials commit.
    pub(super) fn commit_proxy_action(
        &mut self,
        action: &ProxyAction,
        cx: &mut Context<Self>,
    ) -> bool {
        use ProxyAction::*;
        if !matches!(
            action,
            SaveDraftWith { .. }
                | SetGlobalDefault(_)
                | Duplicate { .. }
                | Move { .. }
                | ConfirmPendingDelete
                | Delete(_)
        ) {
            return false;
        }
        let page = &mut self.vault_subpages.proxies;
        let mut next = page.clone();
        next.apply(action.clone());
        let saving = matches!(action, SaveDraftWith { .. });
        if saving {
            page.validation_error = next.validation_error;
            if let Some(error) = next.validation_error {
                toast_error(
                    error.localized(crate::chrome::i18n::Messages::current(cx)),
                    None,
                );
                cx.notify();
                return true;
            }
        }
        if matches!(action, Move { .. }) && !next.manual_order {
            return true;
        }
        let duplicate = match action {
            Duplicate { id, .. } if next.profiles.len() > page.profiles.len() => next
                .profiles
                .last()
                .map(|copy| (id.as_str(), copy.id.as_str())),
            Duplicate { .. } => return true,
            _ => None,
        };
        if let Some(vault) = self.vault_runtime.as_mut() {
            if let Err(error) = vault.sync_proxy_page(&next, duplicate) {
                page.context_menu = None;
                toast_error(error.to_string(), None);
                cx.notify();
                return true;
            }
            // Normalize order only when a drag actually happened. A duplicate can
            // share its source's order and must sort the same before and after reopen.
            next.manual_order = false;
            if saving || duplicate.is_some() {
                let order: std::collections::HashMap<_, _> = vault
                    .payload()
                    .proxy_profiles
                    .iter()
                    .map(|p| (p.id.as_str(), p.order))
                    .collect();
                next.profiles.sort_by(|a, b| {
                    order
                        .get(a.id.as_str())
                        .cmp(&order.get(b.id.as_str()))
                        .then_with(|| a.name.cmp(&b.name))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }
        }
        if default_id(page) != default_id(&next) {
            if let Some(settings) = self.settings_runtime.as_mut() {
                if let Err(error) = settings.update_settings(|s| {
                    s.default_proxy_profile_id = default_id(&next).map(str::to_owned);
                }) {
                    toast_error(error.to_string(), None);
                }
                self.last_settings_mtime = settings.settings_modified();
            }
        }
        if saving || (page.aside_open && !next.aside_open) {
            UiInputRegistry::remove_prefix(self.input_owner, PROXIES_FORM_PREFIX, cx);
        }
        *page = next;
        self.notify_proxy_choices(cx);
        cx.notify();
        true
    }
}
