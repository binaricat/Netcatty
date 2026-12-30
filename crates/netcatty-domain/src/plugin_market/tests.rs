use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::*;

#[test]
fn github_repositories_normalize_and_reject_extra_paths() {
    assert_eq!(
        parse_plugin_github_repository("github.com/Owner/Repo.git/").unwrap(),
        "https://github.com/owner/repo"
    );
    assert_eq!(
        parse_plugin_github_repository("https://github.com/owner/repo").unwrap(),
        "https://github.com/owner/repo"
    );
    assert_eq!(
        parse_plugin_github_repository("Owner/Repo").unwrap(),
        "https://github.com/owner/repo"
    );
    assert!(parse_plugin_github_repository("https://gitlab.com/owner/repo").is_err());
    assert!(parse_plugin_github_repository("https://github.com/owner/repo/tree/main").is_err());
    assert!(
        parse_plugin_github_repository("https://user:token@github.com/owner/repo").is_err()
    );
    assert!(parse_plugin_github_repository("owner--name/repo").is_err());
}

#[test]
fn source_selector_uses_the_saved_name_and_host() {
    let source = PluginSource {
        name: "Office".into(),
        origin: "https://plugins.example.com/catalog".into(),
        enabled: true,
    };
    assert_eq!(source.selector_label(), "Office — plugins.example.com");
    assert_eq!(PluginPermissionMode::Ask.cycle(), PluginPermissionMode::Allow);
    assert_eq!(describe_plugin_permission("sftp.write").0, "Change remote files");
    let zh = describe_plugin_permission_localized("network.hostStream", "zh-CN");
    assert!(zh.known && zh.sensitive);
    assert_eq!(zh.label, "通过已有服务器连接");
    let unknown = describe_plugin_permission_localized("unknown.cap", "en");
    assert!(!unknown.known && unknown.sensitive);
}

