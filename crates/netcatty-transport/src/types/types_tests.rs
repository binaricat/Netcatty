use super::*;

#[cfg(test)]
mod tests {
    use super::{
        ConnectionProgressEvent, ConnectionStage, advance_monotonic_connection_progress,
        format_chain_hop_address, format_connection_progress_log, resolve_hop_connection_progress,
    };

    #[test]
    fn connection_progress_helpers_match_official_test_specs() {
        // Ported from components/terminal/connectionProgress.test.ts:26-35
        assert_eq!(resolve_hop_connection_progress(1, 1), 90);
        assert_eq!(resolve_hop_connection_progress(1, 2), 50);
        assert_eq!(resolve_hop_connection_progress(2, 2), 90);
        assert_eq!(resolve_hop_connection_progress(0, 1), 10);

        assert_eq!(advance_monotonic_connection_progress(40, 10), 40);
        assert_eq!(advance_monotonic_connection_progress(40, 90), 90);
        assert_eq!(advance_monotonic_connection_progress(5, 5), 5);
        assert_eq!(advance_monotonic_connection_progress(95, 120), 100);
    }

    #[test]
    fn connection_stage_tcp_dial_and_log_formatting_match_official_specs() {
        // Ported from components/terminal/connectionTimeouts.test.ts:103-109
        assert!(!ConnectionStage::Connecting.has_passed_tcp_dial());
        assert!(!ConnectionStage::AuthAttempt.has_passed_tcp_dial());
        assert!(!ConnectionStage::Error.has_passed_tcp_dial());
        assert!(!ConnectionStage::Forwarding.has_passed_tcp_dial());
        assert!(ConnectionStage::TcpConnected.has_passed_tcp_dial());
        assert!(ConnectionStage::Authenticating.has_passed_tcp_dial());
        assert!(ConnectionStage::Authenticated.has_passed_tcp_dial());
        assert!(ConnectionStage::Connected.has_passed_tcp_dial());
        assert!(ConnectionStage::Shell.has_passed_tcp_dial());

        // Ported from electron/bridges/sshBridge/chainProgress.cjs:11
        assert_eq!(format_chain_hop_address("10.0.0.5", 22), "10.0.0.5:22");
        assert_eq!(format_chain_hop_address("10.0.0.5", 0), "10.0.0.5:22");
        assert_eq!(format_chain_hop_address("::1", 2222), "[::1]:2222");
        assert_eq!(format_chain_hop_address("[::1]", 22), "[::1]:22");

        // Ported from createTerminalSessionStarters.ts:673-714
        assert_eq!(
            format_connection_progress_log(1, 1, "10.0.0.5", ConnectionStage::Connecting, None),
            "Connecting to 10.0.0.5..."
        );
        assert_eq!(
            format_connection_progress_log(
                1,
                2,
                "bastion",
                ConnectionStage::TcpConnected,
                None
            ),
            "[1/2] bastion - TCP connected"
        );
        assert_eq!(
            format_connection_progress_log(
                2,
                2,
                "target",
                ConnectionStage::AuthAttempt,
                Some("publickey")
            ),
            "[2/2] target - Trying publickey..."
        );
        assert_eq!(
            format_connection_progress_log(
                1,
                1,
                "target",
                ConnectionStage::AuthAttempt,
                Some("password rejected")
            ),
            "target - ✗ password rejected"
        );
        assert_eq!(
            format_connection_progress_log(
                1,
                1,
                "target",
                ConnectionStage::AuthAttempt,
                Some("waiting for user input...")
            ),
            "target - waiting for user input..."
        );
        assert_eq!(
            format_connection_progress_log(1, 1, "target", ConnectionStage::Shell, None),
            "Opening shell..."
        );

        let ev = ConnectionProgressEvent::new(
            1,
            1,
            "10.0.0.5",
            "10.0.0.5:22",
            ConnectionStage::Connected,
            None,
        );
        assert_eq!(ev.progress_percent, 100);
        assert_eq!(ev.stage.as_str(), "connected");
    }
}

