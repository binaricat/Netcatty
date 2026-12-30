use netcatty_domain::storage::{FileVaultStore, VaultStore, import_official_netcatty_backup};
use serde_json::json;

struct VaultFixture(FileVaultStore);

impl VaultFixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("netcatty-serial-vault-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        Self(FileVaultStore::with_dir(root))
    }
}

impl Drop for VaultFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.root_dir());
    }
}

#[test]
fn official_serial_ports_preserve_baud_rates_when_the_vault_is_reopened() {
    let fixture = VaultFixture::new();
    let store = &fixture.0;
    let source = json!({
        "schemaVersion": 1,
        "payload": {"hosts": [
            {"id":"ssh","label":"SSH","hostname":"localhost","protocol":"ssh","port":2222},
            {"id":"rich","label":"Rich","hostname":"/dev/b","protocol":"serial","port":115200,
             "serialConfig":{"path":"/dev/b","baudRate":230400,"parity":"even","byteOrientedBackspace":true}},
            {"id":"legacy","label":"Legacy","hostname":"/dev/c","protocol":"serial","port":115200},
            {"id":"slow","label":"Slow","hostname":"/dev/d","protocol":"serial","port":9600,
             "serialConfig":null}
        ]}
    });
    std::fs::write(store.vault_file_path(), source.to_string()).unwrap();

    let snapshot = store.load_snapshot().unwrap();
    let hosts = &snapshot.payload.hosts;
    for backup in [&source, &source["payload"]] {
        assert_eq!(
            &import_official_netcatty_backup(&backup.to_string(), None).unwrap().hosts,
            hosts
        );
    }
    assert_eq!(hosts[0].port, Some(2222));
    assert!(hosts[0].serial_config.is_none());
    assert_eq!(hosts[1].port, None);
    let explicit = hosts[1].serial_config.as_ref().unwrap();
    assert_eq!(explicit.baud_rate, 230400);
    assert_eq!(explicit.byte_oriented_backspace, Some(true));
    assert_eq!(hosts[2].port, None);
    let legacy = hosts[2].serial_config.as_ref().unwrap();
    assert_eq!((&*legacy.path, legacy.baud_rate), ("/dev/c", 115200));
    assert_eq!(hosts[3].port, Some(9600));
    assert_eq!(hosts[3].serial_config.as_ref().unwrap().baud_rate, 9600);

    store.save_snapshot(&snapshot).unwrap();
    assert_eq!(&store.load_snapshot().unwrap().payload.hosts, hosts);
}

#[test]
fn an_out_of_range_network_port_round_trips_but_cannot_connect() {
    let fixture = VaultFixture::new();
    let store = &fixture.0;
    std::fs::write(store.vault_file_path(), json!({
        "schemaVersion": 1,
        "payload": {"hosts": [
            {"id":"ssh","label":"SSH","hostname":"localhost","protocol":"ssh","port":65536}
        ]}
    }).to_string()).unwrap();
    let snapshot = store.load_snapshot().unwrap();
    assert!(snapshot.payload.hosts[0].desktop_execution_error().is_some());
    store.save_snapshot(&snapshot).unwrap();
    let reopened = store.load_snapshot().unwrap();
    assert!(reopened.payload.hosts[0].desktop_execution_error().is_some());
    assert_eq!(serde_json::to_value(reopened.payload).unwrap()["hosts"][0]["port"], 65536);
}
