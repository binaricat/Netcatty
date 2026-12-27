use super::*;
use tokio::io::AsyncWriteExt;
use zmodem2::Receiver;

pub(in crate::runtime::terminal_runtime) mod sentry;

pub(crate) struct Download {
    pub selection: oneshot::Sender<Option<PathBuf>>,
    pub cancel: CancellationToken,
    pub progress: watch::Receiver<Progress>,
    pub result: tokio::task::JoinHandle<anyhow::Result<Vec<String>>>,
}

pub(in crate::runtime::terminal_runtime) async fn start(
    adapter: &Arc<LiveTerminalAdapter>,
    source: &Arc<dyn TerminalTransport>,
    closed: &CancellationToken,
    wire: Bytes,
) -> anyhow::Result<Download> {
    let mut receiver = Receiver::new()?;
    receiver.set_manual_file_accept(true);
    let stop = closed.child_token();
    let (id, incoming) = reserve(adapter, source, stop.clone())?;
    let initial = async {
        let Action::WriteWire(reply) = receiver.poll() else {
            bail!("ZMODEM receiver has no handshake")
        };
        let len = reply.len();
        source.write_file_transfer(pty_wire(reply)).await?;
        receiver.wire_written(len);
        Ok(())
    };
    if let Err(error) = tokio::select! {
        biased;
        _ = closed.cancelled() => Err(anyhow!("ZMODEM connection closed")),
        result = initial => result,
    } {
        release(adapter, id);
        return Err(error);
    }

    let (selection, directory) = oneshot::channel();
    let (progress, progress_rx) = watch::channel(Progress::default());
    let source = Arc::clone(source);
    let owner = Arc::clone(adapter);
    let cancel = stop.clone();
    let closed = closed.clone();
    let result = adapter.tokio.spawn(async move {
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(anyhow!("ZMODEM transfer cancelled")),
            result = receive(&mut receiver, source.as_ref(), incoming, wire, directory, progress) => result,
        };
        let peer_cancelled = result.as_ref().err().is_some_and(|error| {
            matches!(error.downcast_ref(), Some(netcatty_transport::TransportError::Cancelled))
        });
        if result.is_err() && !peer_cancelled && !closed.is_cancelled() {
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                receiver.abort()?;
                if let Action::WriteWire(data) = receiver.poll() {
                    source.write_file_transfer(Bytes::copy_from_slice(data)).await?;
                }
                Ok::<_, anyhow::Error>(())
            }).await;
        }
        release(&owner, id);
        result
    });
    Ok(Download {
        selection,
        cancel,
        progress: progress_rx,
        result,
    })
}

struct StagedFile {
    path: tempfile::NamedTempFile,
    file: tokio::fs::File,
    started: tokio::time::Instant,
}

fn filename(name: &[u8]) -> anyhow::Result<String> {
    let decoded = String::from_utf8_lossy(name);
    let name = Path::new(decoded.as_ref())
        .file_name()
        .and_then(|name| name.to_str())
        .context("Invalid ZMODEM file name")?;
    if !matches!(name, "" | "." | "..") && !name.contains('\0') {
        return Ok(name.to_owned());
    }
    bail!("Invalid ZMODEM file name")
}

