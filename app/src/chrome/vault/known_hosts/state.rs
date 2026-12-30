use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsTab {
    SshKeys,
    RemoteDesktopCerts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsSortMode {
    Manual,
    Az,
    Za,
    Newest,
    Oldest,
}

impl KnownHostsSortMode {
    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Manual => IconName::GripVertical,
            Self::Az => IconName::ArrowDownAZ,
            Self::Newest => IconName::Calendar,
            Self::Oldest => IconName::CalendarClock,
            Self::Za => IconName::ArrowUpZA,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct KnownHostItem {
    pub id: String,
    pub hostname: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub discovered_at: i64,
    pub order: Option<i64>,
    pub converted_to_host_id: Option<String>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RdCertItem {
    pub details: CertificateDetails,
    pub id: String,
    pub hostname: String,
    pub port: u16,
    pub subject: String,
    pub sha256: String,
    pub expires: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingKnownHostDelete {
    SshHost(String),
    RdCert(String),
    ClearAllRdCerts,
}

#[derive(Debug, Clone)]
pub struct KnownHostsState {
    pub active_tab: KnownHostsTab,
    pub list_mode: bool,
    pub ssh_hosts: Vec<KnownHostItem>,
    pub rd_certs: Vec<RdCertItem>,
    /// Live certificate rows are device trust, not editable vault data.
    pub cert_revision: Option<uuid::Uuid>,
    pub cert_menu: Option<(String, Point<Pixels>)>,
    pub copied_cert: Option<(String, uuid::Uuid)>,
    pub inspecting: Option<(String, [FocusHandle; 5])>,
    pub active_host_ids: Option<HashSet<String>>,
    pub pending_delete: Option<PendingKnownHostDelete>,
    pub is_scanning: bool,
    pub notice: Option<String>,
    pub search_query: String,
    pub sort_mode: KnownHostsSortMode,
    pub search_rev: u64,
    pub ssh_scroll: UniformListScrollHandle,
    pub cert_scroll: UniformListScrollHandle,
}

impl Default for KnownHostsState {
    fn default() -> Self {
        Self {
            active_tab: KnownHostsTab::SshKeys,
            list_mode: false,
            ssh_hosts: Vec::new(),
            rd_certs: Vec::new(),
            cert_revision: None,
            cert_menu: None,
            copied_cert: None,
            inspecting: None,
            active_host_ids: None,
            pending_delete: None,
            is_scanning: false,
            notice: None,
            search_query: String::new(),
            sort_mode: KnownHostsSortMode::Manual,
            search_rev: 0,
            ssh_scroll: UniformListScrollHandle::new(),
            cert_scroll: UniformListScrollHandle::new(),
        }
    }
}

impl KnownHostsState {
    pub fn set_active_host_ids<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) {
        self.active_host_ids = Some(ids.into_iter().map(ToOwned::to_owned).collect());
    }

    pub fn is_converted(&self, item: &KnownHostItem) -> bool {
        let Some(host_id) = item
            .converted_to_host_id
            .as_deref()
            .filter(|id| !id.is_empty())
        else {
            return false;
        };
        match &self.active_host_ids {
            Some(active) => active.contains(host_id),
            None => true,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum KnownHostsAction {
    SelectTab(KnownHostsTab),
    ToggleListMode,
    SetSortMode(KnownHostsSortMode),
    ReorderSsh {
        source: String,
        target: String,
        after: bool,
    },
    CycleSearchFilter,
    SetSearchQuery(String),
    ClearSearch,
    ImportOpenSshKnownHosts,
    ImportFile,
    ConvertToHost(String),
    RequestDeleteSshHost(String),
    RequestDeleteRdCert(String),
    CertificateMenu(Option<(String, Point<Pixels>)>),
    CopyCertificate(String),
    Inspect(Option<(String, [FocusHandle; 5])>),
    RequestClearAllRdCerts,
    CancelDelete,
    DeleteSshHost(String),
    DeleteRdCert(String),
    ClearAllRdCerts,
}

impl KnownHostsState {
    pub fn apply(&mut self, action: KnownHostsAction) -> Option<(String, u16)> {
        self.cert_menu = None;
        match action {
            KnownHostsAction::CertificateMenu(menu) => {
                self.cert_menu = menu.filter(|(id, _)| self.rd_certs.iter().any(|c| c.id == *id));
                None
            }
            KnownHostsAction::CopyCertificate(_) => None,
            KnownHostsAction::SelectTab(t) => {
                self.inspecting = None;
                self.active_tab = t;
                None
            }
            KnownHostsAction::Inspect(id) => {
                self.inspecting = id.filter(|(id, _)| self.rd_certs.iter().any(|c| c.id == *id));
                None
            }
            KnownHostsAction::ToggleListMode => {
                self.list_mode = !self.list_mode;
                None
            }
            KnownHostsAction::ReorderSsh { .. } => None, // persisted against the full vault by the shell
            KnownHostsAction::SetSortMode(mode) => {
                self.sort_mode = mode;
                None
            }
            KnownHostsAction::CycleSearchFilter => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
                None
            }
            KnownHostsAction::SetSearchQuery(q) => {
                self.search_query = q;
                None
            }
            KnownHostsAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
                None
            }
            KnownHostsAction::ImportOpenSshKnownHosts | KnownHostsAction::ImportFile => None,
            KnownHostsAction::ConvertToHost(id) => {
                if let Some(item) = self.ssh_hosts.iter().find(|h| h.id == id) {
                    if self.is_converted(item) {
                        return None;
                    }
                    let hostname = item.hostname.clone();
                    let port = item.port;
                    self.notice = Some(format!("Converted {hostname}:{port} to a Vault Host.",));
                    return Some((hostname, port));
                }
                None
            }
            KnownHostsAction::RequestDeleteSshHost(id) => {
                if self.ssh_hosts.iter().any(|h| h.id == id) {
                    self.pending_delete = Some(PendingKnownHostDelete::SshHost(id));
                }
                None
            }
            KnownHostsAction::RequestDeleteRdCert(id) => {
                self.inspecting = None;
                if self.rd_certs.iter().any(|c| c.id == id) {
                    self.pending_delete = Some(PendingKnownHostDelete::RdCert(id));
                }
                None
            }
            KnownHostsAction::RequestClearAllRdCerts => {
                if !self.rd_certs.is_empty() {
                    self.pending_delete = Some(PendingKnownHostDelete::ClearAllRdCerts);
                }
                None
            }
            KnownHostsAction::CancelDelete => {
                self.pending_delete = None;
                None
            }
            KnownHostsAction::DeleteSshHost(id) => {
                self.pending_delete = None;
                self.ssh_hosts.retain(|h| h.id != id);
                None
            }
            KnownHostsAction::DeleteRdCert(id) => {
                self.pending_delete = None;
                self.rd_certs.retain(|c| c.id != id);
                None
            }
            KnownHostsAction::ClearAllRdCerts => {
                self.pending_delete = None;
                self.rd_certs.clear();
                self.notice = Some("Cleared all trusted Remote Desktop certificates.".into());
                None
            }
        }
    }
}
