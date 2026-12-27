//! Electron terminalInlineImages.ts wire settings and memory limits.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImageOptions {
    pub enabled: bool,
    pub kitty: bool,
    pub sixel: bool,
    pub iip: bool,
    pub cache_mb: usize,
    pub megapixels: usize,
    pub sequence_mb: usize,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self::read(&BTreeMap::new())
    }
}

impl ImageOptions {
    pub fn read(extras: &BTreeMap<String, Value>) -> Self {
        let flag =
            |key: &str, fallback| extras.get(key).and_then(Value::as_bool).unwrap_or(fallback);
        let limit = |key: &str, fallback: usize, lo: usize, hi: usize| {
            extras
                .get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n.round().clamp(lo as f64, hi as f64) as usize)
                .unwrap_or(fallback)
        };
        Self {
            enabled: flag("inlineImagesEnabled", false),
            kitty: flag("inlineImageKittyEnabled", true),
            sixel: flag("inlineImageSixelEnabled", true),
            iip: flag("inlineImageIipEnabled", true),
            cache_mb: limit("inlineImageStorageLimitMb", 128, 8, 512),
            megapixels: limit("inlineImageMaxMegapixels", 16, 1, 64),
            sequence_mb: limit("inlineImageSequenceLimitMb", 24, 1, 64),
        }
    }

    pub fn write(self, extras: &mut BTreeMap<String, Value>) {
        for (key, flag) in [
            ("inlineImagesEnabled", self.enabled),
            ("inlineImageKittyEnabled", self.kitty),
            ("inlineImageSixelEnabled", self.sixel),
            ("inlineImageIipEnabled", self.iip),
        ] {
            extras.insert(key.into(), flag.into());
        }
        for (key, value) in [
            ("inlineImageStorageLimitMb", self.cache_mb),
            ("inlineImageMaxMegapixels", self.megapixels),
            ("inlineImageSequenceLimitMb", self.sequence_mb),
        ] {
            extras.insert(key.into(), value.into());
        }
    }
}

#[test]
fn terminal_image_defaults_limits_and_wire_roundtrip() {
    let mut values = BTreeMap::new();
    let defaults = ImageOptions::read(&values);
    assert!(!defaults.enabled);
    defaults.write(&mut values);
    values.insert("inlineImageMaxMegapixels".into(), 1000.into());
    values.insert("inlineImageStorageLimitMb".into(), 0.into());
    values.insert("inlineImagesEnabled".into(), true.into());
    values.insert("inlineImageKittyEnabled".into(), false.into());
    let selected = ImageOptions::read(&values);
    assert_eq!((selected.cache_mb, selected.megapixels), (8, 64));
    assert!(selected.enabled && !selected.kitty);
    selected.write(&mut values);
    assert_eq!(ImageOptions::read(&values), selected);
}

#[test]
fn terminal_image_limits_round_then_clamp_and_reject_non_numbers() {
    let read = |value: Value| {
        let options = ImageOptions::read(&BTreeMap::from([
            ("inlineImageStorageLimitMb".into(), value.clone()),
            ("inlineImageMaxMegapixels".into(), value.clone()),
            ("inlineImageSequenceLimitMb".into(), value),
        ]));
        (options.cache_mb, options.megapixels, options.sequence_mb)
    };
    assert_eq!(read((-14).into()), (8, 1, 1));
    assert_eq!(read(13.49.into()), (13, 13, 13));
    assert_eq!(read(13.5.into()), (14, 14, 14));
    assert_eq!(read(513.9.into()), (512, 64, 64));
    assert_eq!(read("16".into()), (128, 16, 24));
    assert_eq!(read(Value::Null), (128, 16, 24));
}