async fn receive(
    receiver: &mut Receiver,
    transport: &dyn TerminalTransport,
    mut incoming: mpsc::Receiver<Chunk>,
    mut wire: Bytes,
    mut selection: oneshot::Receiver<Option<PathBuf>>,
    status: watch::Sender<Progress>,
) -> anyhow::Result<Vec<String>> {
    let mut current: Option<StagedFile> = None;
    let mut directory = None;
    let mut completed = Vec::new();
    let mut progress = Progress::default();
    let mut display = None;
    let mut finished = false;
    let mut timeouts = 0;
    let mut cancel_count = 0;
    loop {
        match receiver.poll() {
            Action::WriteWire(data) => {
                let written = data.len();
                transport.write_file_transfer(pty_wire(data)).await?;
                receiver.wire_written(written);
            }
            Action::Event(Event::FileStarted(info)) => {
                let name = filename(info.name)?;
                let size = info.size.map(|p| u64::from(p.get())).unwrap_or_default();
                if directory.is_none() {
                    finish_display(&mut display, Bytes::new());
                    directory = Some(
                        wait_for_directory(&mut selection, &mut incoming, &mut cancel_count)
                            .await?,
                    );
                }
                let directory = directory.as_ref().context("ZMODEM transfer cancelled")?;
                let path = tempfile::NamedTempFile::new_in(directory)?;
                let file = tokio::fs::File::from_std(path.reopen()?);
                current = Some(StagedFile {
                    path,
                    file,
                    started: tokio::time::Instant::now(),
                });
                progress = Progress {
                    name,
                    total: size,
                    ..Progress::default()
                };
                status.send_replace(progress.clone());
                receiver.accept_file_at(0)?;
            }
            Action::WriteFile(data) => {
                let current = current.as_mut().context("Missing ZMODEM file offer")?;
                current.file.write_all(data).await?;
                let written = data.len();
                progress.done += written as u64;
                let elapsed = current.started.elapsed().as_secs_f64();
                if elapsed >= 0.1 {
                    progress.bytes_per_second = (progress.done as f64 / elapsed).round() as u64;
                }
                status.send_replace(progress.clone());
                receiver.file_written(written)?;
            }
            Action::Event(Event::FileCompleted) => {
                let StagedFile { path, mut file, .. } =
                    current.take().context("Missing ZMODEM file")?;
                file.flush().await?;
                drop(file);
                let directory = directory
                    .as_deref()
                    .context("Missing ZMODEM download directory")?;
                let name = publish(path, directory, &progress.name)?;
                completed.push(name);
            }
            Action::Event(Event::SessionCompleted) => finished = true,
            Action::Event(Event::Aborted) => {
                return Err(netcatty_transport::TransportError::Cancelled.into());
            }
            Action::Idle if finished => {
                finish_session(wire, &mut incoming, &mut display).await?;
                return Ok(completed);
            }
            Action::Idle if !wire.is_empty() => {
                let consumed = receiver.submit_wire(&wire)?;
                if consumed == 0 {
                    bail!("ZMODEM receiver did not consume input");
                }
                wire = wire.slice(consumed..);
            }
            Action::Idle => {
                finish_display(&mut display, Bytes::new());
                match tokio::time::timeout(Duration::from_secs(10), incoming.recv()).await {
                    Ok(Some(chunk)) => {
                        if peer_cancelled(&chunk.data, &mut cancel_count) {
                            let _ = chunk.display.send(Bytes::new());
                            return Err(netcatty_transport::TransportError::Cancelled.into());
                        }
                        wire = chunk.data;
                        display = Some(chunk.display);
                        timeouts = 0;
                    }
                    Ok(None) => bail!("ZMODEM connection closed"),
                    Err(_) => {
                        timeouts += 1;
                        if timeouts > 3 {
                            bail!("ZMODEM sender stopped responding");
                        }
                        receiver.timeout()?;
                    }
                }
            }
            _ => bail!("Unexpected ZMODEM receiver state"),
        }
    }
}

async fn wait_for_directory(
    selection: &mut oneshot::Receiver<Option<PathBuf>>,
    incoming: &mut mpsc::Receiver<Chunk>,
    cancel_count: &mut usize,
) -> anyhow::Result<PathBuf> {
    loop {
        tokio::select! {
            biased;
            picked = &mut *selection => return picked.ok().flatten().context("ZMODEM transfer cancelled"),
            chunk = incoming.recv() => {
                let chunk = chunk.context("ZMODEM connection closed")?;
                // The first offer already belongs to the receiver. Before ZRPOS,
                // the peer can repeat it or cancel. Keep the terminal pump running
                // so it can deliver an exit even while the picker is open.
                let cancelled = peer_cancelled(&chunk.data, cancel_count);
                let _ = chunk.display.send(Bytes::new());
                if cancelled {
                    return Err(netcatty_transport::TransportError::Cancelled.into());
                }
            }
        }
    }
}

fn peer_cancelled(bytes: &[u8], consecutive: &mut usize) -> bool {
    for &byte in bytes {
        *consecutive = if byte == 0x18 { *consecutive + 1 } else { 0 };
        if *consecutive == 5 {
            return true;
        }
    }
    false
}

fn finish_display(display: &mut Option<oneshot::Sender<Bytes>>, text: Bytes) {
    if let Some(reply) = display.take() {
        let _ = reply.send(text);
    }
}

async fn finish_session(
    mut wire: Bytes,
    incoming: &mut mpsc::Receiver<Chunk>,
    display: &mut Option<oneshot::Sender<Bytes>>,
) -> anyhow::Result<()> {
    // The hex header parser consumes the checksum before the CR/LF. The peer
    // then sends two O bytes, possibly in different reads, before shell output.
    let mut trailer = true;
    let mut expected = 2;
    loop {
        for (offset, &byte) in wire.iter().enumerate() {
            match byte {
                b'\r' | b'\n' | 0x8a | 0x11 if trailer => continue,
                b'O' => {
                    trailer = false;
                    expected -= 1;
                    if expected == 0 {
                        finish_display(display, wire.slice(offset + 1..));
                        return Ok(());
                    }
                }
                _ => {
                    let text = if expected == 1 {
                        let mut text = vec![b'O'];
                        text.extend_from_slice(&wire[offset..]);
                        Bytes::from(text)
                    } else {
                        wire.slice(offset..)
                    };
                    finish_display(display, text);
                    return Ok(());
                }
            }
        }
        finish_display(display, Bytes::new());
        let chunk = tokio::time::timeout(Duration::from_secs(10), incoming.recv())
            .await?
            .context("ZMODEM connection closed before final acknowledgement")?;
        wire = chunk.data;
        *display = Some(chunk.display);
    }
}
