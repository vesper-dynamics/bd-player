//! Lightweight, bounded read-only metadata tag reader for audio files.
//!
//! Extracts `artist` and `title` from ID3v2 (MP3), FLAC Vorbis comments, and
//! MP4/M4A `ilst` atoms without modifying any files or pulling external crates.
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_HEADER_BYTES: usize = 256 * 1024;

/// Extracted primary search tags for a track.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TrackTags {
    /// Artist tag (`TPE1`, `ARTIST`, or `©ART`).
    pub artist: Option<String>,
    /// Track title tag (`TIT2`, `TITLE`, or `©nam`).
    pub title: Option<String>,
}

/// Read `artist` and `title` tags from an audio file header, returning empty tags on
/// unreadable, unsupported, or untagged files.
#[must_use]
pub fn read_tags(path: &Path) -> TrackTags {
    let Ok(file) = File::open(path) else {
        return TrackTags::default();
    };
    let mut buf = Vec::new();
    if file
        .take(MAX_HEADER_BYTES as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        return TrackTags::default();
    }
    parse_tags_bytes(&buf)
}

/// Parse `artist` and `title` from an in-memory audio header slice.
#[must_use]
pub fn parse_tags_bytes(bytes: &[u8]) -> TrackTags {
    if bytes.starts_with(b"ID3") {
        return parse_id3v2(bytes);
    }
    if bytes.starts_with(b"fLaC") {
        return parse_flac_vorbis(bytes);
    }
    if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
        return parse_mp4_ilst(bytes);
    }
    TrackTags::default()
}

