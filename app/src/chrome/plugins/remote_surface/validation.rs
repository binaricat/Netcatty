use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SurfaceValidationError {
    TooManyNodes(usize),
    PayloadTooLarge(usize),
    UnsafeAssetUrl(String),
    RateLimitExceeded,
    ActivateParamsTooLarge(usize),
}

pub fn validate_asset_src(src: &str) -> Result<String, SurfaceValidationError> {
    let trimmed = src.trim();
    let Some(rel) = trimmed.strip_prefix("asset:") else {
        return Err(SurfaceValidationError::UnsafeAssetUrl(trimmed.to_string()));
    };
    let rel = rel.trim_start_matches('/');
    if rel.is_empty()
        || rel.contains("..")
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.contains("://")
    {
        return Err(SurfaceValidationError::UnsafeAssetUrl(trimmed.to_string()));
    }
    Ok(rel.to_string())
}

/// Sliding-window rate limiter enforcing `<= 120` tree updates/sec per view instance.
#[derive(Debug, Default)]
pub struct PluginSurfaceRateLimiter {
    timestamps: VecDeque<Instant>,
}

impl PluginSurfaceRateLimiter {
    pub fn record_update(&mut self, now: Instant) -> Result<(), SurfaceValidationError> {
        let window = Duration::from_secs(1);
        while let Some(&front) = self.timestamps.front() {
            if now.saturating_duration_since(front) >= window {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.timestamps.len() >= PLUGIN_UI_MAX_UPDATES_PER_SEC {
            return Err(SurfaceValidationError::RateLimitExceeded);
        }
        self.timestamps.push_back(now);
        Ok(())
    }
}

/// Per-instance `asset:` rasterized image cache enforcing `256 paths` and `24 MiB` cap.
#[derive(Debug, Default)]
pub struct PluginAssetResourceCache {
    entries: HashMap<String, Vec<u8>>,
    total_bytes: usize,
}

impl PluginAssetResourceCache {
    pub fn insert(
        &mut self,
        asset_src: &str,
        png_bytes: Vec<u8>,
    ) -> Result<(), SurfaceValidationError> {
        let rel = validate_asset_src(asset_src)?;
        if png_bytes.len() > PLUGIN_ASSET_MAX_SOURCE_BYTES * 8 {
            return Err(SurfaceValidationError::PayloadTooLarge(png_bytes.len()));
        }
        let existing_len = self.entries.get(&rel).map_or(0, Vec::len);
        if !self.entries.contains_key(&rel)
            && self.entries.len() >= PLUGIN_ASSET_MAX_PATHS_PER_INSTANCE
        {
            return Err(SurfaceValidationError::TooManyNodes(self.entries.len() + 1));
        }
        let next_total = self.total_bytes - existing_len + png_bytes.len();
        if next_total > PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE {
            return Err(SurfaceValidationError::PayloadTooLarge(next_total));
        }
        self.total_bytes = next_total;
        self.entries.insert(rel, png_bytes);
        Ok(())
    }

    pub fn get(&self, asset_src: &str) -> Option<&[u8]> {
        let rel = validate_asset_src(asset_src).ok()?;
        self.entries.get(&rel).map(Vec::as_slice)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}
