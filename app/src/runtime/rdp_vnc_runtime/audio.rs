//! Desktop sound and recorder audio share the decoded remote samples. Speaker
//! volume affects the audible output independently of the captured audio track.
use super::recording::media_command;
use bytes::Bytes;
use parking_lot::Mutex;
use std::{
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    process::{Child, Stdio},
    sync::{
        mpsc::{self, SyncSender},
        Arc,
    },
    time::Instant,
};

#[derive(Default)]
struct Player {
    child: Option<Child>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Speaker {
    sender: Option<SyncSender<Bytes>>,
    player: Arc<Mutex<Player>>,
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // Closing the sender alone cannot interrupt a blocked pipe write.
        let mut player = self.player.lock();
        player.closed = true;
        if let Some(child) = &mut player.child {
            let _ = child.kill();
        }
    }
}
impl Speaker {
    pub fn push(&mut self, pcm: &Bytes, volume: f32) {
        if volume <= 0. {
            return;
        }
        let sender = self.sender.get_or_insert_with(|| {
            let player = self.player.clone();
            let (tx, rx) = mpsc::sync_channel::<Bytes>(16);
            std::thread::spawn(move || {
                let Ok(child) = media_command("ffplay")
                    .args([
                        "-v",
                        "error",
                        "-nostats",
                        "-nodisp",
                        "-autoexit",
                        "-probesize",
                        "32",
                        "-analyzeduration",
                        "0",
                        "-f",
                        "s16le",
                        "-ar",
                        "48000",
                        "-ch_layout",
                        "stereo",
                        "-i",
                        "pipe:0",
                    ])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return;
                };
                play(child, player, rx);
            });
            tx
        });
        let samples = if volume >= 1. {
            pcm.clone()
        } else {
            let mut out = Vec::with_capacity(pcm.len());
            for pair in pcm.chunks_exact(2) {
                let s = i16::from_le_bytes([pair[0], pair[1]]);
                out.extend_from_slice(&((s as f32 * volume) as i16).to_le_bytes());
            }
            Bytes::from(out)
        };
        let _ = sender.try_send(samples);
    }
}

fn play(mut child: Child, player: Arc<Mutex<Player>>, rx: mpsc::Receiver<Bytes>) {
    let mut pipe = child.stdin.take().expect("piped input");
    let mut state = player.lock();
    // The session can close while ffplay is still starting.
    if !state.closed {
        state.child = Some(child);
        drop(state);
        while let Ok(bytes) = rx.recv() {
            if pipe.write_all(&bytes).is_err() {
                break;
            }
        }
        child = player.lock().child.take().unwrap();
    }
    drop(pipe);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dropping_speaker_interrupts_a_player_that_never_reads() {
    #[cfg(windows)]
    let mut command = std::process::Command::new("powershell.exe");
    #[cfg(windows)]
    command.args(["-NoProfile", "-Command", "Start-Sleep 10"]);
    #[cfg(unix)]
    let mut command = std::process::Command::new("sleep");
    #[cfg(unix)]
    command.arg("10");
    let child = command
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::sync_channel(0);
    let speaker = Speaker {
        sender: Some(tx),
        player: Default::default(),
    };
    let player = speaker.player.clone();
    let (done, stopped) = mpsc::channel();
    std::thread::spawn(move || {
        play(child, player, rx);
        let _ = done.send(());
    });
    // Rendezvous ensures the worker has taken a buffer larger than the pipe.
    speaker
        .sender
        .as_ref()
        .unwrap()
        .send(vec![0; 4 * 1024 * 1024].into())
        .unwrap();
    drop(speaker);
    stopped
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
}

pub(super) struct Spool {
    file: Option<tempfile::NamedTempFile>,
    end: u64,
    started: Instant,
}
impl Spool {
    pub fn new(started: Instant) -> Self {
        Self {
            file: None,
            end: 0,
            started,
        }
    }
    pub fn append(&mut self, dir: &Path, now: Instant, data: &Bytes) -> io::Result<()> {
        const PER_SECOND: u64 = 48000 * 4;
        if data.is_empty() {
            return Ok(());
        }
        if self.file.is_none() {
            self.file = Some(
                tempfile::Builder::new()
                    .prefix(".audio-")
                    .tempfile_in(dir)?,
            );
        }
        let f = self.file.as_mut().unwrap();
        let frames =
            (now.saturating_duration_since(self.started).as_secs_f64() * 48000.).round() as u64;
        let at = frames.saturating_mul(4);
        // Consecutive packets are contiguous; insert silence after a real gap.
        if self.end == 0 || at > self.end.saturating_add(PER_SECOND / 5) {
            f.seek(SeekFrom::Start(at))?;
            self.end = at;
        }
        f.write_all(data)?;
        self.end = self.end.saturating_add(data.len() as u64);
        Ok(())
    }
    pub fn mux(&mut self, video: &Path, dir: &Path) -> io::Result<Option<tempfile::TempPath>> {
        let Some(audio) = self.file.as_mut() else {
            return Ok(None);
        };
        audio.flush()?;
        let mixed = tempfile::Builder::new()
            .prefix(".mixed-")
            .tempfile_in(dir)?
            .into_temp_path();
        let out = media_command("ffmpeg")
            .args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
            .arg(video)
            .args(["-f", "s16le", "-ar", "48000", "-ch_layout", "stereo", "-i"])
            .arg(audio.path())
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                "libopus",
                "-b:a",
                "96k",
                "-af",
                "apad",
                "-shortest",
                "-f",
                "webm",
            ])
            .arg(&mixed)
            .output()?;
        if !out.status.success() {
            return Err(io::Error::other(format!(
                "Could not write the recording's audio track: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(Some(mixed))
    }
}
