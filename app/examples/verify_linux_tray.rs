//! Run with dbus-run-session -- cargo run -p netcatty-gpui --example verify_linux_tray.
//! Uses an isolated desktop watcher and exercises the published menu over DBus.

#[cfg(target_os = "linux")]
#[path = "../src/shell/tray/linux.rs"]
mod native;
#[cfg(target_os = "linux")]
mod verify {
    use super::native;
    use native::{Choice, Menu};
    use std::sync::mpsc;
    struct Watch(mpsc::Sender<String>);
    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watch {
        fn register_status_notifier_item(&self, service: &str) {
            let _ = self.0.send(service.into());
        }
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }
    fn call(dest: &str, path: &str, method: &str, args: &[&str]) -> std::process::Output {
        std::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                dest,
                "--object-path",
                path,
                "--method",
                method,
                "--",
            ])
            .args(args)
            .output()
            .unwrap()
    }
    fn read(dest: &str, path: &str, method: &str, args: &[&str]) -> String {
        let out = call(dest, path, method, args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
    #[tokio::main(flavor = "multi_thread", worker_threads = 3)]
    pub async fn run() {
        let (reg, registered) = mpsc::channel();
        let watcher = zbus::connection::Builder::session()
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .serve_at("/StatusNotifierWatcher", Watch(reg))
            .unwrap()
            .build()
            .await
            .unwrap();
        let (chosen, events) = mpsc::channel();
        let start = Menu {
            sessions: vec![(
                "  Fixture A  (Connected)".into(),
                Choice::Session("group".into(), "A".into()),
            )],
            forwards: vec![
                ("  [L] Loopback  (Connecting)".into(), None),
                (
                    "  [D] Fixture B  (Inactive)".into(),
                    Some(Choice::Forward("B".into(), true)),
                ),
            ],
        };
        let icon =
            native::StatusItem::new(&tokio::runtime::Handle::current(), start, move |action| {
                let _ = chosen.send(action);
            });
        let name = registered
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("desktop watcher must see item");
        let layout = || {
            read(
                &name,
                "/MenuBar",
                "com.canonical.dbusmenu.GetLayout",
                &["0", "-1", "['label','enabled']"],
            )
        };
        let initial = layout();
        assert!(
            initial.contains("Fixture A")
                && initial.contains("Fixture B")
                && initial.contains("Connecting")
                && initial.contains("false"),
            "{initial}"
        );
        let props = |key: &str| {
            read(
                &name,
                "/StatusNotifierItem",
                "org.freedesktop.DBus.Properties.Get",
                &["org.kde.StatusNotifierItem", key],
            )
        };
        assert!(props("ItemIsMenu").contains("true"));
        assert!(props("Title").contains("Netcatty"));
        assert!(icon.online());
        let proxy = zbus::Proxy::new(
            &watcher,
            name.as_str(),
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
        )
        .await
        .unwrap();
        let pix: Vec<(i32, i32, Vec<u8>)> = proxy.get_property("IconPixmap").await.unwrap();
        assert_eq!(pix.len(), 2);
        for ((w, h, remote), bytes) in pix.iter().zip([
            include_bytes!("../assets/tray/tray-icon.png").as_slice(),
            include_bytes!("../assets/tray/tray-icon@2x.png").as_slice(),
        ]) {
            let image = image::load_from_memory(bytes).unwrap().into_rgba8();
            assert_eq!((*w, *h), (image.width() as i32, image.height() as i32));
            assert!(
                image
                    .pixels()
                    .zip(remote.chunks_exact(4))
                    .all(|(p, v)| v == [p[3], p[0], p[1], p[2]])
            );
        }
        let prefix = initial.split("Fixture A").next().unwrap();
        let before_label = prefix.rsplit_once("<(").unwrap().1;
        let id = before_label.split(',').next().unwrap().trim();
        read(
            &name,
            "/MenuBar",
            "com.canonical.dbusmenu.Event",
            &[id, "clicked", "<int32 0>", "0"],
        );
        assert!(
            matches!(events.recv_timeout(std::time::Duration::from_secs(5)),Ok(Choice::Session(t,s)) if t=="group"&&s=="A")
        );
        icon.update(Menu::default());
        for _ in 0..100 {
            if !layout().contains("Fixture A") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        let locked = layout();
        assert!(
            !locked.contains("Fixture A")
                && !locked.contains("Loopback")
                && !locked.contains("Sessions")
                && locked.contains("Quit")
        );
        drop(icon);
        for _ in 0..100 {
            if !call(
                &name,
                "/MenuBar",
                "com.canonical.dbusmenu.GetLayout",
                &["0", "-1", "[]"],
            )
            .status
            .success()
            {
                println!(
                    "Both icon resolutions, real desktop menu, click delivery, live update, locked redaction and DBus removal verified"
                );
                drop(watcher);
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        panic!("DBus item remained after disabling");
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    verify::run();
}
