use super::{KeychainAction, KeychainAside, KeychainState};

/// The Electron panel stack stores records. Keep only their IDs and the
/// original form revision so a refresh can't retarget an edit by row index.
#[derive(Debug, Clone)]
pub(crate) enum ExportParent {
    Export(String),
    View(String),
    Edit(String),
    Identity(Option<String>, u64),
    New(KeychainAside, u64),
}

impl ExportParent {
    fn resolve(&self, state: &KeychainState) -> Option<(KeychainAside, Option<u64>)> {
        use KeychainAside as Panel;
        let key = |id: &str| state.keys.iter().position(|k| k.id == id);
        Some(match self {
            Self::Export(id) => (Panel::ExportToHost(key(id)?), None),
            Self::View(id) => (Panel::ViewPublic(key(id)?), None),
            Self::Edit(id) => (Panel::Edit(key(id)?), None),
            Self::Identity(id, rev) => {
                let index = match id {
                    Some(id) => Some(state.identities.iter().position(|item| item.id == *id)?),
                    None => None,
                };
                (Panel::Identity(index), Some(*rev))
            }
            Self::New(panel, rev) => (*panel, Some(*rev)),
        })
    }
}

impl KeychainState {
    pub(super) fn input_revision(&self) -> u64 {
        self.restored_revision.unwrap_or(self.form_rev)
    }

    pub(super) fn remember_export_parent(&mut self) {
        use KeychainAside as Panel;
        let rev = self.input_revision();
        let key = |i: usize| self.keys.get(i).map(|item| item.id.clone());
        let parent = match self.aside {
            Some(Panel::ExportToHost(i)) => key(i).map(ExportParent::Export),
            Some(Panel::ViewPublic(i)) => key(i).map(ExportParent::View),
            Some(Panel::Edit(i)) => key(i).map(ExportParent::Edit),
            Some(Panel::Identity(Some(i))) => self.identities.get(i)
                .map(|item| ExportParent::Identity(Some(item.id.clone()), rev)),
            Some(Panel::Identity(None)) => Some(ExportParent::Identity(None, rev)),
            Some(panel) => Some(ExportParent::New(panel, rev)),
            None => None,
        };
        self.export_history.extend(parent);
    }

    pub(super) fn export_back_action(&self) -> Option<KeychainAction> {
        if !matches!(self.aside, Some(KeychainAside::ExportToHost(_))) {
            return None;
        }
        let (panel, _) = self.export_history.iter().rev().find_map(|p| p.resolve(self))?;
        Some(match panel {
            // Rehydrate the private key through the shell's normal edit path.
            KeychainAside::Edit(_) => KeychainAction::OpenAside(panel),
            _ => KeychainAction::BackFromExport,
        })
    }

    pub(super) fn back_from_export(&mut self) {
        if !matches!(self.aside, Some(KeychainAside::ExportToHost(_))) {
            return;
        }
        while let Some(parent) = self.export_history.pop() {
            if let Some((panel, rev)) = parent.resolve(self) {
                self.aside = Some(panel);
                self.restored_revision = rev;
                self.form_rev = self.form_rev.wrapping_add(1);
                self.export_picker = None;
                return;
            }
        }
    }
}
