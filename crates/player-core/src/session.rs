//! A single coalescing worker persists complete session snapshots. No two
//! requests contend for the same temporary filename or publish out of order.
use crate::model::SavedSession;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock},
};

type Request = (PathBuf, SavedSession);
#[derive(Default)]
struct Pending {
    request: Mutex<Option<Request>>,
    ready: Condvar,
}
impl Pending {
    fn enqueue(&self, path: PathBuf, session: SavedSession) {
        if let Ok(mut pending) = self.request.lock() {
            *pending = Some((path, session));
            self.ready.notify_one();
        }
    }

    fn next(&self) -> Option<Request> {
        let guard = self.request.lock().ok()?;
        let mut guard = self.ready.wait_while(guard, |value| value.is_none()).ok()?;
        guard.take()
    }
}

static WRITER: OnceLock<Option<Arc<Pending>>> = OnceLock::new();

pub(crate) fn enqueue(path: PathBuf, session: SavedSession) {
    let writer = WRITER.get_or_init(|| {
        let pending = Arc::new(Pending::default());
        let worker = Arc::clone(&pending);
        std::thread::Builder::new()
            .name("player-session".into())
            .spawn(move || {
                while let Some((path, session)) = worker.next() {
                    let _ = write(&path, &session);
                }
            })
            .ok()?;
        Some(pending)
    });
    if let Some(writer) = writer {
        writer.enqueue(path, session);
    }
}

fn write(path: &Path, session: &SavedSession) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing session folder"))?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(tmp.as_file_mut(), session)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Queue, RepeatMode};
    fn session(volume: f32) -> SavedSession {
        SavedSession {
            current_folder: None,
            queues: vec![Queue::new("Synthetic queue")],
            active_queue: 0,
            volume,
            shuffle: false,
            repeat: RepeatMode::Off,
        }
    }

    #[test]
    fn pending_snapshots_coalesce_to_latest() {
        let pending = Pending::default();
        let path = PathBuf::from("synthetic");
        pending.enqueue(path.clone(), session(0.1));
        pending.enqueue(path.clone(), session(0.9));
        let (selected, latest) = pending.next().unwrap();
        assert_eq!(selected, path);
        assert_eq!(latest.volume, 0.9);
        assert!(pending.request.lock().unwrap().is_none());
    }

    #[test]
    fn atomic_session_write_never_uses_predictable_temp_name() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session.json");
        let unrelated = root.path().join("session.json.tmp");
        fs::write(&unrelated, "keep me").unwrap();
        write(&path, &session(0.2)).unwrap();
        write(&path, &session(0.8)).unwrap();
        let saved: SavedSession = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.volume, 0.8);
        assert_eq!(fs::read_to_string(unrelated).unwrap(), "keep me");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
