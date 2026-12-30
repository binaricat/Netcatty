use super::*;

impl NetcattyShell {
    pub(super) fn prepare_quick_identity_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .vault_runtime
            .as_ref()
            .is_some_and(|vault| !vault.payload().identities.is_empty())
        {
            return;
        }
        let placeholder = crate::chrome::i18n::Messages::current(cx)
            .text("quickConnect.identity.placeholder")
            .to_owned();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        // The subscription lives with this wizard input. It is never shared with the
        // username field, whose Enter handler would otherwise launch a connection.
        cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| {
            let state = &mut this.quick_connect;
            if !state.open
                || state.step != QuickConnectStep::Protocol
                || state.identity_search.as_ref() != Some(field)
                || !matches!(event, InputEvent::Change)
            {
                return;
            }
            let value = field.read(cx).value();
            // Ignore programmatic label restore on selection, Escape and outside click.
            if value.as_ref() == state.identity_text {
                return;
            }
            state.identity_text = value.to_string();
            state.identity_searching = true;
            state.identity_dropdown_open = true;
            state.identity_active = -1;
            cx.notify();
        })
        .detach();
        self.quick_connect.identity_search = Some(field);
    }

    pub(crate) fn restore_quick_identity_label(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.quick_connect;
        state.identity_dropdown_open = false;
        state.identity_active = -1;
        state.identity_searching = false;
        let Some(field) = &state.identity_search else {
            return;
        };
        let selected = state.selected_identity_id.as_ref().and_then(|id| {
            self.vault_runtime
                .as_ref()?
                .payload()
                .identities
                .iter()
                .find(|i| &i.id == id)
        });
        let label = selected.map_or("", |i| i.label.as_str());
        state.identity_text = label.to_owned();
        if field.read(cx).value().as_ref() != label {
            field.update(cx, |field, cx| {
                field.set_value(label.to_owned(), window, cx)
            });
        }
    }
}
