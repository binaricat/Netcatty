// Test-only bridge for the isolated native Monitor picker example.
use super::*;

impl NetcattyShell {
    pub(crate) fn seed_picker_window(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let host = |i: usize, label: &str, protocol| HostEntry {
            id: format!("mock-{i}"),
            label: label.into(),
            hostname: format!("host{i}.invalid"),
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: i,
            notes: Some("Private note".into()),
            avatar: None,
            username: "demo".into(),
            port: 22,
            distro: "linux".into(),
            protocol,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: 0,
        };
        self.ungrouped_hosts = vec![
            host(0, "Only private", HostProtocol::Ssh),
            host(1, "East one", HostProtocol::Ssh),
            host(2, "East two", HostProtocol::Ssh),
            host(3, "A local", HostProtocol::Local),
            host(4, "A serial", HostProtocol::Serial),
        ];
        for h in &mut self.ungrouped_hosts[1..=2] {
            h.tags.push("east".into());
        }
        self.groups = vec![HostGroup {
            name: "Large".into(),
            path: "Large".into(),
            default_expanded: false,
            hosts: (5..55)
                .map(|i| {
                    let mut h = host(i, &format!("Z {i}"), HostProtocol::Ssh);
                    h.group = Some("Large".into());
                    h
                })
                .collect(),
        }];
        self.open_plugin_vault(w, cx);
    }

    pub(crate) fn open_plugin_vault(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(VAULT_TAB_ID.into(), w, cx);
        cx.notify();
    }

    pub(crate) fn active_picker_key(&self, cx: &App) -> Option<String> {
        self.plugin_prompts.front().map(|p| p.picker_input_key(cx))
    }
}
