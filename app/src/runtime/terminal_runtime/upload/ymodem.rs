//! User-selected YMODEM files share the serial session's existing byte stream.
use super::*;
use netcatty_transport::serial::{
    verify_ymodem_packet, YmodemSender, YmodemSenderPhase, YMODEM_ACK as ACK, YMODEM_CAN as CAN,
    YMODEM_CRC_REQ as CRC, YMODEM_EOT as EOT, YMODEM_NAK as NAK, YMODEM_SOH as SOH,
    YMODEM_STX as STX,
};
use tokio::io::AsyncWriteExt;

pub(crate) enum Selection {
    Send(PathBuf),
    Receive(PathBuf),
}

struct SerialWire<'a> {
    transport: &'a dyn TerminalTransport,
    incoming: mpsc::Receiver<Chunk>,
    bytes: VecDeque<u8>,
}

impl SerialWire<'_> {
    async fn byte(&mut self) -> anyhow::Result<u8> {
        while self.bytes.is_empty() {
            let chunk = tokio::time::timeout(Duration::from_secs(60), self.incoming.recv())
                .await
                .context("YMODEM peer did not respond")?
                .context("Serial connection closed")?;
            self.bytes.extend(&chunk.data);
            let _ = chunk.display.send(Bytes::new());
        }
        Ok(self.bytes.pop_front().unwrap())
    }
    async fn write(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.transport.write_file_transfer(Bytes::copy_from_slice(bytes)).await?;
        Ok(())
    }
    async fn control(&mut self) -> anyhow::Result<u8> {
        loop {
            let byte = self.byte().await?;
            if byte != CAN {
                return Ok(byte);
            }
            match tokio::time::timeout(Duration::from_secs(1), self.byte()).await {
                Ok(Ok(CAN)) => {
                    return Err(anyhow::Error::new(netcatty_transport::TransportError::Cancelled)
                        .context("YMODEM transfer cancelled by peer"));
                }
                Ok(Ok(other)) => self.bytes.push_front(other),
                Ok(Err(error)) => return Err(error),
                Err(_) => {}
            }
        }
    }

    async fn frame(&mut self) -> anyhow::Result<Frame> {
        let header = self.control().await?;
        let len = match header {
            SOH => 128,
            STX => 1024,
            EOT => return Ok(Frame::End),
            _ => bail!("Unexpected YMODEM packet header 0x{header:02x}"),
        };
        let mut packet = Vec::with_capacity(len + 5);
        packet.push(header);
        for _ in 0..len + 4 {
            packet.push(self.byte().await?);
        }
        Ok(match verify_ymodem_packet(&packet) {
            Ok((seq, data)) => Frame::Block(seq, data.to_vec()),
            Err(_) => Frame::Corrupt,
        })
    }
}

enum Frame {
    End,
    Block(u8, Vec<u8>),
    Corrupt,
}

async fn transmit(wire: &mut SerialWire<'_>, path: PathBuf) -> anyhow::Result<Vec<String>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("Invalid file name")?
        .to_owned();
    let metadata = tokio::fs::metadata(&path).await?;
    if !metadata.is_file() {
        bail!("Selected path is not a file");
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let mut sender =
        YmodemSender::new(name.clone(), tokio::fs::read(path).await?).with_modified_time(modified);
    while sender.phase() != YmodemSenderPhase::Completed {
        let byte = wire.control().await?;
        if !matches!(byte, ACK | NAK | CRC) {
            bail!("Unexpected YMODEM control byte 0x{byte:02x}");
        }
        if let Some(out) = sender.on_control_byte(byte)? {
            wire.write(&out).await?;
        }
    }
    Ok(vec![name])
}

fn header(bytes: &[u8]) -> anyhow::Result<Option<(String, u64)>> {
    let split = bytes
        .iter()
        .position(|b| *b == 0)
        .context("Invalid YMODEM file header")?;
    if split == 0 {
        return Ok(None);
    }
    let raw = String::from_utf8_lossy(&bytes[..split]);
    let raw = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    if name.is_empty() || name == "." || name == ".." {
        name = "ymodem-received.bin".into();
    }
    let info = bytes[split + 1..]
        .split(|b| *b == 0)
        .next()
        .unwrap_or_default();
    let digits = std::str::from_utf8(info)?
        .split_ascii_whitespace()
        .next()
        .context("Missing YMODEM file size")?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        bail!("Invalid YMODEM file size");
    }
    let size = digits.parse::<u64>()?;
    Ok(Some((name, size)))
}

