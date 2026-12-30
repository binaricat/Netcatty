use super::*;
use std::sync::Arc;

mod interruption;
fn fixture() -> Value {
    json!({
        "hosts":[{"id":"j","hostname":"jump.invalid","label":"Jump","password":"marker-j"},
            {"id":"h","hostname":"target.invalid","label":"Target","hostChain":{"hostIds":["j"]},"identityId":"i","proxyProfileId":"p"}],
        "keys":[{"id":"k","type":"ED25519","label":"test","privateKey":"marker-k","passphrase":"marker-pass","created":1,"category":"key","source":"imported"}],
        "identities":[{"id":"i","username":"demo","label":"id","authMethod":"key","keyId":"k","password":"marker-i","created":1}],
        "proxyProfiles":[{"id":"p","label":"proxy","createdAt":1,"config":{"type":"socks5","host":"proxy.invalid","port":1080,"password":"marker-p"}}],
        "groupConfigs":[],"customGroups":[],"portForwardingRules":[],"syncedAt":1
    })
}

fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(tree(&path));
            entries.insert(path, None);
        } else {
            entries.insert(path.clone(), Some(fs::read(path).unwrap()));
        }
    }
    entries
}
