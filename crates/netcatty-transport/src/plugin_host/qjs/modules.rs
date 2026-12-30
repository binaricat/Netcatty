//! Load only JavaScript sources inside the activated package, on demand.
use super::super::package::read_bounded;
use super::timing::{nested, Activity};
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    Ctx, Error, Module, Result,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct Package(pub PathBuf);

impl Package {
    fn checked(&self, name: &Path) -> Option<PathBuf> {
        let file = self.0.join(name).canonicalize().ok()?;
        if !file.starts_with(&self.0)
            || !file.is_file()
            || !matches!(file.extension()?.to_str()?, "js" | "mjs")
        {
            return None;
        }
        Some(file)
    }
    pub fn source(&self, name: &str) -> Result<Vec<u8>> {
        nested(Activity::Module, || {
            let invalid = || Error::new_loading(name);
            let path = self.checked(Path::new(name)).ok_or_else(invalid)?;
            read_bounded(&path, 16 << 20).map_err(|_| invalid())
        })
    }
}

impl Resolver for Package {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        if name == "@netcatty/plugin-sdk" {
            return Ok(name.into());
        }
        let invalid = || Error::new_resolving(base, name);
        if !(name.starts_with("./") || name.starts_with("../"))
            || name.contains(['\\', ':', '%', '?', '#', '\0'])
        {
            return Err(invalid());
        }
        let relative = Path::new(base).parent().ok_or_else(invalid)?.join(name);
        let file = nested(Activity::Module, || self.checked(&relative)).ok_or_else(invalid)?;
        Ok(file
            .strip_prefix(&self.0)
            .map_err(|_| invalid())?
            .to_str()
            .ok_or_else(invalid)?
            .replace('\\', "/"))
    }
}
impl Loader for Package {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js>> {
        if name == "@netcatty/plugin-sdk" {
            // The SDK's definePlugin is an identity helper. React is bundled by the plugin.
            return Module::declare(
                ctx.clone(),
                name,
                "export const definePlugin = plugin => plugin;",
            );
        }
        Module::declare(ctx.clone(), name, self.source(name)?)
    }
}
