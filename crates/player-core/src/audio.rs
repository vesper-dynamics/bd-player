//! Dedicated pure-Rust audio playback thread backed by `rodio` + `symphonia`.

use rodio::{Decoder, OutputStream, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

/// Live playback state snapshot read by the UI thread.
#[derive(Debug, Clone, Default)]
pub struct AudioSnapshot {
    /// Currently loaded file path, if any.
    pub current_path: Option<PathBuf>,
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
    /// Most recent playback error, if any.
    pub last_error: Option<String>,
}

enum AudioCmd {
    Play(PathBuf),
    TogglePause,
    Stop,
    Seek(Duration),
    SetVolume(f32),
    Shutdown,
}

/// Handle to the background pure-Rust audio engine thread.
pub struct AudioEngine {
    tx: mpsc::Sender<AudioCmd>,
    snapshot: Arc<Mutex<AudioSnapshot>>,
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

        Self { tx, snapshot }
    }

    /// Start playing `path` immediately.
    pub fn play(&self, path: PathBuf) {
        let _ = self.tx.send(AudioCmd::Play(path));
    }

    /// Toggle between playing and paused.
    pub fn toggle_pause(&self) {
        let _ = self.tx.send(AudioCmd::TogglePause);
    }

    /// Stop playback and clear the sink.
    pub fn stop(&self) {
        let _ = self.tx.send(AudioCmd::Stop);
    }

    /// Seek to an absolute position within the current track.
    pub fn seek(&self, pos: Duration) {
        let _ = self.tx.send(AudioCmd::Seek(pos));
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

    loop {
        match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(AudioCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(AudioCmd::Play(path)) => {
                if stream_pair.is_none() {
                    match OutputStream::try_default() {
                        Ok(pair) => stream_pair = Some(pair),
                        Err(err) => {
                            if let Ok(mut s) = snapshot.lock() {
                                s.last_error = Some(format!("Audio device error: {err}"));
                            }
                            continue;
                        }
                    }
                }
                let Some((_, ref handle)) = stream_pair else {
                    continue;
                };
                if let Some(old) = sink.take() {
                    old.stop();
                }

                match open_and_decode(&path, handle, volume) {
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
                        was_active = false;
                        if let Ok(mut s) = snapshot.lock() {
                            s.last_error = Some(err);
                            s.is_playing = false;
                            s.is_paused = false;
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
            Ok(AudioCmd::Stop) => {
                if let Some(old) = sink.take() {
                    old.stop();
                }
                loaded_path = None;
                loaded_duration = None;
                was_active = false;
            }
            Ok(AudioCmd::Seek(pos)) => {
                if let Some(ref s) = sink
                    && let Err(err) = s.try_seek(pos)
                    && let Ok(mut snap) = snapshot.lock()
                {
                    snap.last_error = Some(format!("Seek failed: {err}"));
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
            }
            if let Ok(mut snap) = snapshot.lock() {
                snap.current_path = loaded_path.clone();
                snap.duration = loaded_duration;
                snap.position = s.get_pos();
                snap.is_paused = !s.empty() && s.is_paused();
                snap.is_playing = !s.empty() && !s.is_paused();
                snap.volume = volume;
                snap.finished_seq = finished_seq;
            }
        } else if let Ok(mut snap) = snapshot.lock() {
            snap.current_path = None;
            snap.duration = None;
            snap.position = Duration::ZERO;
            snap.is_paused = false;
            snap.is_playing = false;
            snap.volume = volume;
            snap.finished_seq = finished_seq;
        }
    }
}

fn open_and_decode(
    path: &PathBuf,
    handle: &rodio::OutputStreamHandle,
    volume: f32,
) -> Result<(Sink, Option<Duration>), String> {
    let file = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let decoder = Decoder::new(BufReader::new(file))
        .map_err(|e| format!("Cannot decode {}: {e}", path.display()))?;
    let duration = decoder.total_duration();
    let sink = Sink::try_new(handle).map_err(|e| format!("Audio sink error: {e}"))?;
    sink.set_volume(volume);
    sink.append(decoder);
    Ok((sink, duration))
}
