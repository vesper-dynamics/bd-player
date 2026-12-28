//! Dedicated pure-Rust audio playback thread backed by `rodio` + `symphonia`.

use rodio::{Decoder, OutputStream, Sink, Source};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::thread;
use std::time::Duration;

/// Live playback state snapshot read by the UI thread.
#[derive(Debug, Clone, Default)]
pub struct AudioSnapshot {
    /// Currently loaded file path, if any.
    pub current_path: Option<PathBuf>,
    /// Identity of the processed play/stop request; distinct even when replaying the same file.
    pub request_id: u64,
    /// Counts successful seeks, used for MPRIS Seeked notifications.
    pub seek_seq: u64,
    /// Identity of the play request whose most recent seek succeeded.
    pub seek_request_id: Option<u64>,
    /// True while audio is loaded and actively playing (not paused).
    pub is_playing: bool,
    /// True while audio is loaded and paused.
    pub is_paused: bool,
    /// Current playback position.
    pub position: Duration,
    /// Total track duration if known from the decoder.
    pub duration: Option<Duration>,
    /// Current volume (`0.0..=1.0`).
    pub volume: f32,
    /// Incremented whenever the active track finishes naturally so the UI can auto-advance.
    pub finished_seq: u64,
    /// Identity of the request which actually finished (may precede the current request).
    pub finished_request_id: Option<u64>,
    /// Most recent playback error, if any.
    pub last_error: Option<String>,
}

impl AudioSnapshot {
    /// True only for a new natural completion of the specified transport request.
    #[must_use]
    pub fn finished_request(&self, last_seen: u64, expected_id: u64) -> bool {
        self.finished_seq > last_seen && self.finished_request_id == Some(expected_id)
    }
}

enum AudioCmd {
    Play(u64, PathBuf),
    TogglePause,
    SetPaused(bool),
    Stop(u64),
    Seek(u64, Duration),
    SetVolume(f32),
    Shutdown,
}

/// Handle to the background pure-Rust audio engine thread.
pub struct AudioEngine {
    tx: mpsc::Sender<AudioCmd>,
    snapshot: Arc<Mutex<AudioSnapshot>>,
    next_request: AtomicU64,
}

impl AudioEngine {
    /// Spawn the background audio playback thread with initial `volume` (`0.0..=1.0`).
    #[must_use]
    pub fn start(initial_volume: f32) -> Self {
        let vol = initial_volume.clamp(0.0, 1.0);
        let (tx, rx) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(AudioSnapshot {
            volume: vol,
            ..Default::default()
        }));
        let snap_bg = Arc::clone(&snapshot);

        thread::spawn(move || audio_loop(rx, snap_bg, vol));

        Self {
            tx,
            snapshot,
            next_request: AtomicU64::new(0),
        }
    }

    /// Start playing `path` immediately and return the request identity.
    pub fn play(&self, path: PathBuf) -> u64 {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send(AudioCmd::Play(id, path));
        id
    }

    /// Toggle between playing and paused.
    pub fn toggle_pause(&self) {
        let _ = self.tx.send(AudioCmd::TogglePause);
    }

    /// Set pause state explicitly, rather than toggling a possibly stale snapshot.
    pub fn set_paused(&self, paused: bool) {
        let _ = self.tx.send(AudioCmd::SetPaused(paused));
    }

    /// Stop playback and clear the sink; return the request identity.
    pub fn stop(&self) -> u64 {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send(AudioCmd::Stop(id));
        id
    }

    /// Seek to an absolute position within the current track.
    pub fn seek(&self, pos: Duration) {
        self.seek_for_request(self.snapshot().request_id, pos);
    }

    /// Seek only if the audio thread still owns the specified playback identity.
    pub fn seek_for_request(&self, request_id: u64, pos: Duration) {
        let _ = self.tx.send(AudioCmd::Seek(request_id, pos));
    }

    /// Set playback volume (`0.0..=1.0`).
    pub fn set_volume(&self, vol: f32) {
        let _ = self.tx.send(AudioCmd::SetVolume(vol.clamp(0.0, 1.0)));
    }

    /// Read a consistent snapshot of playback position and status.
    #[must_use]
    pub fn snapshot(&self) -> AudioSnapshot {
        self.snapshot.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.tx.send(AudioCmd::Shutdown);
    }
}

