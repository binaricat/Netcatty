//! One set of menu declarations for the palette, application, hosts and
//! terminal. Inputs are host metadata, never terminal contents or credentials.
use super::*;

pub(super) fn valid_context(context: &Value) -> bool {
    let Some(fields) = context.as_object() else {
        return false;
    };
    let text = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 1024);
    match context["netcatty.surface"].as_str().unwrap_or_default() {
        "commandPalette" | "application" => fields.len() == 1,
        "host/context" => {
            fields.len() == 3 && text(&context["host.id"]) && text(&context["host.protocol"])
        }
        "terminal/context" | "terminal/toolbar" | "statusBar" => {
            fields.iter().all(|(key, value)| match key.as_str() {
                "netcatty.surface" | "host.id" | "host.protocol" | "workspace.id"
                | "terminal.sessionId" | "terminal.status" => text(value),
                "terminal.hasSelection" | "terminal.alternateScreen" | "terminal.reconnectable" => {
                    value.is_boolean()
                }
                _ => false,
            })
        }
        _ => false,
    }
}

#[derive(Default)]
pub struct HostMenus(Vec<PackageMenus>);

struct PackageMenus {
    keys: crate::plugin_host::context_keys::Snapshot,
    items: Vec<Menu>,
    shortcuts: Vec<(String, String, Value)>,
}

struct Menu {
    base: HostCommandContribution,
    when: Value,
    command_enabled: Arc<Value>,
    enabled: Value,
    checked: Value,
    show_shortcut: bool,
}

impl HostMenus {
    pub fn remove(&mut self, plugin: &str) {
        self.0
            .retain(|p| p.items.first().is_some_and(|m| m.base.plugin_id != plugin));
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has_terminal_menus(&self) -> bool {
        self.0.iter().any(|package| {
            package.items.iter().any(|menu| {
                matches!(
                    menu.base.location.as_str(),
                    "terminal/context" | "terminal/toolbar" | "statusBar"
                )
            })
        })
    }

    pub fn resolve(&self, context: &Value) -> Vec<HostCommandContribution> {
        if !valid_context(context) {
            return Vec::new();
        }
        let surface = context["netcatty.surface"].as_str().unwrap();
        let mut result = Vec::new();
        let mut eval = Evaluator::default();
        for package in &self.0 {
            eval.1 = package.keys.clone();
            let start = result.len();
            let mut hints = HashMap::new();
            for menu in &package.items {
                if menu.base.location != surface || !eval.evaluate(&menu.when, context) {
                    continue;
                }
                let mut item = menu.base.clone();
                let available = eval.evaluate(&menu.command_enabled, context);
                item.enabled = available && eval.evaluate(&menu.enabled, context);
                item.checked =
                    (!menu.checked.is_null()).then(|| eval.evaluate(&menu.checked, context));
                if menu.show_shortcut && available {
                    let id = menu.base.command_id.as_str();
                    let shortcut = hints.entry(id).or_insert_with(|| {
                        package
                            .shortcuts
                            .iter()
                            .find(|(cmd, _, when)| cmd == id && eval.evaluate(when, context))
                            .map(|(_, key, _)| key.as_str())
                            .unwrap_or_default()
                    });
                    item.shortcut = (*shortcut).to_owned();
                }
                result.push(item);
            }
            if surface == "commandPalette" {
                result[start..].sort_by(HostCommandContribution::compare_menu);
            }
        }
        match surface {
            "commandPalette" => (),
            "application" => result.sort_by(|a, b| a.order().total_cmp(&b.order())),
            _ => result.sort_by(HostCommandContribution::compare_menu),
        }
        result
    }
}

impl HostContributions {
    pub(in crate::plugin_host) fn append_commands(
        &mut self,
        items: &Value,
        summary: &PluginManifestSummary,
        digest: &str,
        plugin_name: &str,
        locale: &str,
        eval: &Evaluator,
        images: &thumbnails::MenuImages,
    ) {
        let owner = &summary.id;
        if entries(items, "commands").is_empty() || check_declarations(items, owner).is_err() {
            return;
        }
        let commands: HashMap<_, _> = entries(items, "commands")
            .iter()
            .filter_map(|cmd| {
                Some((
                    cmd["id"].as_str()?,
                    (cmd, Arc::new(cmd["enablement"].clone())),
                ))
            })
            .collect();
        let contribution = |index: usize, c: &Value| HostCommandContribution {
            plugin_id: owner.clone(),
            plugin_name: plugin_name.into(),
            version: summary.version.clone(),
            command_id: c["id"].as_str().unwrap_or_default().into(),
            title: label(&c["title"], locale).unwrap_or_default().into(),
            category: label(&c["category"], locale).unwrap_or_default().into(),
            icon: c["icon"]["name"].as_str().unwrap_or_default().into(),
            enabled: true,
            menu_id: String::new(),
            shortcut: String::new(),
            alt: String::new(),
            digest: digest.into(),
            index,
            group: String::new(),
            order: 0,
            location: String::new(),
            checked: None,
            images: Default::default(),
        };
        let mut package = PackageMenus {
            keys: eval.1.clone(),
            items: Vec::new(),
            shortcuts: Vec::new(),
        };
        for (index, b) in entries(items, "keybindings").iter().enumerate() {
            let id = b["command"].as_str().unwrap_or_default();
            let Some((c, _)) = commands.get(id) else {
                continue;
            };
            package
                .shortcuts
                .push((id.to_owned(), shortcut(b).to_owned(), b["when"].clone()));
            self.bindings.push(HostCommandBinding {
                command: contribution(index, c),
                key: shortcut(b).into(),
                canonical_key: netcatty_domain::plugin_shortcut::normalize_declaration(shortcut(b))
                    .unwrap_or_default(),
                args: b.get("args").cloned(),
                keys: eval.1.clone(),
                when: b["when"].clone(),
                enablement: c["enablement"].clone(),
            });
        }
        for (index, m) in entries(items, "menus").iter().enumerate() {
            let id = m["command"].as_str().unwrap_or_default();
            let Some((c, enabled)) = commands.get(id) else {
                continue;
            };
            let mut base = contribution(index, c);
            base.menu_id = format!("{owner}:menu:{index}");
            base.location = m["location"].as_str().unwrap_or_default().to_owned();
            base.group = m["group"].as_str().unwrap_or_default().to_owned();
            base.order = m["order"].as_f64().unwrap_or_default().to_bits();
            if let Some(title) = label(&m["title"], locale) {
                base.title = title.into();
            }
            let icon = m.get("icon").unwrap_or(&c["icon"]);
            base.icon = icon["name"].as_str().unwrap_or_default().into();
            base.images = images.get(owner, icon);
            base.alt = m["alt"].as_str().unwrap_or_default().into();
            package.items.push(Menu {
                base,
                when: m["when"].clone(),
                command_enabled: enabled.clone(),
                enabled: m["enablement"].clone(),
                checked: m["checked"].clone(),
                show_shortcut: m["showKeybinding"] != false,
            });
        }
        if !package.items.is_empty() {
            self.menus.0.push(package);
        }
    }
}
