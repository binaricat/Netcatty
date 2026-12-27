use super::{FilePanelEndpoint, VecDeque};

const LIMIT: usize = 32;

/// Only confirmed remote directories enter this pane's history. The full
/// endpoint comparison keeps distinct accounts and elevated routes separate.
#[derive(Default)]
pub(super) struct EndpointPaths(VecDeque<(FilePanelEndpoint, String)>);

impl EndpointPaths {
    pub(super) fn remember(&mut self, endpoint: &FilePanelEndpoint, path: &str) {
        if path.is_empty() {
            return;
        }
        if let Some(index) = self.0.iter().position(|(key, _)| key == endpoint) {
            self.0.remove(index);
        } else if self.0.len() == LIMIT {
            self.0.pop_front();
        }
        self.0.push_back((endpoint.clone(), path.to_owned()));
    }

    pub(super) fn recall(&mut self, endpoint: &FilePanelEndpoint) -> Option<String> {
        let index = self.0.iter().position(|(key, _)| key == endpoint)?;
        let entry = self.0.remove(index)?;
        let path = entry.1.clone();
        self.0.push_back(entry);
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::models::{SftpFileProtocol, settings::SessionNetworkTarget};

    fn endpoint(port: u16) -> FilePanelEndpoint {
        FilePanelEndpoint {
            host_id: "work".into(),
            protocol: "ssh".into(),
            target: SessionNetworkTarget {
                hostname: "work.example".into(),
                username: "user".into(),
                port: Some(port),
            },
            identity_id: None,
            sudo: None,
            file_protocol: SftpFileProtocol::Auto,
        }
    }

    #[test]
    fn sidebar_paths_promote_on_read_and_replace_without_evicting_another_endpoint() {
        let mut paths = EndpointPaths::default();
        for port in 1..=32 {
            paths.remember(&endpoint(port), &format!("/work/{port}"));
        }
        assert_eq!(paths.recall(&endpoint(1)).as_deref(), Some("/work/1"));
        paths.remember(&endpoint(2), "/updated");
        paths.remember(&endpoint(2), "");
        paths.remember(&endpoint(33), "/latest");
        assert_eq!(paths.0.len(), 32);
        assert_eq!(paths.recall(&endpoint(3)), None);
        assert_eq!(paths.recall(&endpoint(1)).as_deref(), Some("/work/1"));
        assert_eq!(paths.recall(&endpoint(2)).as_deref(), Some("/updated"));
    }

    #[test]
    fn sidebar_paths_are_scoped_to_the_account_route_and_terminal() {
        let mut paths = EndpointPaths::default();
        let key = endpoint(22);
        paths.remember(&key, "/private");
        let mut other = key.clone();
        other.target.username = "second".into();
        assert_eq!(paths.recall(&other), None);
        paths.remember(&other, "/second");
        assert_eq!(paths.recall(&key).as_deref(), Some("/private"));
        assert_eq!(
            paths.recall(&FilePanelEndpoint {
                sudo: Some(true),
                ..key.clone()
            }),
            None
        );
        assert_eq!(
            paths.recall(&FilePanelEndpoint {
                file_protocol: SftpFileProtocol::Scp,
                ..key.clone()
            }),
            None
        );
        assert_eq!(EndpointPaths::default().recall(&key), None);
    }
}
