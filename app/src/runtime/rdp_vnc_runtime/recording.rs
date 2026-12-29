//! Encode the composited desktop at a fixed cadence without stopping transport
//! input when the encoder is busy. Publish only complete, seekable WebM clips.
use super::TransportError;
use image::{
    imageops::{replace, resize, FilterType},
    Rgba, RgbaImage,
};
use netcatty_rdp_core::{aspect_fit, recording_rate, recording_size};
use parking_lot::{Condvar, Mutex};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        mpsc::{self, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct RecordingSummary {
    pub output_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames_written: u64,
    pub duration_secs: f32,
    pub started_ms: i64,
    pub bytes: u64,
    pub has_thumbnail: bool,
    pub has_audio: bool,
}
type EndResult = Result<RecordingSummary, TransportError>;
pub type RecordingListener = Box<dyn FnOnce(&EndResult) + Send + 'static>;

pub(crate) fn media_command(tool: &str) -> Command {
    let executable = if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    };
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let target = format!("{platform}-{arch}");
    let packaged = std::env::current_exe().ok().and_then(|exe| {
        let base = exe.parent()?;
        let dirs = [
            base.join("../Resources"),
            base.join("resources"),
            base.join("../share/netcatty/resources"),
        ];
        dirs.into_iter()
            .map(|r| r.join("media").join(&target).join(&executable))
            .find(|p| p.is_file())
    });
    let binary = packaged
        .or_else(|| {
            cfg!(debug_assertions)
                .then(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../resources/media")
                        .join(&target)
                        .join(&executable)
                })
                .filter(|p| p.is_file())
        })
        .or_else(|| {
            if cfg!(target_os = "macos") {
                ["/opt/homebrew/bin", "/usr/local/bin"]
                    .iter()
                    .map(|d| Path::new(d).join(&executable))
                    .find(|p| p.is_file())
            } else {
                None
            }
        })
        .unwrap_or_else(|| PathBuf::from(executable));
    let cmd = Command::new(binary);
    #[cfg(windows)]
    let cmd = {
        let mut cmd = cmd;
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        cmd
    };
    cmd
}

pub(crate) fn supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        ["ffmpeg", "ffprobe"].iter().all(|tool| {
            let cmd = media_command(tool);
            let program = Path::new(cmd.get_program());
            if program.is_absolute() {
                return program.is_file();
            }
            std::env::var_os("PATH").is_some_and(|paths| {
                std::env::split_paths(&paths).any(|dir| dir.join(program).is_file())
            })
        })
    })
}

/// Original canvas snapshot scales down to 320 × 240 and encodes JPEG quality 72.
pub(crate) fn thumbnail(frame: &impl image::GenericImageView<Pixel = image::Rgba<u8>>) -> std::io::Result<Vec<u8>> {
    let (w, h) = frame.dimensions();
    if w == 0 || h == 0 {
        return Err(std::io::Error::other("Empty desktop frame."));
    }
    let scale = 1f64.min(320. / f64::from(w)).min(240. / f64::from(h));
    let scaled = resize(
        frame,
        (f64::from(w) * scale).round().max(2.) as u32,
        (f64::from(h) * scale).round().max(2.) as u32,
        FilterType::Triangle,
    );
    let rgb = image::DynamicImage::ImageRgba8(scaled).into_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 72)
        .encode_image(&rgb)
        .map_err(std::io::Error::other)?;
    Ok(bytes)
}
pub(crate) fn write_thumbnail(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| std::io::Error::other("Invalid thumbnail path."))?,
    )?;
    tmp.write_all(data)?;
    tmp.persist_noclobber(path)?;
    Ok(())
}

fn fit_frame(frame: RgbaImage, width: u32, height: u32) -> RgbaImage {
    if frame.dimensions() == (width, height) {
        return frame;
    }
    let rect = aspect_fit(frame.dimensions(), (width, height));
    let scaled = resize(&frame, rect.width, rect.height, FilterType::Triangle);
    if (width, height) == (rect.width, rect.height) {
        return scaled;
    }
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    replace(&mut canvas, &scaled, i64::from(rect.x), i64::from(rect.y));
    canvas
}

#[derive(Debug)]
struct Encoder {
    child: Mutex<Option<Child>>,
    progress: Condvar,
}

