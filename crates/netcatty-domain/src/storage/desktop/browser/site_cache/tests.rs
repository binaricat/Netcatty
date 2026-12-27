use super::*;
use std::sync::Barrier;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn icon(mode: &str, glyph: &str) -> SiteIcon {
    SiteIcon {
        host_id: "discard".into(),
        origin: "https://discard.test".into(),
        glyph: glyph.into(),
        color: "bogus".into(),
        mode: mode.into(),
        ..Default::default()
    }
}

#[test]
fn reset_of_last_imported_record_survives_restart_and_stale_source() {
    let local = Temp::new();
    let original = Temp::new();
    let source = original.0.join(ICONS);
    let json = r#"[{"hostId":"a","origin":"https://docs.test","mode":"custom","glyph":"A"}]"#;
    fs::write(&source, json).unwrap();
    let target = "https://docs.test";
    assert_eq!(load(&local.0, &original.0).unwrap().len(), 1);
    let existing = update(
        &local.0,
        &original.0,
        "a",
        target.into(),
        Some(icon("auto", "X")),
    )
    .unwrap()
    .unwrap();
    assert_eq!(existing.glyph, "A");
    assert!(update(&local.0, &original.0, "a", target.into(), None)
        .unwrap()
        .is_none());
    assert_eq!(fs::read_to_string(local.0.join(CACHE)).unwrap(), "[]");
    assert!(load(&local.0, &original.0).unwrap().is_empty());
    seed_icons(&original.0, &local.0);
    assert!(FileVaultStore::browser_site_icons(&local.0, "a").is_empty());
    assert_eq!(fs::read_to_string(source).unwrap(), json);
    assert_eq!(fs::read_dir(&original.0).unwrap().count(), 1);
}

#[test]
fn scoped_edits_persist_and_only_reset_permits_automatic_replacement() {
    let dir = Temp::new();
    let root = &dir.0;
    let set = FileVaultStore::set_browser_site_icon;
    let read = FileVaultStore::browser_site_icons;
    let site = "https://a.test";
    let next = set(
        root,
        "a",
        "https://A.TEST:443/x?q=1",
        Some(icon("custom", "   北🌲京尾")),
    )
    .unwrap()
    .unwrap();
    assert_eq!(next.origin, site);
    assert_eq!(next.host_id, "a");
    assert_eq!(next.color, "#247969");
    assert_eq!(next.glyph, "北🌲京");
    assert_eq!(
        set(root, "a", site, Some(icon("auto", "A"))).unwrap(),
        Some(next.clone())
    );
    set(root, "b", site, Some(icon("custom", "B"))).unwrap();
    set(root, "a", "https://a.test:8443", Some(icon("custom", "C"))).unwrap();
    assert_eq!(read(root, "a")[site], next);
    assert_eq!(read(root, "a").len(), 2);
    set(root, "a", site, None).unwrap();
    assert!(!read(root, "a").contains_key(site));
    assert_eq!(read(root, "b")[site].glyph, "B");
    assert_eq!(read(root, "a")["https://a.test:8443"].glyph, "C");
    let mut image = icon("auto", "");
    image.data_url = Some("data:image/png;base64,YQ==".into());
    set(root, "a", site, Some(image.clone())).unwrap();
    assert_eq!(read(root, "a")[site].data_url, image.data_url);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(root.join(CACHE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn concurrent_writers_do_not_drop_other_origins_or_race_over_custom_icon() {
    let dir = Temp::new();
    let root = &dir.0;
    let ready = Barrier::new(12);
    std::thread::scope(|scope| {
        for i in 0..12 {
            let ready = &ready;
            scope.spawn(move || {
                ready.wait();
                FileVaultStore::set_browser_site_icon(
                    root,
                    "a",
                    &format!("https://{i}.test"),
                    Some(icon("custom", "A")),
                )
                .unwrap();
                let next = if i == 4 {
                    icon("custom", "mine")
                } else {
                    icon("auto", "page")
                };
                FileVaultStore::set_browser_site_icon(root, "a", "https://shared.test", Some(next))
                    .unwrap();
            });
        }
    });
    let items = FileVaultStore::browser_site_icons(root, "a");
    assert_eq!(items.len(), 13);
    assert_eq!(items["https://shared.test"].glyph, "mine");
}

#[test]
fn limit_applies_to_new_sites_and_invalid_input_never_destroys_saved_cache() {
    let dir = Temp::new();
    let root = &dir.0;
    let set = FileVaultStore::set_browser_site_icon;
    let seed = (0..MAX)
        .map(|i| json!({"hostId":"a","origin":format!("https://{i}.test"),"glyph":"A"}))
        .collect::<Vec<_>>();
    fs::write(root.join(ICONS), "malformed").unwrap();
    assert!(set(root, "a", "https://x.test", Some(icon("custom", "A"))).is_err());
    fs::write(root.join(ICONS), serde_json::to_vec(&seed).unwrap()).unwrap();
    assert!(set(root, "a", "https://new.test", Some(icon("custom", "new"))).is_err());
    set(root, "a", "https://0.test", Some(icon("custom", "edit"))).unwrap();
    let before = fs::read(root.join(CACHE)).unwrap();
    assert!(set(root, "a", "file:///tmp", None).is_err());
    assert!(set(root, "", "https://0.test", None).is_err());
    let mut icon = icon("custom", "");
    icon.data_url = Some(format!(
        "data:image/png;base64,{}",
        BASE64.encode(vec![1; 65537])
    ));
    assert!(set(root, "a", "https://0.test", Some(icon.clone())).is_err());
    assert_eq!(fs::read(root.join(CACHE)).unwrap(), before);
    set(root, "a", "https://1.test", None).unwrap();
    icon.data_url = Some(format!(
        "data:image/png;base64,{}",
        BASE64.encode(vec![1; 65536])
    ));
    set(root, "a", "https://new.test", Some(icon)).unwrap();
    assert_eq!(FileVaultStore::browser_site_icons(root, "a").len(), MAX);
    fs::write(root.join(CACHE), "broken").unwrap();
    assert!(set(root, "a", "https://new.test", None).is_err());
    assert_eq!(fs::read(root.join(CACHE)).unwrap(), b"broken");
}

#[cfg(unix)]
#[test]
fn linked_cache_is_never_followed_or_replaced() {
    let dir = Temp::new();
    let path = dir.0.join(CACHE);
    let unrelated = dir.0.join("keep");
    fs::write(&unrelated, "[]").unwrap();
    std::os::unix::fs::symlink(&unrelated, &path).unwrap();
    assert!(FileVaultStore::set_browser_site_icon(
        &dir.0,
        "a",
        "https://a.test",
        Some(icon("custom", "X"))
    )
    .is_err());
    assert!(path.is_symlink());
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "[]");
}
