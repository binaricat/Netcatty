//! The manager and menus share small thumbnails. Use the verified inspection
//! directory while it exists. Do not keep package bytes in the manifest cache.
use super::*;

type Icons = HashMap<String, [Option<Vec<u8>>; 2]>;

fn thumbnail(dir: &Path, name: &str) -> Option<Vec<u8>> {
    if !package::safe_name(name) {
        return None;
    }
    let data = package::read_bounded(&dir.join(name), 256 * 1024).ok()?;
    package::validate_icon_bytes(name, &data).ok()?;
    encode(thumbnail_pixels(&data)?)
}

fn encode(image: image::RgbaImage) -> Option<Vec<u8>> {
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

pub(super) fn thumbnail_pixels(data: &[u8]) -> Option<image::RgbaImage> {
    Some(
        image::load_from_memory(data)
            .ok()?
            .thumbnail(72, 72)
            .to_rgba8(),
    )
}

impl DefaultPluginHostService {
    pub async fn list_with_thumbnails(
        &self,
        include: bool,
    ) -> Result<(Vec<PluginManifestSummary>, Icons), TransportError> {
        self.store_operation(move |store, current| {
            let mut icons = Icons::new();
            let entries = store.list_inspecting(|m, dir| {
                if !include || icons.len() >= 128 {
                    return;
                }
                let Some(icon) = m.extras.get("brandIcon").filter(|i| i["kind"] == "package")
                else {
                    return;
                };
                let pair = ["light", "dark"]
                    .map(|key| icon[key].as_str().and_then(|name| thumbnail(dir, name)));
                icons.insert(m.id.clone(), pair);
            })?;
            let ids: HashSet<_> = entries.iter().map(|(m, _)| m.id.clone()).collect();
            current.retain(|id, _| ids.contains(id));
            let mut result = Vec::new();
            for (manifest, digest) in entries {
                result.push(manifest.clone());
                Self::update_entry(current, manifest, digest);
            }
            Ok((result, icons))
        })
        .await
    }
}

/// Store only validated small rasters from the verified staging directory.
/// Repeated menu declarations share the same image, including after a key change.
#[derive(Default)]
pub(super) struct MenuImages {
    assets: HashMap<String, HashMap<String, Option<Arc<[u8]>>>>,
    total_bytes: usize,
}
impl MenuImages {
    pub(super) fn inspect(&mut self, summary: &PluginManifestSummary, dir: &Path) {
        if !summary.enabled {
            return;
        }
        let Some(items) = summary.extras.get("commandContributions") else {
            return;
        };
        let mut files = HashMap::new();
        for field in ["menus", "commands"] {
            for item in items[field].as_array().into_iter().flatten() {
                let icon = &item["icon"];
                if icon["kind"] != "package" {
                    continue;
                }
                for k in ["light", "dark"] {
                    if let Some(name) = icon[k].as_str().filter(|_| files.len() < 128) {
                        files.entry(name.to_owned()).or_insert_with(|| {
                            if self.total_bytes >= 8 * 1024 * 1024 {
                                return None;
                            }
                            let png = encode(super::artwork::menu_pixels(dir, name)?)?;
                            self.total_bytes += png.len();
                            Some(Arc::from(png))
                        });
                    }
                }
            }
        }
        if !files.is_empty() {
            self.assets.insert(summary.id.clone(), files);
        }
    }
    pub(super) fn get(&self, plugin: &str, icon: &Value) -> [Option<Arc<[u8]>>; 2] {
        ["light", "dark"].map(|k| self.assets.get(plugin)?.get(icon[k].as_str()?)?.clone())
    }
}