#[derive(Debug)]
pub struct FrameRecorder {
    stop: Option<SyncSender<Instant>>,
    encoder: Arc<Encoder>,
    pending: Arc<Mutex<Option<Arc<super::DesktopSurface>>>>,
    sound: Option<SyncSender<(Instant, bytes::Bytes)>>,
    worker: Option<JoinHandle<EndResult>>,
}
impl FrameRecorder {
    pub fn start(
        path: &Path,
        width: u32,
        height: u32,
        initial: Vec<u8>,
        fps: u32,
        audio: bool,
        listener: Option<RecordingListener>,
    ) -> Result<Self, TransportError> {
        let (fps, bitrate) = recording_rate(fps);
        let parent = path
            .parent()
            .ok_or_else(|| TransportError::Io("Invalid recording directory.".into()))?;
        std::fs::create_dir_all(parent)?;
        if width == 0 || height == 0 {
            return Err(TransportError::Io(
                "The desktop has not supplied a screen size.".into(),
            ));
        }
        let first = RgbaImage::from_raw(width, height, initial)
            .ok_or_else(|| TransportError::Io("The desktop frame is incomplete.".into()))?;
        let (width, height) = recording_size(width, height);
        let partial = tempfile::Builder::new()
            .prefix(".capture-")
            .suffix(".webm.part")
            .tempfile_in(parent)?
            .into_temp_path();
        let mut child = media_command("ffmpeg")
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                &format!("{width}x{height}"),
                "-framerate",
                &fps.to_string(),
                "-i",
                "pipe:0",
                "-an",
                "-b:v",
                &bitrate.to_string(),
                "-c:v",
                "libvpx-vp9",
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-threads",
                "2",
                "-row-mt",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-f",
                "webm",
            ])
            .arg(&partial)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                TransportError::Io(format!("Could not start FFmpeg for WebM recording: {e}"))
            })?;
        let mut pipe = child.stdin.take().expect("piped input");
        let mut errors = child.stderr.take().expect("piped errors");
        let encoder = Arc::new(Encoder {
            child: Mutex::new(Some(child)),
            progress: Condvar::new(),
        });
        let writing = encoder.clone();
        let pending = Arc::new(Mutex::new(None::<Arc<super::DesktopSurface>>));
        let queue = pending.clone();
        let target = path.to_owned();
        let started_ms = chrono::Utc::now().timestamp_millis();
        let start = Instant::now();
        let (tx, rx) = mpsc::sync_channel::<Instant>(1);
        let (sound, samples) = mpsc::sync_channel::<(Instant, bytes::Bytes)>(32);
        let folder = parent.to_owned();
        let active = super::recording_store::ActiveFile::new(&target);
        let worker = thread::spawn(move || {
            let _active = active;
            let result = (|| {
                let poster = thumbnail(&first).ok();
                let mut tracks = super::audio::Spool::new(start);
                let mut current = fit_frame(first, width, height);
                let mut frames = 0u64;
                let mut stop_at = None;
                let writes = loop {
                    let writes = samples
                        .try_iter()
                        .try_for_each(|(at, bytes)| tracks.append(&folder, at, &bytes));
                    if let Err(e) = writes {
                        break Err(e);
                    }
                    let pending = queue.lock().take();
                    if let Some(frame) = pending {
                        // write_all completed before the next iteration. The encoder
                        // no longer borrows the previous frame's pixels.
                        if !frame.copy_recording_frame(&mut current) {
                            current = fit_frame(frame.recording_frame(), width, height);
                        }
                    }
                    if let Err(error) = pipe.write_all(current.as_raw()) {
                        break Err(error);
                    }
                    writing.progress.notify_one();
                    frames += 1;
                    let next = start + Duration::from_secs_f64(frames as f64 / f64::from(fps));
                    // A slow resize or encoder can still be on the first frame at
                    // Stop. Cover the actual recording interval before muxing with
                    // -shortest, or the video stream truncates the captured audio.
                    if let Some(end) = stop_at {
                        if next >= end {
                            break Ok(());
                        }
                        continue;
                    }
                    stop_at = match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                        Ok(at) => Some(at),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => Some(Instant::now()),
                    };
                };
                drop(pipe);
                // Keep the child reachable until FFmpeg closes stderr, including
                // when the last frame fit in the pipe but was never consumed.
                let mut stderr = Vec::new();
                let read = errors.read_to_end(&mut stderr);
                let mut child = writing.child.lock().take().unwrap();
                writing.progress.notify_one();
                let status = child.wait()?;
                read?;
                if !status.success() {
                    return Err(TransportError::Io(format!(
                        "WebM encoder ({status}): {}",
                        String::from_utf8_lossy(&stderr).trim()
                    )));
                }
                writes?;
                let mixed = tracks.mux(&partial, &folder)?;
                let has_audio = mixed.is_some();
                let partial = mixed.unwrap_or(partial);
                let bytes = std::fs::metadata(&partial)?.len();
                partial
                    .persist_noclobber(&target)
                    .map_err(|e| TransportError::Io(e.to_string()))?;
                let has_thumbnail = poster.is_some_and(|jpeg| {
                    write_thumbnail(&target.with_extension("jpg"), &jpeg).is_ok()
                });
                Ok(RecordingSummary {
                    has_thumbnail,
                    has_audio,
                    output_path: target,
                    width,
                    height,
                    frames_written: frames,
                    duration_secs: frames as f32 / fps as f32,
                    started_ms,
                    bytes,
                })
            })();
            if let Some(f) = listener {
                f(&result);
            }
            result
        });
        Ok(Self {
            stop: Some(tx),
            encoder,
            sound: audio.then_some(sound),
            pending,
            worker: Some(worker),
        })
    }
    pub fn push_audio(&self, samples: &bytes::Bytes) {
        if let Some(tx) = &self.sound {
            let _ = tx.try_send((Instant::now(), samples.clone()));
        }
    }
    pub(super) fn update_frame(&self, frame: Arc<super::DesktopSurface>) {
        *self.pending.lock() = Some(frame);
    }
    fn signal(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.try_send(Instant::now());
            // A blocked stdin write cannot observe the stop message. Allow the
            // encoder to catch up for as long as it keeps consuming frames.
            let encoder = self.encoder.clone();
            thread::spawn(move || {
                let mut child = encoder.child.lock();
                while child.is_some() {
                    if encoder.progress.wait_for(&mut child, Duration::from_secs(10)).timed_out() {
                        if let Some(child) = child.as_mut() {
                            let _ = child.kill();
                        }
                        return;
                    }
                }
            });
        }
    }
    pub fn finish(mut self) -> EndResult {
        self.signal();
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| TransportError::Io("The recording worker stopped unexpectedly.".into()))?
    }
}
impl Drop for FrameRecorder {
    fn drop(&mut self) {
        self.signal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_caps_hidpi_and_letterboxes_resized_frames() {
        assert_eq!(recording_size(5120, 2880), (1920, 1080));
        assert_eq!(recording_size(65, 33), (64, 32));
        let red = Rgba([225, 7, 9, 255]);
        let frame = fit_frame(RgbaImage::from_pixel(8, 8, red), 16, 8);
        assert_eq!(*frame.get_pixel(3, 4), Rgba([0, 0, 0, 255]));
        assert_eq!(*frame.get_pixel(4, 4), red);
        assert_eq!(*frame.get_pixel(11, 4), red);
        assert_eq!(*frame.get_pixel(12, 4), Rgba([0, 0, 0, 255]));
    }

    #[test]
    #[ignore = "run from the staged application bundle"]
    fn staged_application_reads_its_own_recording_tools() {
        let directory = std::env::var_os("NETCATTY_TEST_MEDIA_RESOURCE_DIR")
            .map(PathBuf::from)
            .expect("supply the installed media directory");
        for name in ["ffmpeg", "ffplay", "ffprobe"] {
            let mut cmd = media_command(name);
            let exe = Path::new(cmd.get_program()).canonicalize().unwrap();
            assert_eq!(exe.parent().unwrap(), directory.canonicalize().unwrap());
            assert!(cmd.arg("-version").output().unwrap().status.success());
        }
    }

    #[test]
    #[cfg(unix)]
    fn closing_a_recording_with_a_stalled_encoder_reports_failure_without_publishing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("stalled.webm");
        let (tx, rx) = mpsc::channel();
        let recorder = FrameRecorder::start(
            &path, 800, 600, vec![0; 800 * 600 * 4], 10, false,
            Some(Box::new(move |result| { let _ = tx.send(result.is_err()); })),
        ).unwrap();
        let encoder = recorder.encoder.clone();
        {
            let child = encoder.child.lock();
            let pid = child.as_ref().unwrap().id();
            // SAFETY: the worker cannot take or reap this child while locked.
            assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGSTOP) }, 0);
        }
        drop(recorder);
        let result = rx.recv_timeout(Duration::from_secs(15));
        if let Some(child) = encoder.child.lock().as_mut() {
            let _ = child.kill();
        }
        assert_eq!(result, Ok(true));
        assert!(!path.exists());
    }

    #[test]
    fn delayed_encoder_preserves_audio_near_the_stop_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("late.webm");
        let frame = [20u8, 130, 50, 255].repeat(32 * 16);
        let mut rec = FrameRecorder::start(&path, 32, 16, frame, 10, true, None).unwrap();
        // Queue the stop immediately to simulate a worker that is a second behind.
        let now = Instant::now();
        let pcm = (0..4800)
            .flat_map(|i| {
                let sample = if i % 100 < 50 { 9000i16 } else { -9000 };
                let [lo, hi] = sample.to_le_bytes();
                [lo, hi, lo, hi]
            })
            .collect::<Vec<_>>();
        rec.sound.as_ref().unwrap()
            .send((now + Duration::from_millis(800), pcm.into())).unwrap();
        rec.stop.take().unwrap().send(now + Duration::from_secs(1)).unwrap();
        let summary = rec.finish().unwrap();
        assert!(summary.duration_secs >= 1.);
        let audio = media_command("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-f", "s16le", "-ac", "1", "-ar", "48000", "pipe:1"])
            .output().unwrap();
        assert!(audio.status.success());
        assert!(audio.stdout.chunks_exact(2).skip(38_400)
            .any(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs() > 1000));
    }

    #[test]
    fn recorded_opus_contains_the_remote_samples_and_obeys_audio_preference() {
        let folder = tempfile::tempdir().unwrap();
        let initial = [20u8, 130, 50, 255].repeat(32 * 16);
        let tone: bytes::Bytes = (0..4800)
            .flat_map(|i| {
                let v =
                    ((i as f32 * 2. * std::f32::consts::PI * 440. / 48000.).sin() * 12000.) as i16;
                let [a, b] = v.to_le_bytes();
                [a, b, a, b]
            })
            .collect::<Vec<_>>()
            .into();
        for enabled in [true, false] {
            let path = folder.path().join(format!("{enabled}.webm"));
            let rec = FrameRecorder::start(&path, 32, 16, initial.clone(), 10, enabled, None).unwrap();
            rec.push_audio(&tone);
            std::thread::sleep(Duration::from_millis(150));
            let summary = rec.finish().unwrap();
            assert_eq!(summary.has_audio, enabled);
            assert!(summary.has_thumbnail);
            assert_eq!(image::open(path.with_extension("jpg")).unwrap().width(), 32);
            let probe = media_command("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-count_frames",
                    "-show_entries",
                    "stream=codec_name,width,height,sample_rate,channels,r_frame_rate,nb_read_frames:format=duration",
                    "-of",
                    "json",
                ])
                .arg(&path)
                .output()
                .unwrap();
            assert!(probe.status.success());
            let info: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
            let streams = info["streams"].as_array().unwrap();
            assert_eq!(streams.len(), if enabled { 2 } else { 1 });
            let video = streams.iter().find(|s| s["codec_name"] == "vp9").unwrap();
            assert_eq!(video["width"], 32);
            assert_eq!(video["height"], 16);
            assert_eq!(video["r_frame_rate"], "10/1");
            assert_eq!(video["nb_read_frames"], summary.frames_written.to_string());
            let duration: f32 = info["format"]["duration"].as_str().unwrap().parse().unwrap();
            assert!((duration - summary.duration_secs).abs() < 0.02, "{info}");
            // Exercise the same decoders and output formats as packaged playback.
            // The bundled FFmpeg omits the null muxer. Check audio separately below.
            let status = media_command("ffmpeg")
                .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                .arg(&path)
                .args(["-map", "0:v:0", "-f", "rawvideo", "-"])
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            println!("recorded-media audio={enabled} {info}");
            if enabled {
                let audio = streams.iter().find(|s| s["codec_name"] == "opus").unwrap();
                assert_eq!(audio["sample_rate"], "48000");
                assert_eq!(audio["channels"], 2);
                let decoded = media_command("ffmpeg")
                    .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                    .arg(&path)
                    .args([
                        "-map", "0:a:0", "-ar", "48000", "-ac", "1", "-f", "s16le", "pipe:1",
                    ])
                    .output()
                    .unwrap();
                assert!(decoded.status.success());
                let raw = decoded
                    .stdout
                    .chunks_exact(2)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f64)
                    .collect::<Vec<_>>();
                let energy = |hz: f64| {
                    let (mut a, mut b) = (0., 0.);
                    for (i, v) in raw.iter().enumerate() {
                        let phase = i as f64 * std::f64::consts::TAU * hz / 48000.;
                        a += v * phase.sin();
                        b += v * phase.cos();
                    }
                    a.hypot(b)
                };
                assert!(energy(440.) > energy(1500.) * 20.);
            }
        }
    }
}
