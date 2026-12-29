//! Bounded decode of one local recording; dropping the receiver releases the child.
use super::{recording::media_command, rgba_to_gpui_render_image};
use gpui_kit::RenderImage;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) fn clip_path(root: &Path, id: &str) -> Result<PathBuf, String> {
    let value = uuid::Uuid::parse_str(id).map_err(|_| "Invalid recording identifier.")?;
    if !value.hyphenated().to_string().eq_ignore_ascii_case(id) {
        return Err("Invalid recording identifier.".into());
    }
    let path = root.join("recordings").join(format!("{id}.webm"));
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err("Invalid recording file.".into());
    }
    Ok(path)
}

/// Only playback and export may fall back to Electron. Keep clip_path native
/// for callers that stage files for removal.
pub(crate) fn read_path(root: &Path, log: &str, id: &str, poster: bool, unlocked: Option<&netcatty_domain::AppLockVerifier>) -> Result<PathBuf, String> {
    let mut path = clip_path(root, id)?;
    if poster {
        path.set_extension("jpg");
    }
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    if matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        if let Some(original) = netcatty_domain::FileVaultStore::desktop_recording(root, log, id, poster, unlocked) {
            return Ok(original);
        }
    }
    Ok(path)
}

pub(crate) enum Decoded {
    Frame(u64, Arc<RenderImage>),
    End,
    Missing,
    Error(String),
}

pub(crate) fn start(
    path: PathBuf,
    from: u64,
    play: bool,
    audio: bool,
) -> async_channel::Receiver<Decoded> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        if !path.exists() {
            let _ = tx.send_blocking(Decoded::Missing);
            return;
        }
        if let Err(e) = decode(&path, from, play, audio, &tx) {
            let _ = tx.send_blocking(Decoded::Error(e.to_string()));
        }
    });
    rx
}

fn decode(
    path: &Path,
    from: u64,
    play: bool,
    audio: bool,
    tx: &async_channel::Sender<Decoded>,
) -> io::Result<()> {
    // The decoded image is bounded even when a clip's saved metadata is absent.
    // Keep the raster aspect from the actual container; imported WebMs may differ.
    let probe = media_command("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-f",
            "matroska",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
        ])
        .arg(path)
        .output()?;
    let dimensions = String::from_utf8_lossy(&probe.stdout);
    let (width, height) = dimensions
        .trim()
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(|| io::Error::other("No playable video track."))?;
    let scale = 1f64
        .min(1280. / f64::from(width))
        .min(720. / f64::from(height));
    let (w, h) = (
        (f64::from(width) * scale).round().max(1.) as u32,
        (f64::from(height) * scale).round().max(1.) as u32,
    );
    let mut child = media_command("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-ss",
            &format!("{:.3}", from as f64 / 1000.),
            "-protocol_whitelist",
            "file,pipe",
            "-f",
            "matroska",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            &format!("fps=10:round=up,scale={w}:{h}"),
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut sound = if play && audio {
        match media_command("ffplay")
            .args([
                "-v",
                "error",
                "-nostats",
                "-nodisp",
                "-autoexit",
                "-vn",
                "-ss",
                &format!("{:.3}", from as f64 / 1000.),
                "-protocol_whitelist",
                "file,pipe",
                "-f",
                "matroska",
                "-i",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(handle) => Some(handle),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::other(format!(
                    "Could not open the recording's audio player: {e}"
                )));
            }
        }
    } else {
        None
    };
    let mut stdout = child.stdout.take().expect("piped output");
    let mut frame = vec![0; w as usize * h as usize * 4];
    let mut frames = 0u64;
    let start = Instant::now();
    let result = loop {
        if tx.is_closed() {
            break Ok(());
        }
        match stdout.read_exact(&mut frame) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                break if frames == 0 {
                    Err(io::Error::other("The selected frame could not be read."))
                } else {
                    Ok(())
                }
            }
            Err(e) => break Err(e),
        }
        let elapsed = frames.saturating_mul(100);
        std::thread::sleep(
            (start + Duration::from_millis(elapsed)).saturating_duration_since(Instant::now()),
        );
        let Some(image) = rgba_to_gpui_render_image(w, h, &frame) else {
            break Err(io::Error::other("Invalid decoded frame."));
        };
        if tx
            .send_blocking(Decoded::Frame(
                from.saturating_add(elapsed),
                Arc::new(image),
            ))
            .is_err()
        {
            break Ok(());
        }
        frames += 1;
        if !play {
            break Ok(());
        }
    };
    drop(stdout);
    if let Some(handle) = sound.as_mut() {
        let _ = handle.kill();
        let _ = handle.wait();
    }
    let _ = child.kill();
    let _ = child.wait();
    if result.is_ok() {
        let _ = tx.send_blocking(Decoded::End);
    }
    result
}
