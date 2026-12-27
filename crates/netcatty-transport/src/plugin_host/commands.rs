//! The same verified package supplies menus, keyboard bindings and execution.
//! A menu title, an item index, or a shortcut alone is never execution authority.
use super::{context_keys::Evaluator, package::invalid, *};

#[derive(Default)]
pub struct HostContributions {
    pub menus: HostMenus,
    pub views: Vec<HostViewContribution>,
    pub palette: Vec<HostViewContribution>,
    pub commands: Vec<HostCommandContribution>,
    pub bindings: Vec<HostCommandBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommandContribution {
    pub plugin_id: String,
    pub plugin_name: String,
    pub version: String,
    pub command_id: String,
    pub title: String,
    pub category: String,
    pub icon: String,
    pub menu_id: String,
    pub group: String,
    pub location: String,
    pub checked: Option<bool>,
    order: u64,
    images: [Option<Arc<[u8]>>; 2],
    pub shortcut: String,
    pub alt: String,
    pub enabled: bool,
    digest: String,
    index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommandBinding {
    pub command: HostCommandContribution,
    pub key: String,
    pub canonical_key: String,
    pub args: Option<Value>,
    keys: crate::plugin_host::context_keys::Snapshot,
    when: Value,
    enablement: Value,
}

impl HostCommandBinding {
    pub fn enabled_for(&self, context: &Value) -> bool {
        let mut eval = Evaluator::with_keys(self.keys.clone());
        self.command.enabled
            && eval.evaluate(&self.when, context)
            && eval.evaluate(&self.enablement, context)
    }
}

pub enum CommandSelection {
    Menu(HostCommandContribution, bool, Value),
    Shortcut(HostCommandBinding, Value),
}

fn entries<'a>(items: &'a Value, key: &str) -> &'a [Value] {
    items[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(super) fn check_declarations(items: &Value, owner: &str) -> Result<(), TransportError> {
    let mut ids = HashSet::new();
    for cmd in entries(items, "commands") {
        let id = cmd["id"].as_str().unwrap_or_default();
        if !placement::owned(owner, id) || !ids.insert(id) {
            return Err(invalid("Invalid or duplicate plugin command ID"));
        }
    }
    for row in entries(items, "menus")
        .iter()
        .chain(entries(items, "keybindings"))
    {
        if !row["command"].as_str().is_some_and(|id| ids.contains(id))
            || row["alt"].as_str().is_some_and(|id| !ids.contains(id))
        {
            return Err(invalid("Plugin command not declared by its owner"));
        }
    }
    Ok(())
}

pub(super) fn validate_invocation(
    eval: &mut Evaluator,
    manifest: &Value,
    plugin: &str,
    id: &str,
    context: &Value,
) -> Result<bool, TransportError> {
    if manifest["id"] != plugin || !placement::owned(plugin, id) {
        return Err(invalid("Invalid command owner"));
    }
    let command = entries(&manifest["contributes"], "commands")
        .iter()
        .find(|c| c["id"] == id)
        .ok_or_else(|| invalid("Undeclared plugin command"))?;
    if !eval.evaluate(&command["enablement"], context) {
        return Err(invalid("Disabled plugin command"));
    }
    let interactive = command["interactive"] == true;
    if interactive && !interactive_declared(manifest) {
        return Err(invalid("Missing interactive command feature"));
    }
    Ok(interactive)
}

pub(super) fn interactive_declared(manifest: &Value) -> bool {
    entries(&manifest["features"], "required")
        .iter()
        .any(|f| f == "commands.interactive")
}

fn shortcut(item: &Value) -> &str {
    let platform = if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    item[platform]
        .as_str()
        .or_else(|| item["key"].as_str())
        .unwrap_or_default()
}

mod menus;
pub use menus::HostMenus;

impl HostCommandContribution {
    pub fn order(&self) -> f64 {
        f64::from_bits(self.order)
    }

    pub fn compare_menu(&self, other: &Self) -> std::cmp::Ordering {
        self.group
            .cmp(&other.group)
            .then_with(|| self.order().total_cmp(&other.order()))
            .then_with(|| self.menu_id.cmp(&other.menu_id))
    }

    pub fn icon_png(&self, dark: bool) -> Option<&[u8]> {
        self.images[usize::from(dark)]
            .as_deref()
            .or(self.images[0].as_deref())
    }
}

impl DefaultPluginHostService {
    /// Reserve before submitting work. Holding down a key must not queue an
    /// unbounded number of blocking tasks or carry a click through a lock.
    pub fn prepare_plugin_command(
        self: &Arc<Self>,
        selection: CommandSelection,
    ) -> Result<impl FnOnce() -> Result<Value, TransportError> + Send + 'static, TransportError>
    {
        let ticket = *self.generation.read();
        if ticket.1 {
            return Err(TransportError::Cancelled);
        }
        let permit = self
            .command_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| invalid("Too many pending plugin commands"))?;
        let service = Arc::clone(self);
        Ok(move || {
            let _permit = permit;
            service.execute_plugin_command(selection, ticket)
        })
    }

    /// Run on a background thread. Never wait on the guest while holding the
    /// lifecycle lock: the guest can request a host operation or be disabled.
    fn execute_plugin_command(
        &self,
        selection: CommandSelection,
        ticket: (u64, bool),
    ) -> Result<Value, TransportError> {
        if *self.generation.read() != ticket {
            return Err(TransportError::Cancelled);
        }
        let item = match &selection {
            CommandSelection::Menu(item, _, _) => item,
            CommandSelection::Shortcut(binding, _) => &binding.command,
        };
        let owner = &item.plugin_id;
        if !item.enabled
            || !store::Store::open(&self.plugins_root)?.active_generation(
                owner,
                &item.version,
                &item.digest,
            )?
        {
            return Err(TransportError::Cancelled);
        }
        let root = self.runtime_root(owner)?;
        if root.file_name().and_then(|x| x.to_str()) != Some(item.digest.as_str()) {
            return Err(TransportError::Cancelled);
        }
        let manifest: Value = serde_json::from_slice(&package::read_bounded(
            &root.join("netcatty.plugin.json"),
            1 << 20,
        )?)
        .map_err(invalid)?;
        package::check_view_api(&manifest)?;
        host_view_entry(&root, &manifest)?;
        let mut eval = self.workers.conditions();
        let (id, args, context) = match &selection {
            CommandSelection::Menu(_, alternate, context) => {
                if !menus::valid_context(context) || context["netcatty.surface"] != item.location {
                    return Err(invalid("Menu context unavailable"));
                }
                let menu = &manifest["contributes"]["menus"][item.index];
                if menu["location"] != item.location
                    || menu["command"] != item.command_id
                    || !eval.evaluate(&menu["when"], context)
                    || !eval.evaluate(&menu["enablement"], context)
                {
                    return Err(invalid("Menu item unavailable"));
                }
                validate_invocation(&mut eval, &manifest, owner, &item.command_id, context)?;
                let id = if *alternate {
                    menu["alt"].as_str().unwrap_or(&item.command_id)
                } else {
                    &item.command_id
                };
                let args =
                    (item.location == "host/context").then(|| json!({"hostId":context["host.id"]}));
                (id.to_owned(), args, context.clone())
            }
            CommandSelection::Shortcut(binding, context) => {
                let b = &manifest["contributes"]["keybindings"][item.index];
                if context["netcatty.surface"] != "keybinding"
                    || b["command"] != item.command_id
                    || shortcut(b) != binding.key
                    || !eval.evaluate(&b["when"], context)
                {
                    return Err(invalid("Keyboard shortcut unavailable"));
                }
                (
                    item.command_id.clone(),
                    b.get("args").cloned(),
                    context.clone(),
                )
            }
        };
        validate_invocation(&mut eval, &manifest, owner, &id, &context)?;
        let source = if item.location == "application" {
            "application-menu"
        } else {
            "renderer"
        };
        let invocation = json!({"source":source,"context":context});
        let pending = {
            let current = self.generation.read();
            if *current != ticket {
                return Err(TransportError::Cancelled);
            }
            self.workers
                .start_command(owner, root, manifest, &id, args, invocation)?
        };
        pending.wait()
    }
}

#[cfg(test)]
mod tests;
