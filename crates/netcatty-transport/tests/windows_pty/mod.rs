use netcatty_transport::local_pty::LocalPtyTransport;
use netcatty_transport::traits::TerminalTransport;
use netcatty_transport::types::{LocalPtyConfig, TransportEvent};
use std::{path::PathBuf, time::Duration};

pub async fn launch(root: &std::path::Path) -> LocalPtyTransport {
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let pty = LocalPtyTransport::spawn_local_session(LocalPtyConfig {
        session_id: "live-local".into(),
        program: Some(shell.display().to_string()),
        args: vec!["-NoProfile".into()],
        cwd: Some(root.to_owned()),
        env: [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TMP",
            "TEMP",
            "XDG_CONFIG_HOME",
        ]
        .into_iter()
        .map(|key| (key.into(), root.display().to_string()))
        .chain(std::iter::once((
            "PSModuleAnalysisCachePath".into(),
            root.join("ModuleAnalysisCache").display().to_string(),
        )))
        .collect(),
        ..Default::default()
    })
    .expect("spawn Windows local PTY");
    let rx = pty.events();
    // Stand in for the terminal engine during ConPTY's inherit-cursor handshake.
    tokio::time::timeout(Duration::from_secs(4), async {
        let mut output = Vec::new();
        while let Ok(event) = rx.recv().await {
            if let TransportEvent::Output(bytes) = event {
                output.extend_from_slice(&bytes);
                if output.windows(4).any(|w| w == b"\x1b[6n") {
                    pty.write("\x1b[1;1R".into()).await.unwrap();
                    return;
                }
            }
        }
        panic!("ConPTY closed before cursor request");
    })
    .await
    .expect("ConPTY cursor request");
    pty
}
