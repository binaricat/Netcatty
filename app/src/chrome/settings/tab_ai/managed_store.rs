use netcatty_domain::storage::SecretStore;
use std::{path::Path, sync::Arc};
#[cfg(any(test, feature = "ui-tests"))]
pub(super) fn open(root: &Path, namespace: &'static str) -> Arc<dyn SecretStore> {
    use netcatty_domain::storage::MemorySecretStore;
    static MOCK: std::sync::OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<(std::path::PathBuf, &'static str), Arc<MemorySecretStore>>,
        >,
    > = std::sync::OnceLock::new();
    MOCK.get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry((root.to_owned(), namespace))
        .or_default()
        .clone()
}
#[cfg(not(any(test, feature = "ui-tests")))]
pub(super) fn open(root: &Path, namespace: &'static str) -> Arc<dyn SecretStore> {
    use netcatty_domain::storage::{Device, ProfileSecrets};
    Arc::new(match Device::for_profile(root) {
        Some(device) => ProfileSecrets::new(device, namespace),
        None => ProfileSecrets::current(namespace),
    })
}
