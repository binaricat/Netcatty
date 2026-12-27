use super::*;
use netcatty_domain::side_panel::{
    SidePanelLayout,
    preset::{PRESET_KEY, decode, encode},
};

impl SettingsRuntime {
    pub(crate) fn panel_preset(&self) -> Result<Option<SidePanelLayout>, DomainError> {
        #[cfg(target_os = "macos")]
        if let Some(raw) = netcatty_domain::FileVaultStore::desktop_panel_preset(&self.root_dir) {
            return Ok(raw?.as_deref().and_then(decode));
        }
        // The settings window and each terminal window own separate envelopes.
        Ok(Self::open_in_dir(self.root_dir.clone())?
            .local_ui::<String>(PRESET_KEY)
            .as_deref()
            .and_then(decode))
    }

    pub(crate) fn save_panel_preset(
        &mut self,
        layout: Option<&SidePanelLayout>,
    ) -> Result<(), DomainError> {
        let raw = layout
            .map(|layout| {
                encode(layout)
                    .ok_or_else(|| DomainError::Storage("Invalid side panel layout".into()))
            })
            .transpose()?;
        #[cfg(target_os = "macos")]
        if netcatty_domain::FileVaultStore::save_desktop_panel_preset(&self.root_dir, raw.clone())?
        {
            return Ok(());
        }
        self.try_update_envelope(|env| {
            if let Some(raw) = raw {
                env.local_ui.insert(PRESET_KEY.to_owned(), raw.into());
            } else {
                env.local_ui.remove(PRESET_KEY);
            }
            Ok(())
        })?;
        Ok(())
    }
}