async fn receive(wire: &mut SerialWire<'_>, dir: PathBuf) -> anyhow::Result<Vec<String>> {
    if !tokio::fs::metadata(&dir).await?.is_dir() {
        bail!("Select a destination directory");
    }
    let mut files = Vec::new();
    let mut failures = 0;
    loop {
        wire.write(&[CRC]).await?;
        let frame = match wire.frame().await {
            Ok(frame) => frame,
            Err(error) if error.is::<tokio::time::error::Elapsed>() && failures < 9 => {
                failures += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        let header_bytes = match frame {
            Frame::Block(0, data) => data,
            Frame::End => {
                wire.write(&[ACK]).await?;
                continue;
            }
            other => {
                let response = if matches!(other, Frame::Block(255, _)) { ACK } else { NAK };
                wire.write(&[response]).await?;
                failures += 1;
                if failures >= 10 {
                    bail!("Invalid YMODEM header");
                }
                continue;
            }
        };
        failures = 0;
        let parsed = header(&header_bytes)?;
        wire.write(&[ACK]).await?;
        let Some((name, size)) = parsed else {
            return Ok(files);
        };
        let staged = tempfile::NamedTempFile::new_in(&dir)?;
        let mut output = tokio::fs::File::from_std(staged.reopen()?);
        let mut written = 0_u64;
        let mut seq = 1_u8;
        let mut retries = 0;
        wire.write(&[CRC]).await?;
        loop {
            let frame = match wire.frame().await {
                Ok(frame) => frame,
                Err(error) if error.is::<tokio::time::error::Elapsed>() && retries < 10 => {
                    retries += 1;
                    wire.write(&[NAK]).await?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            match frame {
                Frame::End => {
                    wire.write(&[NAK]).await?;
                    if !matches!(wire.frame().await?, Frame::End) {
                        bail!("YMODEM sender did not confirm end of file");
                    }
                    wire.write(&[ACK]).await?;
                    if written != size {
                        bail!("YMODEM file ended before its declared size");
                    }
                    output.flush().await?;
                    drop(output);
                    files.push(publish(staged, &dir, &name)?);
                    break;
                }
                Frame::Block(number, data) if number == seq => {
                    let take = (size - written).min(data.len() as u64) as usize;
                    output.write_all(&data[..take]).await?;
                    written += take as u64;
                    seq = seq.wrapping_add(1);
                    retries = 0;
                    wire.write(&[ACK]).await?;
                }
                Frame::Block(number, _) if number == seq.wrapping_sub(1) => {
                    wire.write(&[ACK]).await?;
                }
                _ => {
                    retries += 1;
                    if retries > 10 {
                        bail!("Too many corrupt or out-of-order YMODEM frames");
                    }
                    wire.write(&[NAK]).await?;
                }
            }
        }
    }
}

impl TerminalSessionManager {
    pub(crate) fn manual_serial_transfer(
        &self,
        id: &str,
        selection: Selection,
    ) -> anyhow::Result<tokio::task::JoinHandle<anyhow::Result<Vec<String>>>> {
        let session = self.sessions.get(id).context("Serial session closed")?;
        if !matches!(session.spec, TerminalLaunchSpec::Serial(_)) {
            bail!("YMODEM requires a serial terminal");
        }
        let adapter = session.adapter.clone();
        let transport = adapter
            .current_transport()
            .context("Serial session closed")?;
        let stop = session.cancel.child_token();
        let closed = session.cancel.clone();
        let (id, rx) = reserve(&adapter, &transport, stop.clone())?;
        Ok(adapter.tokio.clone().spawn(async move {
            let mut wire = SerialWire {
                transport: transport.as_ref(),
                incoming: rx,
                bytes: VecDeque::new(),
            };
            let receiving = matches!(&selection, Selection::Receive(_));
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => Err(anyhow!("YMODEM transfer cancelled")),
                result = async {
                    match selection {
                        Selection::Send(path) => transmit(&mut wire, path).await,
                        Selection::Receive(dir) => receive(&mut wire, dir).await,
                    }
                } => result,
            };
            let peer_cancelled = result.as_ref().err().is_some_and(|error| {
                matches!(error.downcast_ref(), Some(netcatty_transport::TransportError::Cancelled))
            });
            if !closed.is_cancelled() && !peer_cancelled
                && (stop.is_cancelled() || (receiving && result.is_err()))
            {
                let cancel = [CAN, CAN, CAN, CAN, CAN, 8, 8, 8, 8, 8];
                let _ = tokio::time::timeout(Duration::from_secs(2), wire.write(&cancel)).await;
            }
            release(&adapter, id);
            result
        }))
    }
}