#[test]
fn third_party_origin_and_ssrf_guards_block_unsafe_hosts() {
    assert_eq!(
        canonical_third_party_origin("https://Plugins.Example.COM/").unwrap(),
        "https://plugins.example.com"
    );
    assert!(canonical_third_party_origin("http://plugins.example.com").is_err());
    assert!(canonical_third_party_origin("https://plugins.example.com:8443").is_err());
    assert!(canonical_third_party_origin("https://plugins.example.com/subpath").is_err());
    assert!(canonical_third_party_origin("https://localhost").is_err());
    assert!(canonical_third_party_origin("https://127.0.0.1").is_err());
    assert!(canonical_third_party_origin("https://169.254.169.254").is_err());
    assert!(canonical_third_party_origin("https://10.0.0.5").is_err());
    assert!(canonical_third_party_origin("https://plugins.netcatty.app").is_err());
    assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
    assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
    assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
    assert!(!is_public_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
}

#[test]
fn official_catalog_browses_detail_search_and_restores_scroll() {
    let entries = official_catalog().expect("official catalog");
    assert!(entries.len() >= 2);
    assert!(entries.iter().any(|entry| entry.artifact.is_some()));
    assert!(entries
        .iter()
        .any(|entry| entry.id == "com.binaricat.netcatty-database" && entry.version == "0.4.0"));
    assert!(entries
        .iter()
        .any(|entry| entry.id == "com.binaricat.netcatty-monitor" && entry.version == "0.3.1"));
    assert!(entries.iter().all(|entry| {
        entry.artifact.as_ref().is_some_and(|asset| {
            asset
                .url
                .starts_with(&format!("https://github.com/{}/releases/download/", entry.repository))
        })
    }));
    // Search filtering
    assert_eq!(filter_catalog(&entries, "database").len(), 1);
    assert_eq!(filter_catalog(&entries, "NETCATTY MONITOR").len(), 1);
    assert_eq!(filter_catalog(&entries, "Netcatty").len(), entries.len());
    assert!(filter_catalog(&entries, "nonexistent-xyz").is_empty());

    // Manifest inspection
    let db = entries
        .iter()
        .find(|e| e.id == "com.binaricat.netcatty-database")
        .unwrap();
    let inspected = db.inspect_manifest();
    assert_eq!(inspected.runtime, "browser");
    assert!(inspected.permissions.iter().any(|p| p.permission == "views" && p.required));
    assert!(inspected
        .permissions
        .iter()
        .any(|p| p.permission == "network.hostStream" && !p.required && p.sensitive));

    let mut browser = CatalogBrowser::new(entries);
    browser.set_scroll(180.0);
    let id = browser.entries()[0].id.clone();
    assert!(browser.open(&id));
    assert_eq!(browser.scroll_top(), 0.0);
    assert!(browser.selected().is_some_and(|entry| entry.id == id));
    browser.mark_installed(&id);
    assert!(browser.installed(&id));
    assert_eq!(browser.back().as_deref(), Some(id.as_str()));
    assert_eq!(browser.scroll_top(), 180.0);
    assert!(browser.selected().is_none());
    assert!(validate_catalog(r#"[{"id":"bad"}]"#, DISTRIBUTION_ORIGIN).is_err());
}

#[test]
fn catalog_install_state_machine_and_update_semver_checks() {
    let entries = official_catalog().unwrap();
    let mon = entries
        .iter()
        .find(|e| e.id == "com.binaricat.netcatty-monitor")
        .unwrap();
    let official = InstalledPluginSource::official();
    let local = InstalledPluginSource::local();

    assert_eq!(
        resolve_catalog_action(mon, OFFICIAL_SOURCE_ID, None, None),
        CatalogInstallAction::Install
    );
    assert_eq!(
        resolve_catalog_action(mon, OFFICIAL_SOURCE_ID, Some(&mon.version), Some(&official)),
        CatalogInstallAction::InstalledCurrent
    );
    assert_eq!(
        resolve_catalog_action(mon, OFFICIAL_SOURCE_ID, Some("0.2.2"), Some(&official)),
        CatalogInstallAction::Update {
            installed_version: "0.2.2".into(),
            available_version: mon.version.clone(),
        }
    );
    // Newer locally-installed version must NOT offer a downgrade to an older catalog version
    let db = entries
        .iter()
        .find(|e| e.id == "com.binaricat.netcatty-database")
        .unwrap();
    assert_eq!(
        resolve_catalog_action(db, OFFICIAL_SOURCE_ID, Some("0.4.0"), Some(&official)),
        CatalogInstallAction::InstalledCurrent
    );
    assert_eq!(
        resolve_catalog_action(mon, OFFICIAL_SOURCE_ID, Some("0.3.1"), Some(&official)),
        CatalogInstallAction::InstalledCurrent
    );
    assert!(matches!(
        resolve_catalog_action(mon, OFFICIAL_SOURCE_ID, Some("0.2.2"), Some(&local)),
        CatalogInstallAction::SourceConflict { .. }
    ));

    assert!(semver_gt("0.2.6", "0.2.2"));
    assert!(semver_gt("1.0.0", "1.0.0-rc.1"));
    assert!(!semver_gt("0.2.6", "0.2.6"));
    assert!(!semver_gt("0.2.2", "0.2.6"));

    let mut catalogs = BTreeMap::new();
    catalogs.insert(OFFICIAL_SOURCE_ID.to_owned(), entries);
    let summary = compute_plugin_updates(
        &[
            (
                "com.binaricat.netcatty-monitor".into(),
                "0.2.2".into(),
                Some(official.clone()),
            ),
            (
                "com.binaricat.netcatty-database".into(),
                "0.4.0".into(),
                Some(official),
            ),
            ("com.example.local".into(), "1.0.0".into(), Some(local)),
        ],
        &catalogs,
        0,
    );
    assert_eq!(summary.checked, 2);
    assert_eq!(summary.skipped, 1);
    assert_eq!(summary.updates.len(), 1);
    assert_eq!(summary.updates[0].plugin_id, "com.binaricat.netcatty-monitor");
    assert_eq!(summary.updates[0].available_version, "0.3.1");
}

#[test]
fn github_release_download_accepts_one_package_enforces_32mib_and_redirects() {
    assert_eq!(NCPKG_LIMIT_BYTES, 32 * 1024 * 1024);
    let release = r#"{"tag_name":"v0.1.0","draft":false,"prerelease":false,"assets":[{"id":123,"name":"starter.ncpkg","state":"uploaded","size":4,"digest":null,"browser_download_url":"https://github.com/owner/repo/releases/download/v0.1.0/starter.ncpkg"}]}"#;
    let plan = plan_github_release("https://github.com/Owner/Repo", release).unwrap();
    assert_eq!(plan.repository, "owner/repo");
    assert_eq!(plan.name, "starter.ncpkg");
    // Oversized (> 32 MiB) rejected
    let too_big = format!(
        r#"{{"tag_name":"v0.1.0","assets":[{{"id":1,"name":"big.ncpkg","state":"uploaded","size":{},"browser_download_url":"https://github.com/owner/repo/releases/download/v0.1.0/big.ncpkg"}}]}}"#,
        NCPKG_LIMIT_BYTES + 1
    );
    assert!(plan_github_release("owner/repo", &too_big).is_err());

    assert!(plan_github_release(
        "https://github.com/owner/repo",
        r#"{"tag_name":"v1","prerelease":true,"assets":[]}"#
    )
    .is_err());
    assert!(plan_github_release(
        "https://github.com/owner/repo",
        r#"{"tag_name":"v1","assets":[{"id":1,"name":"a.ncpkg","state":"uploaded","size":4,"browser_download_url":"https://github.com/owner/repo/releases/download/v1/a.ncpkg"},{"id":2,"name":"b.ncpkg","state":"uploaded","size":4,"browser_download_url":"https://github.com/owner/repo/releases/download/v1/b.ncpkg"}]}"#
    )
    .is_err());
    assert!(plan_github_release(
        "https://github.com/owner/repo",
        r#"{"tag_name":"v1","assets":[{"id":1,"name":"a.ncpkg","state":"uploaded","size":4,"browser_download_url":"https://github.com/other/repo/releases/download/v1/a.ncpkg"}]}"#
    )
    .is_err());
    let mut bytes = vec![0x50, 0x4b, 0x03, 0x04];
    let digest = format!("sha256:{}", {
        use sha2::{Digest, Sha256};
        hex_encode(&Sha256::digest(&bytes))
    });
    let release_with_digest = format!(
        r#"{{"tag_name":"v0.1.0","assets":[{{"id":123,"name":"starter.ncpkg","state":"uploaded","size":4,"digest":"{digest}","browser_download_url":"https://github.com/owner/repo/releases/download/v0.1.0/starter.ncpkg"}}]}}"#
    );
    let planned = plan_github_release("owner/repo", &release_with_digest).unwrap();
    assert_eq!(
        accept_ncpkg_bytes(&bytes, planned.size, planned.digest.as_deref()).unwrap(),
        digest.trim_start_matches("sha256:")
    );
    bytes[0] = 0x3c;
    assert!(accept_ncpkg_bytes(&bytes, 4, None).is_err());
    assert_eq!(byte_progress(25, 100).percent, 25);
    assert_eq!(
        next_github_download_url(
            "https://github.com/owner/repo/releases/download/v1/test.ncpkg",
            Some("https://release-assets.githubusercontent.com/asset?signature=fixture"),
            0,
            false,
        )
        .unwrap(),
        "https://release-assets.githubusercontent.com/asset?signature=fixture"
    );
    assert!(next_github_download_url(
        "https://github.com/owner/repo/releases/download/v1/test.ncpkg",
        Some("https://evil.example/asset"),
        0,
        false,
    )
    .is_err());
    assert!(next_github_download_url(
        "https://api.github.com/repos/owner/repo/releases/latest",
        Some("https://github.com/owner/repo"),
        0,
        true,
    )
    .is_err());
}

#[test]
fn snapshot_pointer_and_delivery_readme_validation() {
    let sha = "a".repeat(64);
    let commit = "b".repeat(40);
    let pointer_json = serde_json::json!({
        "schemaVersion": 1,
        "registryCommit": commit,
        "snapshotId": sha,
        "catalog": { "path": format!("/snapshots/{sha}/catalog.json"), "sha256": sha, "size": 128 },
        "index": { "path": format!("/snapshots/{sha}/index.json"), "sha256": sha, "size": 64 },
        "delivery": { "path": format!("/snapshots/{sha}/delivery.json"), "sha256": sha, "size": 256 }
    })
    .to_string();
    let ptr = validate_snapshot_pointer(&pointer_json).expect("valid snapshot pointer");
    assert_eq!(ptr.snapshot_id, sha);

    let mut entries = vec![official_catalog().unwrap().remove(0)];
    let entry = &entries[0];
    let mut delivery = serde_json::json!({
        "catalogSha256":sha,
        "plugins": [{
            "id":entry.id,"version":entry.version,"repository":entry.repository,"commit":entry.commit,
            "readmeImages":[{"path":format!("/assets/{sha}.webp"),"sha256":sha,"size":92122}],
            "iconLight":{"path": format!("/assets/{sha}.webp"),"sha256":sha,"size":1024},
            "iconDark":{"path":"https://example.org/icon.png","sha256":sha,"size":1024},
            "readme": { "path": format!("/assets/{sha}.md"), "sha256": sha, "size": 1024 }
        }]
    });
    assert!(bind_catalog_assets(&mut entries, &delivery.to_string(), "wrong").is_err());
    bind_catalog_assets(&mut entries, &delivery.to_string(), &sha).unwrap();
    assert_eq!(entries[0].delivery_readme.as_ref().unwrap().size, 1024);
    assert_eq!(entries[0].readme_images.len(), 1);
    let asset = delivery["plugins"][0]["readmeImages"][0].clone();
    for invalid in [
        serde_json::json!([asset, asset]),
        serde_json::json!([{"path":"https://example.org/image.png","size":10,"sha256":sha}]),
        serde_json::json!([{"path":format!("/assets/{sha}.png"),"size":262145,"sha256":sha}]),
    ] {
        delivery["plugins"][0]["readmeImages"] = invalid;
        bind_catalog_assets(&mut entries, &delivery.to_string(), &sha).unwrap();
        assert!(entries[0].readme_images.is_empty());
    }
    assert!(entries[0].delivery_icons[0].is_some());
    assert!(entries[0].delivery_icons[1].is_none());
    delivery["plugins"][0]["iconLight"]["size"] = serde_json::json!(262145);
    bind_catalog_assets(&mut entries, &delivery.to_string(), &sha).unwrap();
    assert!(entries[0].delivery_icons[0].is_none());
    delivery["plugins"][0]["version"] = serde_json::json!("other");
    assert!(bind_catalog_assets(&mut entries, &delivery.to_string(), &sha).is_err());

    // Every canonical Electron permission has both EN and ZH descriptions
    for perm in [
        "ai.agent.use",
        "ai.agent.actions",
        "storage",
        "runtime.advanced",
        "settings.read",
        "settings.write",
        "commands",
        "menus",
        "ui.interact",
        "views",
        "ai.invoke",
        "context.selected.list",
        "context.selected.read",
        "clipboard.read",
        "clipboard.write",
        "terminal.selection.read",
        "terminal.input.propose",
        "terminal.metadata",
        "terminal.output",
        "terminal.input",
        "terminal.decorate",
        "terminal.complete",
        "terminal.intercept.input",
        "terminal.intercept.output",
        "vault.metadata",
        "vault.write",
        "vault.credentials",
        "vault.hostExec",
        "portForward.read",
        "portForward.manage",
        "snippets.read",
        "snippets.write",
        "workspace.read",
        "workspace.navigate",
        "sftp.read",
        "sftp.write",
        "network",
        "network.hostStream",
        "network.stream",
        "filesystem.read",
        "filesystem.write",
        "secrets",
        "companion.execute",
        "provider.terminal",
        "provider.connection",
        "provider.authentication",
        "provider.sync",
        "provider.importer",
    ] {
        let en = describe_plugin_permission_localized(perm, "en");
        let zh = describe_plugin_permission_localized(perm, "zh-CN");
        assert!(en.known, "missing EN permission {perm}");
        assert!(zh.known, "missing ZH permission {perm}");
        assert!(!en.label.is_empty() && !zh.label.is_empty());
    }
}

#[test]
fn official_maintenance_requires_origin_owner_namespace_and_publisher() {
    let mut entry = official_catalog().unwrap().remove(0);
    entry.id = "com.netcatty.new-project".into();
    entry.repository = "Binaricat/new-project".into();
    entry.manifest["publisher"] = serde_json::json!("Netcatty");
    let trusted =
        |entry: &CatalogEntry| entry.officially_maintained(OFFICIAL_SOURCE_ID, DISTRIBUTION_ORIGIN);
    assert!(trusted(&entry));
    assert!(!entry.officially_maintained("local", DISTRIBUTION_ORIGIN));
    assert!(!entry.officially_maintained("official", "https://copy.example.org"));
    for repo in ["other/netcatty", "binaricat/fake/path", "binaricat/"] {
        let mut other = entry.clone();
        other.repository = repo.into();
        assert!(!trusted(&other));
    }
    entry.id = "com.netcattyfake.project".into();
    assert!(!trusted(&entry));
    entry.id = "com.binaricat.project".into();
    entry.manifest["publisher"] = serde_json::json!("Unrelated");
    assert!(!trusted(&entry));
}

#[test]
fn catalog_copy_cannot_authorize_updates_or_masquerade_as_installed() {
    let entry = official_catalog()
        .unwrap()
        .into_iter()
        .find(|entry| entry.artifact.is_some())
        .unwrap();
    let digest = &entry.artifact.as_ref().unwrap().sha256;
    let fingerprint = manifest_digest(&entry.manifest);
    assert!(entry.matches_package(&entry.id, &entry.version, digest, &fingerprint));
    assert!(!entry.matches_package(&entry.id, "0.0.0", digest, &fingerprint));
    assert!(!entry.matches_package("other.id", &entry.version, digest, &fingerprint));
    assert!(!entry.matches_package(&entry.id, &entry.version, "different", &fingerprint));
    assert!(!entry.matches_package(&entry.id, &entry.version, digest, "different"));

    let official = InstalledPluginSource::official();
    let mut mirror = PluginSource::from_url("https://market.example.org");
    let third = InstalledPluginSource::third_party(&mirror);
    let mut spoof = official.clone();
    spoof.origin = Some(mirror.origin.clone());
    let mut unknown = official.clone();
    unknown.kind = "unknown".into();
    let entries = BTreeMap::from([(official.id.clone(), vec![entry.clone()])]);
    for src in [
        None,
        Some(InstalledPluginSource::local()),
        Some(InstalledPluginSource::github("owner/repo")),
        Some(spoof),
        Some(unknown),
        Some(third.clone()),
    ] {
        assert!(matches!(
            resolve_catalog_action(&entry, "official", Some("0.0.0"), src.as_ref()),
            CatalogInstallAction::SourceConflict { .. }
        ));
        assert_eq!(
            compute_plugin_updates(&[(entry.id.clone(), "0.0.0".into(), src)], &entries, 0).skipped,
            1
        );
    }
    assert!(third.active_catalog(&[mirror.clone()]));
    assert!(!third.active_catalog(&[]));
    mirror.enabled = false;
    assert!(!third.active_catalog(&[mirror]));
    let catalogs = BTreeMap::from([(third.id.clone(), vec![entry.clone()])]);
    let updates = compute_plugin_updates(
        &[(entry.id.clone(), "0.0.0".into(), Some(third.clone()))],
        &catalogs,
        0,
    );
    let candidate = &updates.updates[0];
    assert!(candidate.matches(&entry, "0.0.0", &third));
    assert!(!candidate.matches(&entry, "0.0.0", &official));
    assert!(!candidate.matches(&entry, "1.0.0", &third));
    let mut replacement = entry.clone();
    replacement.artifact.as_mut().unwrap().sha256 = "other".into();
    assert!(!candidate.matches(&replacement, "0.0.0", &third));
}

#[test]
fn update_targets_only_include_active_bound_sources_once() {
    let enabled = PluginSource::from_url("https://market.example.org");
    let unused = PluginSource::from_url("https://unused.example.org");
    let mut disabled = PluginSource::from_url("https://disabled.example.org");
    disabled.enabled = false;
    let third = InstalledPluginSource::third_party(&enabled);
    let sources = [enabled, unused, disabled.clone()];
    let installed = [
        third.clone(),
        InstalledPluginSource::local(),
        InstalledPluginSource::github("owner/repo"),
        InstalledPluginSource::third_party(&disabled),
        third.clone(),
    ];
    let targets = installed
        .iter()
        .filter_map(|s| s.update_target("1.0.0", &sources))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        targets,
        BTreeMap::from([(third.id.clone(), sources[0].origin.clone())])
    );
    assert!(third.update_target("invalid", &sources).is_none());
    assert!(third.update_target("1.0.0", &[]).is_none());
    assert_eq!(
        InstalledPluginSource::official().update_target("1.0.0", &[]),
        Some((OFFICIAL_SOURCE_ID.into(), DISTRIBUTION_ORIGIN.into()))
    );
}