fn clean_tag(raw: String) -> Option<String> {
    let trimmed = raw.trim_matches(['\0', ' ', '\t', '\r', '\n']);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn synchsafe_u32(b: &[u8]) -> usize {
    (((b[0] & 0x7f) as usize) << 21)
        | (((b[1] & 0x7f) as usize) << 14)
        | (((b[2] & 0x7f) as usize) << 7)
        | ((b[3] & 0x7f) as usize)
}

fn parse_id3v2(bytes: &[u8]) -> TrackTags {
    if bytes.len() < 10 {
        return TrackTags::default();
    }
    let version = bytes[3];
    if version != 3 && version != 4 {
        return TrackTags::default();
    }
    let tag_size = synchsafe_u32(&bytes[6..10]);
    let limit = bytes.len().min(10 + tag_size);
    let mut pos = 10;
    let mut tags = TrackTags::default();

    while pos + 10 <= limit {
        let id = &bytes[pos..pos + 4];
        if id[0] == 0 {
            break;
        }
        let frame_size = if version == 4 {
            synchsafe_u32(&bytes[pos + 4..pos + 8])
        } else {
            u32::from_be_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as usize
        };
        pos += 10;
        if frame_size == 0 || pos + frame_size > limit {
            break;
        }
        let payload = &bytes[pos..pos + frame_size];
        if id == b"TIT2" && tags.title.is_none() {
            tags.title = decode_id3_text(payload).and_then(clean_tag);
        } else if id == b"TPE1" && tags.artist.is_none() {
            tags.artist = decode_id3_text(payload).and_then(clean_tag);
        }
        if tags.title.is_some() && tags.artist.is_some() {
            break;
        }
        pos += frame_size;
    }
    tags
}

fn decode_id3_text(payload: &[u8]) -> Option<String> {
    let (&encoding, rest) = payload.split_first()?;
    match encoding {
        0 => Some(rest.iter().map(|&b| b as char).collect()),
        1 => {
            if rest.len() < 2 {
                return None;
            }
            let (le, data) = if rest[0] == 0xFF && rest[1] == 0xFE {
                (true, &rest[2..])
            } else if rest[0] == 0xFE && rest[1] == 0xFF {
                (false, &rest[2..])
            } else {
                (true, rest)
            };
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| {
                    if le {
                        u16::from_le_bytes(*c)
                    } else {
                        u16::from_be_bytes(*c)
                    }
                })
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        2 => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        3 => Some(String::from_utf8_lossy(rest).into_owned()),
        _ => None,
    }
}

fn parse_flac_vorbis(bytes: &[u8]) -> TrackTags {
    let mut pos = 4;
    while pos + 4 <= bytes.len() {
        let header = bytes[pos];
        let last = (header & 0x80) != 0;
        let block_type = header & 0x7f;
        let len = ((bytes[pos + 1] as usize) << 16)
            | ((bytes[pos + 2] as usize) << 8)
            | bytes[pos + 3] as usize;
        pos += 4;
        if pos + len > bytes.len() {
            break;
        }
        if block_type == 4 {
            return parse_vorbis_comment(&bytes[pos..pos + len]);
        }
        pos += len;
        if last {
            break;
        }
    }
    TrackTags::default()
}

fn parse_vorbis_comment(block: &[u8]) -> TrackTags {
    if block.len() < 8 {
        return TrackTags::default();
    }
    let vendor_len = u32::from_le_bytes([block[0], block[1], block[2], block[3]]) as usize;
    let mut pos = 4 + vendor_len;
    if pos + 4 > block.len() {
        return TrackTags::default();
    }
    let count =
        u32::from_le_bytes([block[pos], block[pos + 1], block[pos + 2], block[pos + 3]]) as usize;
    pos += 4;
    let mut tags = TrackTags::default();
    for _ in 0..count.min(256) {
        if pos + 4 > block.len() {
            break;
        }
        let len = u32::from_le_bytes([block[pos], block[pos + 1], block[pos + 2], block[pos + 3]])
            as usize;
        pos += 4;
        if pos + len > block.len() {
            break;
        }
        if let Ok(entry) = std::str::from_utf8(&block[pos..pos + len])
            && let Some((key, val)) = entry.split_once('=')
        {
            if key.eq_ignore_ascii_case("TITLE") && tags.title.is_none() {
                tags.title = clean_tag(val.to_owned());
            } else if key.eq_ignore_ascii_case("ARTIST") && tags.artist.is_none() {
                tags.artist = clean_tag(val.to_owned());
            }
        }
        if tags.title.is_some() && tags.artist.is_some() {
            break;
        }
        pos += len;
    }
    tags
}

fn parse_mp4_ilst(bytes: &[u8]) -> TrackTags {
    let mut tags = TrackTags::default();
    scan_mp4_atoms(bytes, 0, &mut tags);
    tags
}

fn scan_mp4_atoms(slice: &[u8], depth: u8, tags: &mut TrackTags) {
    if depth > 6 || (tags.title.is_some() && tags.artist.is_some()) {
        return;
    }
    let mut pos = 0;
    while pos + 8 <= slice.len() {
        let size = u32::from_be_bytes([slice[pos], slice[pos + 1], slice[pos + 2], slice[pos + 3]])
            as usize;
        let kind = &slice[pos + 4..pos + 8];
        if size < 8 || pos + size > slice.len() {
            break;
        }
        let body = &slice[pos + 8..pos + size];
        match kind {
            b"moov" | b"udta" | b"ilst" => scan_mp4_atoms(body, depth + 1, tags),
            b"meta" if body.len() > 4 => scan_mp4_atoms(&body[4..], depth + 1, tags),
            b"\xa9nam" if tags.title.is_none() => {
                tags.title = extract_mp4_data_text(body).and_then(clean_tag);
            }
            b"\xa9ART" if tags.artist.is_none() => {
                tags.artist = extract_mp4_data_text(body).and_then(clean_tag);
            }
            _ => {}
        }
        pos += size;
    }
}

fn extract_mp4_data_text(atom_body: &[u8]) -> Option<String> {
    let mut pos = 0;
    while pos + 8 <= atom_body.len() {
        let size = u32::from_be_bytes([
            atom_body[pos],
            atom_body[pos + 1],
            atom_body[pos + 2],
            atom_body[pos + 3],
        ]) as usize;
        let kind = &atom_body[pos + 4..pos + 8];
        if size < 8 || pos + size > atom_body.len() {
            break;
        }
        if kind == b"data" && size > 16 {
            return Some(String::from_utf8_lossy(&atom_body[pos + 16..pos + size]).into_owned());
        }
        pos += size;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id3_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
        let mut payload = vec![3u8]; // UTF-8
        payload.extend_from_slice(text.as_bytes());
        let mut frame = Vec::new();
        frame.extend_from_slice(id);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(&payload);
        frame
    }

    #[test]
    fn parses_synthetic_id3v2_artist_and_title() {
        let mut body = id3_frame(b"TPE1", "Boards of Canada");
        body.extend_from_slice(&id3_frame(b"TIT2", "Roygbiv"));
        let size = body.len();
        let mut header = vec![
            b'I',
            b'D',
            b'3',
            3,
            0,
            0,
            ((size >> 21) & 0x7f) as u8,
            ((size >> 14) & 0x7f) as u8,
            ((size >> 7) & 0x7f) as u8,
            (size & 0x7f) as u8,
        ];
        header.extend_from_slice(&body);
        let tags = parse_tags_bytes(&header);
        assert_eq!(tags.artist.as_deref(), Some("Boards of Canada"));
        assert_eq!(tags.title.as_deref(), Some("Roygbiv"));
    }

    #[test]
    fn parses_synthetic_flac_vorbis_comments() {
        let mut vc = Vec::new();
        vc.extend_from_slice(&0u32.to_le_bytes()); // vendor len
        vc.extend_from_slice(&2u32.to_le_bytes()); // 2 comments
        for c in ["artist=Tycho", "TITLE=Awake"] {
            vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
            vc.extend_from_slice(c.as_bytes());
        }
        let len = vc.len();
        let mut flac = b"fLaC".to_vec();
        flac.push(0x80 | 4); // last block + VORBIS_COMMENT
        flac.push(((len >> 16) & 0xff) as u8);
        flac.push(((len >> 8) & 0xff) as u8);
        flac.push((len & 0xff) as u8);
        flac.extend_from_slice(&vc);
        let tags = parse_tags_bytes(&flac);
        assert_eq!(tags.artist.as_deref(), Some("Tycho"));
        assert_eq!(tags.title.as_deref(), Some("Awake"));
    }

    #[test]
    fn untagged_bytes_return_empty_tags() {
        assert_eq!(parse_tags_bytes(b"not audio"), TrackTags::default());
    }
}
