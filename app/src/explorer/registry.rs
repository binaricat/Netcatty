use super::menu::{Pair, Registry, Verb, ROOTS};
use windows_registry::{Key, CURRENT_USER, LOCAL_MACHINE};

pub(super) struct ExplorerRegistry;

fn optional<T>(result: windows_registry::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.code().0 as u32, 0x80070002 | 0x80070003) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn read_verb(hive: &Key, root: &str) -> Result<Option<Verb>, String> {
    let Some(key) = optional(hive.open(root))? else {
        return Ok(None);
    };
    Ok(Some(Verb {
        label: optional(key.get_string("MUIVerb"))?,
        icon: optional(key.get_string("Icon"))?,
        command: optional(key.open("command"))?
            .map(|k| optional(k.get_string("")))
            .transpose()?
            .flatten(),
        hidden: optional(key.get_type("ProgrammaticAccessOnly"))?.is_some(),
    }))
}

fn set(key: &Key, name: &str, value: Option<&str>) -> Result<(), String> {
    if let Some(value) = value {
        key.set_string(name, value).map_err(|e| e.to_string())
    } else {
        optional(key.remove_value(name)).map(|_| ())
    }
}

impl Registry for ExplorerRegistry {
    fn read(&self, machine: bool) -> Result<Pair, String> {
        let root = if machine { LOCAL_MACHINE } else { CURRENT_USER };
        Ok([read_verb(root, ROOTS[0])?, read_verb(root, ROOTS[1])?])
    }
    fn write_user(&mut self, old: &Pair, next: &Pair) -> Result<(), String> {
        for (i, root) in ROOTS.into_iter().enumerate() {
            if old[i] == next[i] {
                continue;
            }
            let Some(verb) = &next[i] else {
                optional(CURRENT_USER.remove_tree(root))?;
                continue;
            };
            let key = CURRENT_USER.create(root).map_err(|e| e.to_string())?;
            if verb.hidden {
                set(&key, "ProgrammaticAccessOnly", Some(""))?;
            }
            set(&key, "MUIVerb", verb.label.as_deref())?;
            set(&key, "Icon", verb.icon.as_deref())?;
            if let Some(command) = &verb.command {
                set(
                    &key.create("command").map_err(|e| e.to_string())?,
                    "",
                    Some(command),
                )?;
            } else if old[i].as_ref().is_some_and(|v| v.command.is_some()) {
                optional(key.remove_tree("command"))?;
            }
            if !verb.hidden {
                set(&key, "ProgrammaticAccessOnly", None)?;
            }
        }
        Ok(())
    }
}
