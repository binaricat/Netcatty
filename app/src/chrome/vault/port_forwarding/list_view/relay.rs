use super::*;

/// Keep only the public endpoint fields used by RuleCard's summary tooltip.
#[derive(Clone)]
pub(super) struct Relay {
    label: String,
    address: String,
}

impl From<&HostEntry> for Relay {
    fn from(host: &HostEntry) -> Self {
        Self {
            label: host.label.clone(),
            address: format!("{}@{}:{}", host.username, host.hostname, host.port),
        }
    }
}

pub(super) struct RelayTooltip {
    pub host: Option<Rc<Relay>>,
    pub kind: ForwardRuleType,
    pub tokens: UiTokens,
}

impl Render for RelayTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let description = match self.kind {
            ForwardRuleType::Local => "pf.tooltip.localDesc",
            ForwardRuleType::Remote => "pf.tooltip.remoteDesc",
            ForwardRuleType::Dynamic => "pf.tooltip.dynamicDesc",
        };
        let t = self.tokens;
        let details = match &self.host {
            Some(host) => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("pf.tooltip.relayHost")),
                )
                .child(format!(
                    "{}: {}",
                    messages.text("pf.tooltip.hostLabel"),
                    host.label
                ))
                .child(
                    div()
                        .debug_selector(|| "pf-relay-address".into())
                        .child(format!(
                            "{}: {}",
                            messages.text("pf.tooltip.hostAddress"),
                            host.address
                        )),
                ),
            None => div()
                .debug_selector(|| "pf-relay-missing".into())
                .child(messages.text("pf.tooltip.noHost")),
        };
        div()
            .debug_selector(|| "pf-relay-tooltip".into())
            .whitespace_normal()
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(320.)))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(RADIUS_MD))
            .bg(t.primary)
            .text_color(t.primary_foreground)
            .text_size(px(12.))
            .line_height(px(16.))
            .child(details)
            .child(
                div()
                    .debug_selector(|| "pf-relay-description".into())
                    .mt(px(4.))
                    .border_t_1()
                    .border_color(t.border.alpha(0.4))
                    .pt(px(4.))
                    .child(messages.text(description)),
            )
    }
}
