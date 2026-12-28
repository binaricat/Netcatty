use crate::types::{PluginManifestSummary, TransportError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::LazyLock,
};

pub(super) const ARCHIVE_LIMIT: u64 = 100 * 1024 * 1024;
const FILE_LIMIT: u64 = 50 * 1024 * 1024;
pub(super) fn invalid(reason: impl ToString) -> TransportError {
    TransportError::Protocol(reason.to_string())
}

pub(super) fn read_bounded(path: &Path, bound: u64) -> Result<Vec<u8>, TransportError> {
    let mut data = Vec::new();
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > bound {
        return Err(invalid("Invalid plugin file size or type"));
    }
    file.take(bound + 1).read_to_end(&mut data)?;
    if data.len() as u64 > bound {
        return Err(invalid("Plugin file exceeds size limit"));
    }
    Ok(data)
}

pub(super) fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(super) fn validator(name: &str) -> jsonschema::Validator {
    let mut contract: Value =
        serde_json::from_str(include_str!("contract.json")).expect("Plugin contract JSON");
    contract["$ref"] = json!(format!("#/$defs/{name}"));
    jsonschema::validator_for(&contract).expect("Plugin contract schema")
}
static MANIFEST: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("PluginManifest"));
static PALETTE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("ThemePackPalette"));

