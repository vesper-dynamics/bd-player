//! Embedded album artwork extraction (ID3v2 `APIC` + FLAC `PICTURE` + folder cover fallback).

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Detected image container format for extracted album artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtFormat {
    /// JPEG image (`FF D8 FF`).
    Jpeg,
    /// PNG image (`89 50 4E 47`).
    Png,
    /// WebP image (`RIFF....WEBP`).
    Webp,
    /// GIF image (`GIF8`).
    Gif,
}

/// Extracted raw album artwork bytes and detected image format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumArt {
    /// Detected image format from magic bytes.
    pub format: ArtFormat,
    /// Raw encoded image payload.
    pub bytes: Vec<u8>,
}

/// Load album art for `audio_path`: checks embedded ID3v2 `APIC` first, then folder cover files.
#[must_use]
pub fn load_album_art(audio_path: &Path) -> Option<AlbumArt> {
    if let Some(art) = extract_id3v2_apic(audio_path) {
        return Some(art);
    }
    load_folder_cover(audio_path)
}

/// Detect image format directly from magic bytes (more reliable than MIME strings).
#[must_use]
pub fn detect_art_format(bytes: &[u8]) -> Option<ArtFormat> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(ArtFormat::Jpeg);
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1A\n" {
        return Some(ArtFormat::Png);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ArtFormat::Webp);
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"GIF8" {
        return Some(ArtFormat::Gif);
    }
    None
}

fn extract_id3v2_apic(path: &Path) -> Option<AlbumArt> {
    let mut file = File::open(path).ok()?;
    let mut hdr = [0u8; 10];
    file.read_exact(&mut hdr).ok()?;
    if &hdr[0..3] != b"ID3" {
        return None;
    }
    let major = hdr[3];
    if major != 3 && major != 4 {
        return None;
    }
    let tag_size = read_syncsafe(&hdr[6..10])?;
    // Cap tag read at 16 MiB to guard against malformed huge headers.
    let capped = tag_size.min(16 * 1024 * 1024);
    let mut body = vec![0u8; capped];
    file.read_exact(&mut body).ok()?;

    let mut pos = 0usize;
    // Skip optional extended header if flag bit 6 is set.
    if (hdr[5] & 0x40) != 0 && body.len() >= 4 {
        let ext_len = if major == 4 {
            read_syncsafe(&body[0..4]).unwrap_or(0)
        } else {
            u32::from_be_bytes(body[0..4].try_into().ok()?) as usize + 4
        };
        pos = pos.saturating_add(ext_len).min(body.len());
    }

    while pos + 10 <= body.len() {
        let frame_id = &body[pos..pos + 4];
        if frame_id[0] == 0 {
            break; // padding reached
        }
        let frame_size = if major == 4 {
            read_syncsafe(&body[pos + 4..pos + 8]).unwrap_or_else(|| {
                u32::from_be_bytes(body[pos + 4..pos + 8].try_into().unwrap_or([0; 4])) as usize
            })
        } else {
            u32::from_be_bytes(body[pos + 4..pos + 8].try_into().ok()?) as usize
        };
        pos += 10;
        if frame_size == 0 || pos + frame_size > body.len() {
            break;
        }
        if frame_id == b"APIC"
            && let Some(art) = parse_apic_payload(&body[pos..pos + frame_size])
        {
            return Some(art);
        }
        pos += frame_size;
    }

    None
}

fn parse_apic_payload(payload: &[u8]) -> Option<AlbumArt> {
    if payload.len() < 4 {
        return None;
    }
    let encoding = payload[0];
    // Skip null-terminated MIME string.
    let mime_end = payload[1..].iter().position(|&b| b == 0)? + 1;
    // Skip picture type byte (1 byte after MIME terminator).
    let desc_start = mime_end + 2;
    if desc_start >= payload.len() {
        return None;
    }

    // Skip null-terminated description (2-byte null for UTF-16 encodings 1 & 2, 1-byte otherwise).
    let img_start = if encoding == 1 || encoding == 2 {
        let mut i = desc_start;
        while i + 1 < payload.len() {
            if payload[i] == 0 && payload[i + 1] == 0 {
                i += 2;
                break;
            }
            i += 2;
        }
        i
    } else {
        let rel = payload[desc_start..].iter().position(|&b| b == 0)?;
        desc_start + rel + 1
    };

    let img_bytes = payload.get(img_start..)?;
    let format = detect_art_format(img_bytes)?;
    Some(AlbumArt {
        format,
        bytes: img_bytes.to_vec(),
    })
}

fn load_folder_cover(audio_path: &Path) -> Option<AlbumArt> {
    let dir = audio_path.parent()?;
    const CANDIDATES: &[&str] = &[
        "cover.jpg",
        "cover.jpeg",
        "cover.png",
        "folder.jpg",
        "folder.jpeg",
        "folder.png",
        "front.jpg",
        "front.png",
        "album.jpg",
    ];
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if CANDIDATES.iter().any(|&c| name.eq_ignore_ascii_case(c))
            && let Ok(bytes) = std::fs::read(&path)
            && let Some(format) = detect_art_format(&bytes)
        {
            return Some(AlbumArt { format, bytes });
        }
    }
    None
}

fn read_syncsafe(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes.iter().any(|&b| b >= 0x80) {
        return None;
    }
    Some(
        ((bytes[0] as usize) << 21)
            | ((bytes[1] as usize) << 14)
            | ((bytes[2] as usize) << 7)
            | (bytes[3] as usize),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apic_jpeg_payload() {
        let mut payload = vec![0u8]; // ISO-8859-1
        payload.extend_from_slice(b"image/jpeg\0");
        payload.push(3); // Front Cover
        payload.push(0); // empty description
        payload.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);

        let art = parse_apic_payload(&payload).expect("should parse jpeg");
        assert_eq!(art.format, ArtFormat::Jpeg);
        assert_eq!(art.bytes, vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);
    }
}
