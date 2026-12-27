//! Desktop sound and recorder audio share the decoded remote samples. Speaker
//! volume affects the audible output independently of the captured audio track.
use super::recording::media_command;
use bytes::Bytes;
use std::{
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    process::Stdio,
    sync::mpsc::{self, SyncSender},
    time::Instant,
};

pub(super) struct Speaker(Option<SyncSender<Bytes>>);
impl Default for Speaker {
    fn default() -> Self {
        Self(None)
    }
}
impl Speaker {
    pub fn push(&mut self, pcm: &Bytes, volume: f32) {
        if volume <= 0. {
            return;
        }
        let sender = self.0.get_or_insert_with(|| {
            let (tx, rx) = mpsc::sync_channel::<Bytes>(16);
            std::thread::spawn(move || {
                let Ok(mut child) = media_command("ffplay")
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
                if let Some(mut pipe) = child.stdin.take() {
                    while let Ok(bytes) = rx.recv() {
                        if pipe.write_all(&bytes).is_err() {
                            break;
                        }
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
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
