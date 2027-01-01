//! Fast, zero-database folder browser and audio file discovery.

use crate::model::{FolderEntry, Track};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "opus", "wav", "m4a", "aac"];

/// Returns `true` if `path` has a supported audio file extension.
#[must_use]
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|&a| ext.eq_ignore_ascii_case(a))
        })
}

/// List immediate subdirectories and audio tracks inside `dir` (instant, no recursion).
#[must_use]
pub fn list_folder_contents(dir: &Path) -> (Vec<FolderEntry>, Vec<Track>) {
    let mut folders = Vec::new();
    let mut tracks = Vec::new();

    let Ok(entries) = std::fs::read_dir(dir) else {
        return (folders, tracks);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if meta.is_dir() {
            let name = name.to_string();
            folders.push(FolderEntry { path, name });
        } else if meta.is_file() && is_audio_file(&path) {
            tracks.push(track_from_path(&path, meta.len()));
        }
    }

    folders.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    tracks.sort_by(|a, b| natural_cmp(&a.title, &b.title));
    (folders, tracks)
}

/// Recursively collect all audio tracks under `dir` in natural folder/track order.
#[must_use]
pub fn list_tracks_recursive(dir: &Path) -> Vec<Track> {
    let mut result = Vec::new();
    let mut stack = vec![dir.to_path_buf()];

    while let Some(current) = stack.pop() {
        let (subdirs, tracks) = list_folder_contents(&current);
        result.extend(tracks);
        for sub in subdirs.into_iter().rev() {
            stack.push(sub.path);
        }
    }

    result
}

/// List immediate subdirectories and audio tracks inside `dir` using filenames only
/// (no per-file tag reads, so large folders open immediately).
#[must_use]
pub fn list_folder_fast(dir: &Path) -> (Vec<FolderEntry>, Vec<Track>) {
    let mut folders = Vec::new();
    let mut tracks = Vec::new();

    let Ok(entries) = std::fs::read_dir(dir) else {
        return (folders, tracks);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if meta.is_dir() {
            let name = name.to_string();
            folders.push(FolderEntry { path, name });
        } else if meta.is_file() && is_audio_file(&path) {
            tracks.push(track_from_path_fast(&path, meta.len()));
        }
    }

    folders.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    tracks.sort_by(|a, b| natural_cmp(&a.title, &b.title));
    (folders, tracks)
}

/// Read embedded artist and title tags for a batch of track paths on a background worker.
#[must_use]
pub fn read_track_tags_batch(paths: &[PathBuf]) -> Vec<(PathBuf, Option<String>, Option<String>)> {
    paths
        .iter()
        .filter_map(|path| {
            let tags = crate::tags::read_tags(path);
            if tags.title.is_some() || tags.artist.is_some() {
                Some((path.clone(), tags.title, tags.artist))
            } else {
                None
            }
        })
        .collect()
}

/// Construct a [`Track`] from a file path and byte length without reading embedded tags.
#[must_use]
pub fn track_from_path_fast(path: &Path, file_size: u64) -> Track {
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("<untitled>")
        .to_string();
    let folder_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let format = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();

    Track {
        path: path.to_path_buf(),
        title,
        artist: None,
        folder_name,
        format,
        file_size,
    }
}

/// Construct a [`Track`] from a file path and byte length, reading embedded artist/title tags
/// with a filename fallback when tags are missing.
#[must_use]
pub fn track_from_path(path: &Path, file_size: u64) -> Track {
    let tags = crate::tags::read_tags(path);
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("<untitled>")
        .to_string();
    let title = tags.title.unwrap_or(fallback_title);
    let folder_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let format = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();

    Track {
        path: path.to_path_buf(),
        title,
        artist: tags.artist,
        folder_name,
        format,
        file_size,
    }
}

/// Case-insensitive natural sort so `"2 - Song"` sorts before `"10 - Song"`.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let na = take_number(&mut ia);
                let nb = take_number(&mut ib);
                match na.cmp(&nb) {
                    Ordering::Equal => continue,
                    ord => return ord,
                }
            }
            (Some(&ca), Some(&cb)) => {
                let la = ca.to_ascii_lowercase();
                let lb = cb.to_ascii_lowercase();
                ia.next();
                ib.next();
                match la.cmp(&lb) {
                    Ordering::Equal => continue,
                    ord => return ord,
                }
            }
        }
    }
}

fn take_number(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u64 {
    let mut val: u64 = 0;
    while let Some(&c) = iter.peek() {
        if let Some(d) = c.to_digit(10) {
            val = val.saturating_mul(10).saturating_add(u64::from(d));
            iter.next();
        } else {
            break;
        }
    }
    val
}
