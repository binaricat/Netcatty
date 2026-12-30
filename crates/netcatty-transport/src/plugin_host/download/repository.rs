use super::*;
use netcatty_domain::plugin_market::GitHubReleaseAsset;

// Match the full normalized owner/repository, never a name or plugin ID.
// A known marketplace repository must not silently switch to Electron latest.
fn select(repository: &str, catalog: RemoteCatalogResult) -> Result<Option<CatalogEntry>, String> {
    let matches = |e: &CatalogEntry| e.repository.eq_ignore_ascii_case(repository);
    let mut entries = catalog.entries.into_iter().filter(matches);
    let entry = entries.next();
    if entries.next().is_some() {
        return Err(
            "Multiple plugins share this repository. Select one in the marketplace.".into(),
        );
    }
    if let Some(entry) = entry {
        if catalog.source != RemoteCatalogSource::Registry
            || catalog.error.is_some()
            || entry.artifact.is_none()
        {
            return Err(
                "Marketplace package unavailable. Refresh the marketplace and retry.".into(),
            );
        }
        return Ok(Some(entry));
    }
    if official_catalog()?.iter().any(matches) {
        return Err("This plugin is no longer listed in the official marketplace.".into());
    }
    Ok(None)
}

pub(super) async fn resolve(repository: &str) -> Result<Option<CatalogEntry>, String> {
    select(
        repository,
        fetch_remote_catalog(DISTRIBUTION_ORIGIN, true).await,
    )
}

pub(in crate::plugin_host) async fn recheck_catalog_review(
    preview: &GitHubInstallPreview,
) -> Result<CatalogEntry, String> {
    let entry = resolve(&preview.repository).await?;
    entry
        .filter(|e| {
            e.id == preview.manifest.id
                && e.version == preview.manifest.version
                && Some(&e.commit) == preview.commit.as_ref()
                && e.artifact
                    .as_ref()
                    .is_some_and(|a| a.sha256 == preview.archive_sha256)
        })
        .ok_or_else(|| "The marketplace release changed. Review the package again.".into())
}

pub(super) async fn github_release(
    origin: &str,
    repository: &str,
) -> Result<(GitHubReleaseAsset, Option<String>), String> {
    let client = build_no_redirect_client(45, true)?;
    let api_root = format!("https://api.github.com/repos/{repository}");

    // 1. Verify public repository identity
    let repo_json = fetch_github_api_json(&client, &api_root).await?;
    let full_name_ok = repo_json["full_name"]
        .as_str()
        .is_some_and(|n| n.eq_ignore_ascii_case(&repository));
    if !full_name_ok || repo_json["private"].as_bool() != Some(false) {
        return Err("GitHub did not return the selected public repository".into());
    }

    // 2. Fetch latest stable release & plan single .ncpkg asset
    let release_val =
        fetch_github_api_json(&client, &format!("{api_root}/releases/latest")).await?;
    let release_text = serde_json::to_string(&release_val).map_err(|e| e.to_string())?;
    let asset = plan_github_release(origin, &release_text)?;

    // 3. Best-effort commit SHA resolution for tag provenance
    let commit_url = format!("{api_root}/commits/{}", encode_path_segment(&asset.tag));
    let commit = fetch_github_api_json(&client, &commit_url)
        .await
        .ok()
        .and_then(|v| v["sha"].as_str().map(str::to_owned));

    Ok((asset, commit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> RemoteCatalogResult {
        RemoteCatalogResult {
            entries: official_catalog().unwrap(),
            source: RemoteCatalogSource::Registry,
            error: None,
        }
    }

    #[test]
    fn matches_full_repository_and_keeps_unknown_repositories_on_github() {
        let origin = parse_plugin_github_repository(
            "https://github.com/BINARICAT/Netcatty-Monitor-Plugin.git/",
        )
        .unwrap();
        let repo = origin.strip_prefix("https://github.com/").unwrap();
        assert_eq!(
            select(repo, live()).unwrap().unwrap().id,
            "com.binaricat.netcatty-monitor"
        );
        for other in [
            "someone/netcatty-monitor-plugin",
            "binaricat/netcatty-monitor-plugin-fork",
        ] {
            assert!(select(other, live()).unwrap().is_none());
        }
    }

    #[test]
    fn never_use_electron_latest_for_missing_ambiguous_or_offline_listings() {
        let repo = "binaricat/netcatty-database-plugin";
        let mut catalog = live();
        catalog.source = RemoteCatalogSource::OfflineFallback;
        assert!(select(repo, catalog.clone()).is_err());
        assert!(select("other/plugin", catalog).unwrap().is_none());
        let mut catalog = live();
        catalog.entries.retain(|e| e.repository == repo);
        assert_eq!(catalog.entries.len(), 1);
        catalog.entries.push(catalog.entries[0].clone());
        assert!(select(repo, catalog.clone()).is_err());
        catalog.entries.truncate(1);
        catalog.entries[0].artifact = None;
        assert!(select(repo, catalog.clone()).is_err());
        catalog.entries.clear();
        assert!(select(repo, catalog).is_err());
    }
}
