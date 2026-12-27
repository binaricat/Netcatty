//! Only consume directory reports from the manual setup exec channel.
//! Never send remote stdout to the terminal's general control parser.
use super::*;

fn setup_directory(mut data: &str) -> Option<String> {
    let mut last = None;
    while !data.is_empty() {
        let body = data.strip_prefix("\x1b]7;")?;
        let (uri, terminator) = body.split_at(body.find(['\x07', '\x1b'])?);
        data = terminator
            .strip_prefix('\x07')
            .or_else(|| terminator.strip_prefix("\x1b\\"))?;
        if uri.len() > 8192 || uri.contains(char::is_control) {
            return None;
        }
        let cwd = parse_osc7_cwd(uri)?;
        if cwd.contains(char::is_control) {
            return None;
        }
        last = Some(cwd);
    }
    last
}

impl TerminalSessionEntity {
    pub(crate) fn offers_osc7_setup(&self) -> bool {
        !self.is_network_device
            && crate::chrome::toolbar_item_available_for_host(
                crate::chrome::TerminalToolbarItem::ConfigureOsc7,
                &self.protocol,
                self.host_id.as_deref(),
            )
    }

    /// Accept an already extracted sequence of OSC 7 reports, atomically.
    pub fn apply_osc7_setup_output(&mut self, data: &str, cx: &mut Context<Self>) {
        if self.status != SessionStatus::Connected || !self.offers_osc7_setup() {
            return;
        }
        if let Some(cwd) = setup_directory(data) {
            self.observe_osc7_cwd(cwd, cx);
            cx.notify();
        }
    }

    pub(super) fn observe_osc7_cwd(&mut self, cwd: String, cx: &mut Context<Self>) {
        self.local_cwd_probe.report_revision = self.local_cwd_probe.report_revision.wrapping_add(1);
        self.local_cwd_probe.cancel();
        let listing = self.compose.directory_loading;
        self.apply_cwd_sample(Some(cwd), Some(local_cwd::CwdSource::Osc7));
        if self.compose.open {
            self.refresh_compose_context(listing, cx);
        }
    }
}
