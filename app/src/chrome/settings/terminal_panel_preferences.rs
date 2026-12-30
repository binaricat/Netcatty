//! Electron-compatible terminal panel preferences stored in terminalSettings.extras.
use netcatty_domain::models::TerminalSettings;
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalPanelPreferences {
    pub context_chips: bool,
    pub system_browser: bool,
    pub refresh_secs: [u32; 4],
}

impl Default for TerminalPanelPreferences {
    fn default() -> Self {
        Self {
            context_chips: true,
            system_browser: false,
            refresh_secs: [3, 3, 5, 3],
        }
    }
}

impl TerminalPanelPreferences {
    const KEYS: [&'static str; 4] = [
        "systemManagerProcessRefreshInterval",
        "systemManagerTmuxRefreshInterval",
        "systemManagerDockerListRefreshInterval",
        "systemManagerDockerStatsRefreshInterval",
    ];

    pub(in crate::chrome::settings) fn bounds(index: usize) -> (u32, u32) {
        if index == 2 {
            (3, 120)
        } else {
            (2, 60)
        }
    }

    pub fn read(settings: &TerminalSettings) -> Self {
        let extras = &settings.extras;
        let mut prefs = Self {
            context_chips: extras.get("contextChipsEnabled").and_then(|v| v.as_bool())
                != Some(false),
            system_browser: extras.get("linkBrowser").and_then(|v| v.as_str()) == Some("system"),
            ..Self::default()
        };
        for (i, key) in Self::KEYS.into_iter().enumerate() {
            let (min, max) = Self::bounds(i);
            if let Some(value) = extras
                .get(key)
                .and_then(|v| v.as_u64())
                .and_then(|x| u32::try_from(x).ok())
                .filter(|&x| x > 0)
            {
                prefs.refresh_secs[i] = value.clamp(min, max);
            }
        }
        prefs
    }

    pub fn write(self, settings: &mut TerminalSettings) {
        // An unrelated save must not replace absent or unknown Electron settings.
        let old = Self::read(settings);
        let extras = &mut settings.extras;
        if old.context_chips != self.context_chips {
            extras.insert("contextChipsEnabled".into(), json!(self.context_chips));
        }
        if old.system_browser != self.system_browser {
            extras.insert(
                "linkBrowser".into(),
                json!(if self.system_browser {
                    "system"
                } else {
                    "netcatty"
                }),
            );
        }
        for (i, key) in Self::KEYS.into_iter().enumerate() {
            if old.refresh_secs[i] != self.refresh_secs[i] {
                extras.insert(key.into(), json!(self.refresh_secs[i]));
            }
        }
    }
}

#[test]
fn terminal_panel_preferences_preserve_unknowns_and_roundtrip_electron_keys() {
    let mut settings = TerminalSettings::default();
    settings
        .extras
        .insert("linkBrowser".into(), json!("future-browser"));
    settings
        .extras
        .insert("hibernateReplayChunkBytes".into(), json!(8192));
    let original = settings.extras.clone();
    let mut prefs = TerminalPanelPreferences::read(&settings);
    assert_eq!(prefs, TerminalPanelPreferences::default());
    prefs.write(&mut settings);
    assert_eq!(settings.extras, original);
    for key in TerminalPanelPreferences::KEYS {
        settings.extras.insert(key.into(), json!(1));
    }
    prefs = TerminalPanelPreferences::read(&settings);
    assert_eq!(prefs.refresh_secs, [2, 2, 3, 2]);
    for key in TerminalPanelPreferences::KEYS {
        settings.extras.insert(key.into(), json!(300));
    }
    prefs = TerminalPanelPreferences::read(&settings);
    assert_eq!(prefs.refresh_secs, [60, 60, 120, 60]);
    settings = TerminalSettings { extras: original, ..Default::default() };
    prefs.context_chips = false;
    prefs.system_browser = true;
    prefs.write(&mut settings);
    assert_eq!(
        settings.extras["systemManagerDockerListRefreshInterval"],
        120
    );
    assert_eq!(settings.extras["contextChipsEnabled"], false);
    assert_eq!(settings.extras["linkBrowser"], "system");
    assert_eq!(settings.extras["hibernateReplayChunkBytes"], 8192);
    assert_eq!(TerminalPanelPreferences::read(&settings), prefs);
    prefs.system_browser = false;
    prefs.write(&mut settings);
    assert_eq!(settings.extras["linkBrowser"], "netcatty");
}
