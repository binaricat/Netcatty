//! Strict exact-source-session SFTP resolution (`openSftpForSession`, `11a1-016`).

use super::*;

impl NetcattyShell {
    /// Strict exact-session SFTP resolver (`openSftpForSession`, `11a1-016`).
    /// Fails with `"The requested terminal connection is no longer available"` when the
    /// requested terminal session has closed, changed endpoint, or (under
    /// `reuse_exact_session_only`) has no reusable live transport.
    #[allow(dead_code)]
    pub(crate) fn sftp_ssh_source_for_exact_session(
        &self,
        host: &HostEntry,
        terminal_tab: &str,
        source_session_id: &str,
        require_exact_source_session: bool,
        reuse_exact_session_only: bool,
        cx: &App,
    ) -> Result<
        (
            netcatty_transport::SshConnectConfig,
            Option<Arc<netcatty_transport::ssh::SshClientConnection>>,
            bool,
        ),
        &'static str,
    > {
        const UNAVAILABLE: &str = "The requested terminal connection is no longer available";
        if let Some(reason) = self.host_execution_error(terminal_tab, &host.id)
            .or_else(|| self.session_execution_error(source_session_id, cx))
        {
            return Err(reason);
        }
        let Some((cfg, conn, dedicated)) =
            self.sftp_ssh_source_for_session(host, terminal_tab, Some(source_session_id), cx)
        else {
            return Err(UNAVAILABLE);
        };
        if (require_exact_source_session || reuse_exact_session_only) && conn.is_none() && !dedicated
        {
            return Err(UNAVAILABLE);
        }
        if reuse_exact_session_only && conn.is_none() {
            return Err(UNAVAILABLE);
        }
        Ok((cfg, conn, dedicated))
    }
}