fn audio_loop(rx: mpsc::Receiver<AudioCmd>, snapshot: Arc<Mutex<AudioSnapshot>>, mut volume: f32) {
    let mut stream_pair: Option<(OutputStream, rodio::OutputStreamHandle)> = None;
    let mut sink: Option<Sink> = None;
    let mut loaded_path: Option<PathBuf> = None;
    let mut loaded_duration: Option<Duration> = None;
    let mut was_active = false;
    let mut finished_seq: u64 = 0;
    let mut request_id = 0;
    let mut seek_seq = 0u64;
    let mut seek_request_id = None;
    let mut finished_request_id = None;

    loop {
        match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(AudioCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(AudioCmd::Play(id, path)) => {
                request_id = id;
                if let Some(old) = sink.take() {
                    old.stop();
                }
                loaded_path = None;
                loaded_duration = None;
                was_active = false;
                let result = (|| {
                    if stream_pair.is_none() {
                        stream_pair = Some(
                            OutputStream::try_default()
                                .map_err(|err| format!("Audio device error: {err}"))?,
                        );
                    }
                    let (_, handle) = stream_pair.as_ref().expect("audio stream");
                    open_and_decode(&path, handle, volume)
                })();
                match result {
                    Ok((new_sink, dur)) => {
                        sink = Some(new_sink);
                        loaded_path = Some(path);
                        loaded_duration = dur;
                        was_active = true;
                        if let Ok(mut s) = snapshot.lock() {
                            s.last_error = None;
                        }
                    }
                    Err(err) => {
                        if let Ok(mut s) = snapshot.lock() {
                            s.last_error = Some(err);
                        }
                    }
                }
            }
            Ok(AudioCmd::TogglePause) => {
                if let Some(ref s) = sink {
                    if s.is_paused() {
                        s.play();
                    } else {
                        s.pause();
                    }
                }
            }
            Ok(AudioCmd::SetPaused(paused)) => {
                if let Some(ref s) = sink {
                    if paused {
                        s.pause();
                    } else {
                        s.play();
                    }
                }
            }
            Ok(AudioCmd::Stop(id)) => {
                request_id = id;
                if let Some(old) = sink.take() {
                    old.stop();
                }
                loaded_path = None;
                loaded_duration = None;
                was_active = false;
                if let Ok(mut s) = snapshot.lock() {
                    s.last_error = None;
                }
            }
            Ok(AudioCmd::Seek(id, pos)) => {
                if id == request_id
                    && let Some(ref s) = sink
                    && !s.empty()
                {
                    match s.try_seek(pos) {
                        Ok(()) => {
                            seek_seq = seek_seq.saturating_add(1);
                            seek_request_id = Some(request_id);
                        }
                        Err(err) => {
                            if let Ok(mut snap) = snapshot.lock() {
                                snap.last_error = Some(format!("Seek failed: {err}"));
                            }
                        }
                    }
                }
            }
            Ok(AudioCmd::SetVolume(vol)) => {
                volume = vol;
                if let Some(ref s) = sink {
                    s.set_volume(volume);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        // Update live snapshot and detect natural track completion.
        if let Some(ref s) = sink {
            if s.empty() && was_active {
                was_active = false;
                finished_seq = finished_seq.saturating_add(1);
                finished_request_id = Some(request_id);
            }
            if let Ok(mut snap) = snapshot.lock() {
                let raw_pos = s.get_pos();
                snap.current_path = loaded_path.clone();
                snap.duration = loaded_duration;
                snap.position = match loaded_duration {
                    Some(dur) => raw_pos.min(dur),
                    None => raw_pos,
                };
                snap.is_paused = !s.empty() && s.is_paused();
                snap.is_playing = !s.empty() && !s.is_paused();
                snap.volume = volume;
                snap.finished_seq = finished_seq;
                snap.request_id = request_id;
                snap.seek_seq = seek_seq;
                snap.seek_request_id = seek_request_id;
                snap.finished_request_id = finished_request_id;
            }
        } else if let Ok(mut snap) = snapshot.lock() {
            snap.current_path = None;
            snap.duration = None;
            snap.position = Duration::ZERO;
            snap.is_paused = false;
            snap.is_playing = false;
            snap.volume = volume;
            snap.finished_seq = finished_seq;
            snap.request_id = request_id;
            snap.seek_seq = seek_seq;
            snap.seek_request_id = seek_request_id;
            snap.finished_request_id = finished_request_id;
        }
    }
}

fn open_and_decode(
    path: &Path,
    handle: &rodio::OutputStreamHandle,
    volume: f32,
) -> Result<(Sink, Option<Duration>), String> {
    let file = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let decoder = Decoder::new(BufReader::new(file))
        .map_err(|e| format!("Cannot decode {}: {e}", path.display()))?;
    let duration =
        probe_exact_duration(path).or_else(|| sanitize_rodio_duration(decoder.total_duration()));
    let sink = Sink::try_new(handle).map_err(|e| format!("Audio sink error: {e}"))?;
    sink.set_volume(volume);
    sink.append(decoder);
    Ok((sink, duration))
}

/// Work around `rodio 0.20.1`'s `SymphoniaDecoder::total_duration` bug where
/// `Duration::new(seconds, (1f64 / 0.0) as u32)` adds `u32::MAX` ns (+4.294967295s).
fn sanitize_rodio_duration(dur: Option<Duration>) -> Option<Duration> {
    let d = dur?;
    if d.subsec_nanos() == 294_967_295 && d.as_secs() >= 4 {
        Some(Duration::from_secs(d.as_secs() - 4))
    } else {
        Some(d)
    }
}

/// Compute exact duration by scanning MPEG audio frame headers for MP3 files.
/// Handles CBR, VBR, and missing/broken Xing headers in < 1 ms.
fn probe_exact_duration(path: &Path) -> Option<Duration> {
    let is_mp3 = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
    if !is_mp3 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut file = File::open(path).ok()?;
    file.read_to_end(&mut bytes).ok()?;
    mp3_duration_from_bytes(&bytes)
}

fn mp3_duration_from_bytes(data: &[u8]) -> Option<Duration> {
    if data.len() < 4 {
        return None;
    }
    let mut pos = skip_id3v2(data);
    let end = if data.len() >= 128 && &data[data.len() - 128..data.len() - 125] == b"TAG" {
        data.len() - 128
    } else {
        data.len()
    };

    let mut total_secs: f64 = 0.0;
    let mut frames: u64 = 0;

    while pos + 4 <= end {
        if data[pos] != 0xFF || (data[pos + 1] & 0xE0) != 0xE0 {
            pos += 1;
            continue;
        }
        let Some((frame_len, samples, sample_rate)) = parse_mpeg_header(&data[pos..pos + 4]) else {
            pos += 1;
            continue;
        };
        if frame_len < 4 || pos + frame_len > end {
            break;
        }
        total_secs += f64::from(samples) / f64::from(sample_rate);
        frames += 1;
        pos += frame_len;
    }

    (frames > 0).then(|| Duration::from_secs_f64(total_secs))
}

fn skip_id3v2(data: &[u8]) -> usize {
    if data.len() >= 10 && &data[0..3] == b"ID3" {
        let size = (usize::from(data[6] & 0x7F) << 21)
            | (usize::from(data[7] & 0x7F) << 14)
            | (usize::from(data[8] & 0x7F) << 7)
            | usize::from(data[9] & 0x7F);
        let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
        (10 + size + footer).min(data.len())
    } else {
        0
    }
}

/// Parse a 4-byte MPEG audio frame header into `(frame_bytes, samples_per_frame, sample_rate)`.
fn parse_mpeg_header(hdr: &[u8]) -> Option<(usize, u32, u32)> {
    let version_bits = (hdr[1] >> 3) & 0x03;
    let layer_bits = (hdr[1] >> 1) & 0x03;
    let bitrate_idx = ((hdr[2] >> 4) & 0x0F) as usize;
    let sr_idx = ((hdr[2] >> 2) & 0x03) as usize;
    let padding = usize::from((hdr[2] >> 1) & 0x01);

    // Invalid version (01), invalid layer (00), free/bad bitrate (0 or 15), reserved sample rate (3)
    if version_bits == 1 || layer_bits == 0 || bitrate_idx == 0 || bitrate_idx == 15 || sr_idx == 3
    {
        return None;
    }

    let is_mpeg1 = version_bits == 3;
    let sample_rate: u32 = match (version_bits, sr_idx) {
        (3, 0) => 44_100,
        (3, 1) => 48_000,
        (3, 2) => 32_000,
        (2, 0) => 22_050,
        (2, 1) => 24_000,
        (2, 2) => 16_000,
        (0, 0) => 11_025,
        (0, 1) => 12_000,
        (0, 2) => 8_000,
        _ => return None,
    };

    // Bitrate in kbps
    let kbps: u32 = match (is_mpeg1, layer_bits) {
        // MPEG1 Layer I
        (true, 3) => [
            0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ][bitrate_idx],
        // MPEG1 Layer II
        (true, 2) => [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ][bitrate_idx],
        // MPEG1 Layer III
        (true, 1) => [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ][bitrate_idx],
        // MPEG2/2.5 Layer I
        (false, 3) => [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ][bitrate_idx],
        // MPEG2/2.5 Layer II & III
        (false, 1 | 2) => {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][bitrate_idx]
        }
        _ => return None,
    };

    let bps = u64::from(kbps) * 1000;
    let sr = u64::from(sample_rate);
    let (samples, frame_len) = match layer_bits {
        // Layer I
        3 => (384u32, ((12 * bps / sr) as usize + padding) * 4),
        // Layer II
        2 => (1152u32, (144 * bps / sr) as usize + padding),
        // Layer III
        1 => {
            if is_mpeg1 {
                (1152u32, (144 * bps / sr) as usize + padding)
            } else {
                (576u32, (72 * bps / sr) as usize + padding)
            }
        }
        _ => return None,
    };

    Some((frame_len, samples, sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_completion_cannot_skip_newly_loaded_request() {
        let snap = AudioSnapshot {
            request_id: 8,
            finished_seq: 2,
            finished_request_id: Some(7),
            ..Default::default()
        };
        assert!(!snap.finished_request(1, 8));
        assert!(snap.finished_request(1, 7));
        assert!(!snap.finished_request(2, 7));
    }

    #[test]
    fn scans_mpeg1_layer3_frame_duration_accurately() {
        // MPEG1 Layer III, 128 kbps (idx 9), 44100 Hz (idx 0), no padding -> 417 bytes/frame
        let header = [0xFFu8, 0xFB, 0x90, 0x00];
        let (frame_len, samples, sr) = parse_mpeg_header(&header).expect("valid header");
        assert_eq!(frame_len, 417);
        assert_eq!(samples, 1152);
        assert_eq!(sr, 44_100);

        let mut buf = Vec::new();
        for _ in 0..100 {
            buf.extend_from_slice(&header);
            buf.resize(buf.len() + frame_len - 4, 0);
        }
        let dur = mp3_duration_from_bytes(&buf).expect("duration");
        // 100 * 1152 / 44100 = 2.61224s
        assert!((dur.as_secs_f64() - 2.61224).abs() < 0.01);
    }
}