fn text_value(value: &Value) -> String {
    value
        .as_str()
        .or_else(|| value["en"].as_str())
        .or_else(|| value["default"].as_str())
        .or_else(|| value.as_object()?.values().find_map(Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// An existing package must remain inspectable for replacement or removal even
/// if this host no longer accepts its UI. All archive integrity checks still run.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    InstalledMetadata,
    Admission,
}

const VIEW_API: &str = "0.2.0";

pub(super) fn check_view_api(m: &Value) -> Result<(), TransportError> {
    let range = node_semver::Range::parse(m["engines"]["api"].as_str().unwrap_or_default())
        .map_err(invalid)?;
    let current = node_semver::Version::parse(VIEW_API).map_err(invalid)?;
    if current.satisfies(&range) {
        if let Some(views) = m["contributes"]["views"].as_array() {
            let owner = m["id"].as_str().unwrap_or_default();
            if !super::placement::valid_view_ids(owner, views) {
                return Err(invalid("Invalid or duplicate plugin view id"));
            }
        }
        super::providers::check_declarations(m)?;
        super::commands::check_declarations(&m["contributes"], m["id"].as_str().unwrap_or_default())?;
        if m["contributes"]["commands"].as_array().is_some_and(|commands|
            commands.iter().any(|cmd| cmd["interactive"] == true)
        ) && !super::commands::interactive_declared(m) {
            return Err(invalid("Missing interactive command feature"));
        }
        return Ok(());
    }
    if range.allows_any(&node_semver::Range::parse(&format!("<{VIEW_API}")).map_err(invalid)?) {
        return Err(invalid(
            "This plugin uses an older plugin interface. Ask the author to rebuild it from the original source with the current plugin SDK (API 0.2.0).\n此插件使用较早插件接口。请联系作者，用当前插件开发包从原版源码重新打包。",
        ));
    }
    Err(invalid("Incompatible plugin API version"))
}

fn manifest_from_assets(
    dir: &Path,
    digest: &str,
    purpose: Purpose,
) -> Result<PluginManifestSummary, TransportError> {
    let path = dir.join("netcatty.plugin.json");
    if !path.is_file() {
        let mut old: PluginManifestSummary =
            serde_json::from_slice(&read_bounded(&dir.join("manifest.json"), 1024 * 1024)?)
                .map_err(invalid)?;
        super::validate_plugin_id(&old.id)?;
        old.extras.remove("themePackEntries");
        old.extras.remove("brandIcon");
        old.extras.remove("archiveSha256");
        old.extras.remove("manifestSha256");
        old.extras.insert("runtime".into(), json!("theme"));
        old.enabled = true;
        return Ok(old);
    }
    let m: Value = serde_json::from_slice(&read_bounded(&path, 1024 * 1024)?).map_err(invalid)?;
    MANIFEST.validate(&m).map_err(invalid)?;
    if m["main"] != json!({"data":"theme"}) {
        if purpose == Purpose::Admission
            && ["views", "commands", "menus", "keybindings", "providers"].iter().any(|key|
                m["contributes"][*key].as_array().is_some_and(|v| !v.is_empty()))
        {
            check_view_api(&m)?;
        }
        return executable_manifest(dir, &m, digest);
    }
    let themes = m["contributes"]["themes"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid("Missing theme contributions"))?;
    let required = m["features"]["required"]
        .as_array()
        .ok_or_else(|| invalid("Missing theme feature"))?;
    if m["contributes"].as_object().map_or(0, |v| v.len()) != 1
        || m["permissions"].as_object().is_some_and(|v| !v.is_empty())
        || ["activationEvents", "companionExecutables"]
            .iter()
            .any(|k| m[k].as_array().is_some_and(|v| !v.is_empty()))
        || !required.iter().any(|v| v == "appearance.theme-packs")
        || required
            .iter()
            .any(|v| v != "appearance.theme-packs" && v != "metadata.brand-icon")
    {
        return Err(invalid(
            "Unsupported features or permissions for a static theme pack",
        ));
    }
    let version = m["version"].as_str().unwrap_or_default();
    check_engines(&m)?;
    check_icon(dir, &m, required)?;
    let owner = format!("{}.", m["id"].as_str().unwrap_or_default());
    let mut ids = HashSet::new();
    let mut entries = Vec::new();
    let mut diagnostics = Vec::new();
    for theme in themes {
        let name = theme["entry"].as_str().unwrap_or_default();
        if !theme["id"]
            .as_str()
            .is_some_and(|id| id.starts_with(&owner))
            || !ids.insert(&theme["id"])
            || !name.ends_with(".json")
            || !safe_name(name)
        {
            return Err(invalid("Invalid or duplicate theme contribution"));
        }
        let path = dir.join(name);
        if !path.is_file() {
            return Err(invalid(format!("Missing theme asset {name}")));
        }
        let palette = (|| {
            let palette: Value =
                serde_json::from_slice(&read_bounded(&path, 65536)?).map_err(invalid)?;
            PALETTE.validate(&palette).map_err(invalid)?;
            let expected = if theme["variant"]
                .as_str()
                .is_some_and(|s| s.ends_with("dark"))
            {
                "dark"
            } else {
                "light"
            };
            if palette["base"] != expected {
                return Err(invalid("Theme base and variant differ"));
            }
            netcatty_domain::plugin_theme::resolve_palette(&palette).map_err(invalid)?;
            Ok::<_, TransportError>(palette)
        })();
        match palette {
            Ok(palette) => {
                let mut entry = theme.clone();
                entry["palette"] = palette;
                entry["digest"] = json!(digest);
                entries.push(entry);
            }
            Err(_) => diagnostics.push(json!({"themeId":theme["id"],"code":"invalid"})),
        }
    }
    let name = text_value(&m["displayName"]);
    Ok(PluginManifestSummary {
        id: m["id"].as_str().unwrap_or_default().into(),
        name: if name.is_empty() {
            text_value(&m["name"])
        } else {
            name
        },
        version: version.into(),
        description: text_value(&m["description"]),
        entry: String::new(),
        enabled: false,
        permissions: vec![],
        views: vec![],
        extras: [
            ("runtime".into(), json!("theme")),
            ("themePackEntries".into(), json!(entries)),
            ("themePackDiagnostics".into(), json!(diagnostics)),
            ("displayName".into(), m["displayName"].clone()),
            ("brandIcon".into(), m["icon"].clone()),
            ("manifestName".into(), m["name"].clone()),
            ("archiveSha256".into(), json!(digest)),
            ("manifestSha256".into(), json!(netcatty_domain::plugin_market::manifest_digest(&m))),
            ("declaredViews".into(), m["contributes"]["views"].clone()),
            ("author".into(), m["publisher"].clone()),
        ]
        .into(),
    })
}
pub(super) const HOST_DRAWN_VIEW_FEATURES: &[&str] = &["views.host-drawn", "views.host-drawn.v2"];

pub(super) fn declares_host_drawn_view(features: &Value) -> bool {
    HOST_DRAWN_VIEW_FEATURES
        .iter()
        .any(|feature| super::placement::has_feature(features, feature))
}

#[cfg(test)]
/// Negotiate enabled features for a manifest against the host's advertised feature set.
/// Rejects if any required feature is unsupported; optional unsupported features are omitted.
pub(crate) fn negotiate_features(
    features: &Value,
    supported: &[&str],
) -> Result<Vec<String>, TransportError> {
    let mut enabled = Vec::new();
    let mut seen = HashSet::new();
    if let Some(required) = features["required"].as_array() {
        for item in required {
            let Some(name) = item.as_str() else {
                return Err(invalid("Invalid required feature entry"));
            };
            if !supported.contains(&name) {
                return Err(invalid(format!("Unsupported required feature: {name}")));
            }
            if seen.insert(name) {
                enabled.push(name.to_owned());
            }
        }
    }
    if let Some(optional) = features["optional"].as_array() {
        for item in optional {
            let Some(name) = item.as_str() else {
                return Err(invalid("Invalid optional feature entry"));
            };
            if supported.contains(&name) && seen.insert(name) {
                enabled.push(name.to_owned());
            }
        }
    }
    enabled.sort();
    Ok(enabled)
}

fn check_engines(m: &Value) -> Result<(), TransportError> {
    check_engines_for_host(m, env!("CARGO_PKG_VERSION"))
}

fn check_engines_for_host(m: &Value, host: &str) -> Result<(), TransportError> {
    use node_semver::{Identifier, Version};
    Version::parse(m["version"].as_str().unwrap_or_default()).map_err(invalid)?;
    for (field, current) in [
        ("netcatty", host),
        ("api", "0.1.0-internal.1"),
    ] {
        let range = node_semver::Range::parse(m["engines"][field].as_str().unwrap_or_default())
            .map_err(invalid)?;
        if field == "api"
            && (declares_host_drawn_view(&m["features"])
                || ["commands", "providers"].iter().any(|key|
                    m["contributes"][*key].as_array().is_some_and(|v| !v.is_empty())))
            && node_semver::Version::parse(VIEW_API)
                .map_err(invalid)?
                .satisfies(&range)
        {
            continue;
        }
        let current = Version::parse(current).map_err(invalid)?;
        // An RC supports the same plugins as its intended release. The plugin
        // API has its own prerelease contract and must match exactly as declared.
        let compatible_rc = field == "netcatty"
            && matches!(&current.pre_release[..],
                [Identifier::AlphaNumeric(tag), Identifier::Numeric(_)] if tag == "rc")
            && Version::new(current.major, current.minor, current.patch).satisfies(&range);
        if !current.satisfies(&range) && !compatible_rc {
            return Err(invalid(format!("Incompatible plugin {field} version")));
        }
    }
    Ok(())
}

fn check_icon(dir: &Path, m: &Value, required: &[Value]) -> Result<(), TransportError> {
    let icon = &m["icon"];
    if !icon.is_null() {
        if !required.iter().any(|v| v == "metadata.brand-icon") {
            return Err(invalid("Missing icon compatibility declaration"));
        }
        let api = node_semver::Range::parse(m["engines"]["api"].as_str().unwrap_or_default())
            .map_err(invalid)?;
        if node_semver::Version::parse("0.1.0-internal")
            .map_err(invalid)?
            .satisfies(&api)
        {
            return Err(invalid("Plugin icons require a compatible API version"));
        }
        if icon["kind"] == "package" {
            for field in ["light", "dark"] {
                if let Some(name) = icon[field].as_str() {
                    validate_icon(dir, name)?;
                }
            }
        }
    }
    Ok(())
}

fn executable_manifest(dir: &Path, m: &Value, digest: &str) -> Result<PluginManifestSummary, TransportError> {
    let (runtime, entry) = ["browser", "node"]
        .into_iter()
        .find_map(|runtime| m["main"][runtime].as_str().map(|entry| (runtime, entry)))
        .ok_or_else(|| invalid("Unsupported plugin main entry"))?;
    if !safe_name(entry) || !dir.join(entry).is_file() {
        return Err(invalid(format!("Missing plugin entry {entry}")));
    }
    check_engines(m)?;
    // The public contract permits packages with no feature list. A
    // provider-only package, for example, need not contribute a view.
    let required = m["features"]["required"].as_array().map(Vec::as_slice).unwrap_or_default();
    check_icon(dir, m, required)?;
    let name = text_value(&m["displayName"]);
    Ok(PluginManifestSummary {
        id: m["id"].as_str().unwrap_or_default().into(),
        name: if name.is_empty() {
            text_value(&m["name"])
        } else {
            name
        },
        version: m["version"].as_str().unwrap_or_default().into(),
        description: text_value(&m["description"]),
        entry: entry.into(),
        enabled: false,
        permissions: vec![],
        views: vec![],
        extras: [
            ("runtime".into(), json!(runtime)),
            ("requiredFeatures".into(), json!(required)),
            ("optionalFeatures".into(), m["features"]["optional"].clone()),
            ("declaredPermissions".into(), m["permissions"].clone()),
            ("declaredProviders".into(), m["contributes"]["providers"].clone()),
            ("declaredSettings".into(), m["contributes"]["settings"].clone()),
            ("commandContributions".into(), json!({
                "commands": m["contributes"]["commands"],
                "menus": m["contributes"]["menus"],
                "keybindings": m["contributes"]["keybindings"],
            })),
            ("displayName".into(), m["displayName"].clone()),
            ("brandIcon".into(), m["icon"].clone()),
            ("manifestName".into(), m["name"].clone()),
            ("archiveSha256".into(), json!(digest)),
            ("manifestSha256".into(), json!(netcatty_domain::plugin_market::manifest_digest(&m))),
            ("declaredViews".into(), m["contributes"]["views"].clone()),
            ("author".into(), m["publisher"].clone()),
        ]
        .into(),
    })
}

fn validate_icon(dir: &Path, name: &str) -> Result<(), TransportError> {
    if !safe_name(name) {
        return Err(invalid("Invalid package icon path"));
    }
    let bytes = read_bounded(&dir.join(name), 256 * 1024)?;
    validate_icon_bytes(name, &bytes)
}

pub(super) fn validate_icon_bytes(name: &str, bytes: &[u8]) -> Result<(), TransportError> {
    validate_static_raster(name, bytes, 512)
}

pub(super) fn validate_static_raster(
    name: &str, bytes: &[u8], max_edge: u32,
) -> Result<(), TransportError> {
    use image::{
        ImageDecoder,
        codecs::{png::PngDecoder, webp::WebPDecoder},
    };
    let data = Cursor::new(bytes);
    let dimensions = if name.ends_with(".png") {
        let decoder = PngDecoder::new(data).map_err(invalid)?;
        if decoder.is_apng().map_err(invalid)? {
            return Err(invalid("Animated icons are unsupported"));
        }
        decoder.dimensions()
    } else if name.ends_with(".webp") {
        let decoder = WebPDecoder::new(data).map_err(invalid)?;
        if decoder.has_animation() {
            return Err(invalid("Animated icons are unsupported"));
        }
        decoder.dimensions()
    } else {
        return Err(invalid("Expected a PNG or WebP icon"));
    };
    if !(1..=max_edge).contains(&dimensions.0) || !(1..=max_edge).contains(&dimensions.1) {
        return Err(invalid("Invalid plugin icon dimensions"));
    }
    Ok(())
}

pub(super) fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 512
        && name.chars().count() <= 128
        && !name.contains(['\\', ':', '\0'])
        && name
            .split('/')
            .all(|v| !v.is_empty() && v != "." && v != "..")
}

pub(super) fn unpack(
    data: impl Read + std::io::Seek,
    dir: &Path,
    digest: &str,
    purpose: Purpose,
) -> Result<PluginManifestSummary, TransportError> {
    let mut zip = zip::ZipArchive::new(data).map_err(invalid)?;
    if zip.len() > 5000 {
        return Err(invalid("Package exceeds entry limit"));
    }
    let mut seen = HashSet::new();
    let mut total = 0;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(invalid)?;
        let name = file.name().trim_end_matches('/');
        if !safe_name(name)
            || !seen.insert(name.to_lowercase())
            || file.enclosed_name().is_none()
            || file.is_symlink()
        {
            return Err(invalid("Invalid or duplicate package path"));
        }
        let path = dir.join(name);
        if file.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        let size = file.size();
        if size > FILE_LIMIT || total + size > 250 * 1024 * 1024 {
            return Err(invalid("Unpacked package exceeds size limit"));
        }
        total += size;
        fs::create_dir_all(path.parent().ok_or_else(|| invalid("Invalid file path"))?)?;
        let mut out = fs::File::create_new(path)?;
        if std::io::copy(&mut file.take(size + 1), &mut out)? != size {
            return Err(invalid("Package file size mismatch"));
        }
    }
    manifest_from_assets(dir, digest, purpose)
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
