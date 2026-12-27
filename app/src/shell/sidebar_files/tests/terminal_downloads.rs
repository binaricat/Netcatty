use super::*;
use crate::shell::ui_test_support::zmodem::FileSender;
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Stored};
use netcatty_terminal::{SessionStatus, TerminalSessionEntity};
use netcatty_transport::telnet::{encode_telnet_tx, TelnetProtocol};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

struct TelnetWire {
    stream: TcpStream,
    protocol: TelnetProtocol,
    pending: VecDeque<u8>,
}

impl Read for TelnetWire {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        while self.pending.is_empty() {
            let mut input = [0; 4096];
            let read = self.stream.read(&mut input)?;
            if read == 0 {
                return Ok(0);
            }
            let (data, reply) = self.protocol.process_rx(&input[..read]);
            self.stream.write_all(&reply)?;
            self.pending.extend(data);
        }
        let len = output.len().min(self.pending.len());
        for (target, byte) in output[..len].iter_mut().zip(self.pending.drain(..len)) {
            *target = byte;
        }
        Ok(len)
    }
}

impl Write for TelnetWire {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.stream.write_all(&encode_telnet_tx(input))?;
        Ok(input.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn activate(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    host: Host,
) -> Entity<TerminalSessionEntity> {
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            shell
                .vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(host.clone())
                .unwrap();
            shell.handle_vault_action(VaultAction::ActivateHost(host.id), window, cx);
            let id = shell
                .workspace_controller
                .focused_session_id(&shell.active_tab_id, cx)
                .unwrap();
            shell
                .workspace_controller
                .sessions
                .get_session(&id)
                .unwrap()
        })
    })
}

fn has_staged_prefix(directory: &Path, complete: &Path, original: &Path, expected: &[u8]) -> bool {
    let staged: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path != complete && path != original)
        .collect();
    staged.len() == 1
        && staged[0].file_name().unwrap() != "second.bin"
        && std::fs::read(&staged[0]).is_ok_and(|bytes| bytes == expected)
}

#[::core::prelude::v1::test]
fn native_zmodem_disconnect_retains_the_complete_file_and_discards_the_partial_file() {
    let directory = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let original = directory.path().join("first.bin");
    let completed = directory.path().join("first (1).bin");
    let first = b"the completed file\r\n\0\xff\x18";
    let second: Vec<u8> = (0..8192).map(|index| (index % 251) as u8).collect();
    std::fs::write(&original, b"keep the original").unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, sent_rx) = std::sync::mpsc::channel();
    let (close, close_rx) = std::sync::mpsc::channel();
    let body = second.clone();
    let peer = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        let mut sender = FileSender::new(TelnetWire {
            stream,
            protocol: TelnetProtocol::new("xterm".into(), 80, 24),
            pending: VecDeque::new(),
        });
        assert_eq!(sender.send_file(b"first.bin", first, None), None);
        let sent_bytes = sender.send_file(b"second.bin", &body, Some(1024)).unwrap();
        sent.send(sent_bytes).unwrap();
        close_rx.recv_timeout(Duration::from_secs(12)).unwrap();
        drop(sender);
    });

    let (mut app, shell, mut ui) = window(profile.path());
    let terminal = activate(
        &mut ui,
        &shell,
        Host {
            id: "two-files-sender".into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            label: "Two files sender".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)),
            ..Host::default()
        },
    );
    until(&mut ui, "first file opens the directory chooser", |_| {
        app.did_prompt_for_paths()
    });
    app.simulate_path_prompt_response(|_| Some(vec![directory.path().to_owned()]));
    let sent_bytes = std::cell::Cell::new(None);
    until(
        &mut ui,
        "the first file is published and the second file has staged bytes",
        |_| {
            let Some(count) = sent_bytes.get().or_else(|| sent_rx.try_recv().ok()) else {
                return false;
            };
            sent_bytes.set(Some(count));
            std::fs::read(&completed).is_ok_and(|bytes| bytes == first)
                && has_staged_prefix(directory.path(), &completed, &original, &second[..count])
        },
    );
    close.send(()).unwrap();
    peer.join().unwrap();
    until(&mut ui, "disconnect drops only the incomplete file", |ui| {
        ui.read(|cx| {
            let session = terminal.read(cx);
            session.status == SessionStatus::Disconnected && session.file_upload.is_none()
        }) && std::fs::read_dir(directory.path()).unwrap().count() == 2
    });
    assert_eq!(std::fs::read(original).unwrap(), b"keep the original");
    assert_eq!(std::fs::read(completed).unwrap(), first);
    assert!(!directory.path().join("second.bin").exists());
    app.quit();
}

#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn native_serial_zmodem_download_keeps_the_same_pty_for_terminal_input() {
    struct SerialWire {
        read: Box<dyn Read + Send>,
        write: Box<dyn Write + Send>,
    }
    impl Read for SerialWire {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            self.read.read(output)
        }
    }
    impl Write for SerialWire {
        fn write(&mut self, input: &[u8]) -> io::Result<usize> {
            self.write.write(input)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.write.flush()
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let pty = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let port = pty
        .master
        .tty_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut wire = SerialWire {
        read: pty.master.try_clone_reader().unwrap(),
        write: pty.master.take_writer().unwrap(),
    };
    let (finished, finish_rx) = std::sync::mpsc::channel();
    let bytes: Vec<u8> = (0..4099).map(|index| index as u8).collect();
    let body = bytes.clone();
    let before = b"serial-before-download";
    let after = b"serial-after-download";
    let peer = std::thread::spawn(move || {
        let mut input = [0; b"serial-before-download".len()];
        wire.read_exact(&mut input).unwrap();
        assert_eq!(&input, before);
        let mut sender = FileSender::new(wire);
        assert_eq!(sender.send_file(b"serial-received.bin", &body, None), None);
        let mut wire = sender.finish();
        let mut input = [0; b"serial-after-download".len()];
        wire.read_exact(&mut input).unwrap();
        assert_eq!(&input, after);
        finished.send(()).unwrap();
    });

    let (mut app, shell, mut ui) = window(profile.path());
    let terminal = activate(
        &mut ui,
        &shell,
        Host {
            id: "serial-file-sender".into(),
            hostname: port.clone(),
            label: "Serial file sender".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
            serial_config: Some(
                serde_json::from_value(serde_json::json!({"path": port, "baudRate": 115200}))
                    .unwrap(),
            ),
            ..Host::default()
        },
    );
    until(&mut ui, "native serial terminal opens the real PTY", |ui| {
        ui.read(|cx| terminal.read(cx).status == SessionStatus::Connected)
    });
    let point = ui
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    ui.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
    ui.simulate_input(std::str::from_utf8(before).unwrap());
    until(&mut ui, "serial peer opens the destination picker", |_| {
        app.did_prompt_for_paths()
    });
    app.simulate_path_prompt_response(|_| Some(vec![directory.path().to_owned()]));
    let file = directory.path().join("serial-received.bin");
    until(
        &mut ui,
        "serial download completes on the original PTY",
        |ui| file.is_file() && ui.read(|cx| terminal.read(cx).file_upload.is_none()),
    );
    assert_eq!(std::fs::read(file).unwrap(), bytes);
    ui.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
    ui.simulate_input(std::str::from_utf8(after).unwrap());
    until(
        &mut ui,
        "the same master receives the next terminal input",
        |_| finish_rx.try_recv().is_ok(),
    );
    peer.join().unwrap();
    app.quit();
}
