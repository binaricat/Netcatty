use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::{BuiltInHostProtocol, HostChainConfig, HostProtocol as Stored};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[::core::prelude::v1::test]
fn desktop_jump_proxy_reaches_first_ssh_hop_without_bypassing_route() {
    let listen = || {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    };
    let traps = [listen(), listen(), listen(), listen()];
    let [direct, target, first, last] = traps.each_ref().map(|l| l.local_addr().unwrap().port());
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let plans = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.proxy_profiles = serde_json::from_value(
                ["target", "first", "last"]
                    .into_iter()
                    .zip([target, first, last])
                    .map(|(id, port)| {
                        json!({
                            "id":id,"label":id,"createdAt":1,
                            "config":{"type":"http","host":"127.0.0.1","port":port}
                        })
                    })
                    .collect::<Vec<_>>()
                    .into(),
            )
            .unwrap();
            let hop = |id: &str, proxy: Option<&str>| Host {
                id: id.into(),
                label: id.into(),
                hostname: "127.0.0.1".into(),
                port: Some(direct),
                username: "fixture".into(),
                proxy_profile_id: proxy.map(String::from),
                ..Default::default()
            };
            data.hosts = vec![
                hop("plain", None),
                hop("outer", Some("first")),
                hop("inner", Some("last")),
            ];
            for (id, hops) in [
                ("single", vec!["plain"]),
                ("override", vec!["outer"]),
                ("multiple", vec!["plain", "inner"]),
                ("both", vec!["outer", "inner"]),
            ] {
                data.hosts.push(Host {
                    protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Rdp)),
                    host_chain: Some(HostChainConfig {
                        host_ids: hops.into_iter().map(String::from).collect(),
                        ..Default::default()
                    }),
                    ..hop(id, Some("target"))
                });
            }
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            [
                ("single", 1, 1),
                ("override", 2, 2),
                ("multiple", 1, 3),
                ("both", 2, 2),
            ]
            .map(|(id, embedded, system)| {
                let entry = s.host_by_id(id).unwrap();
                let live = Box::pin(s.desktop_route("", entry, false, None, cx));
                let test = Box::pin(
                    s.file_route_with_probe(
                        "",
                        entry,
                        false,
                        false,
                        None,
                        Some(tokio_util::sync::CancellationToken::new()),
                        cx,
                    )
                    .1,
                );
                let external = Box::pin(s.system_desktop_route("", entry, false, cx));
                (live, test, external, embedded, system)
            })
        })
    });
    app.quit();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let traps = traps.map(|l| tokio::net::TcpListener::from_std(l).unwrap());
                for (live, test, external, embedded, system) in plans {
                    let check = |index: usize| {
                        let listener = &traps[index];
                        async move {
                            let (mut socket, _) = listener.accept().await.unwrap();
                            let mut bytes = Vec::new();
                            while !bytes.ends_with(b"\r\n\r\n") {
                                assert!(bytes.len() < 2048);
                                bytes.push(socket.read_u8().await.unwrap());
                            }
                            assert!(bytes
                                .starts_with(format!("CONNECT 127.0.0.1:{direct} ").as_bytes()));
                            socket
                                .write_all(b"HTTP/1.1 403 Rejected\r\n\r\n")
                                .await
                                .unwrap();
                        }
                    };
                    tokio::time::timeout(std::time::Duration::from_secs(4), async {
                        assert!(tokio::join!(live, check(embedded)).0.is_err());
                        assert!(tokio::join!(test, check(embedded)).0.is_err());
                        assert!(tokio::join!(external, check(system)).0.is_err());
                    })
                    .await
                    .unwrap();
                }
                assert!(tokio::time::timeout(
                    std::time::Duration::from_millis(10),
                    traps[0].accept()
                )
                .await
                .is_err());
            })
    })
    .join()
    .unwrap();
}
