//! Cover art embedded in audio files, used after `folder.jpg` and before online providers.
//!
//! Reads ID3v2.2–2.4 `PIC`/`APIC` frames (MP3), FLAC `PICTURE` blocks, Vorbis-comment
//! `METADATA_BLOCK_PICTURE`/`COVERART` (FLAC, Ogg Vorbis, Opus) and MP4 `covr` (M4A, AAC, ALAC).
//! Only JPEG and PNG are taken, which is what the thumbnailer reads; the front cover wins, then the
//! first picture.

use std::fs;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine};

use crate::scanner::{mp4_child, mp4_children, read_mp4_metadata_region, syncsafe_u32};

/// Largest tag, metadata block or Ogg comment packet read into memory.
const MAX_TAG_BYTES: usize = 16 * 1024 * 1024;
/// ID3/FLAC picture type "Cover (front)".
const FRONT_COVER: u32 = 3;

/// An embedded picture ready to cache: the image bytes and their file extension (`.jpg` or `.png`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedCover {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
}

struct Picture {
    kind: Option<u32>,
    data: Vec<u8>,
}

/// The cover embedded in `path`, if its format carries one this module reads. Blocking file I/O.
pub fn read_embedded_cover(path: &Path) -> Option<EmbeddedCover> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let pictures = match ext.as_str() {
        "mp3" => id3v2_pictures(path),
        "flac" => flac_pictures(path),
        "ogg" | "opus" => ogg_pictures(path),
        "m4a" | "aac" | "alac" | "mp4" => mp4_pictures(path),
        _ => None,
    }?;
    choose_cover(pictures)
}

fn choose_cover(pictures: Vec<Picture>) -> Option<EmbeddedCover> {
    let mut first = None;
    for picture in pictures {
        let Some(ext) = image_ext(&picture.data) else {
            continue;
        };
        let cover = EmbeddedCover {
            bytes: picture.data,
            ext,
        };
        if picture.kind == Some(FRONT_COVER) {
            return Some(cover);
        }
        first.get_or_insert(cover);
    }
    first
}

/// The extension for JPEG/PNG data, sniffed from the bytes (tag MIME types are often wrong).
fn image_ext(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(".jpg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(".png")
    } else {
        None
    }
}

fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn le_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

// ── ID3v2 (MP3) ─────────────────────────────────────────────────────────────────

fn id3v2_pictures(path: &Path) -> Option<Vec<Picture>> {
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0_u8; 10];
    file.read_exact(&mut header).ok()?;
    if &header[0..3] != b"ID3" {
        return None;
    }
    let size = syncsafe_u32(&header[6..10]) as usize;
    if size > MAX_TAG_BYTES {
        return None;
    }
    let mut data = vec![0_u8; size];
    file.read_exact(&mut data).ok()?;
    Some(parse_id3v2_pictures(header[3], header[5], data))
}

/// Pictures in an ID3v2 tag body (`data` follows the 10-byte header; `major`/`flags` come from it).
fn parse_id3v2_pictures(major: u8, flags: u8, mut data: Vec<u8>) -> Vec<Picture> {
    let mut pictures = Vec::new();
    if !(2..=4).contains(&major) {
        return pictures;
    }
    let tag_unsync = flags & 0x80 != 0;
    if tag_unsync && major < 4 {
        // 2.2/2.3 unsynchronise the whole tag; 2.4 does it per frame.
        data = remove_unsync(&data);
    }
    let mut offset = 0;
    if flags & 0x40 != 0 {
        match major {
            2 => return pictures, // 2.2 used this bit for compression, which nothing supports.
            3 => offset = 4 + be_u32(&data, 0).unwrap_or(0) as usize,
            _ => offset = data.get(0..4).map_or(0, |b| syncsafe_u32(b) as usize),
        }
    }
    let (id_len, header_len) = if major == 2 { (3, 6) } else { (4, 10) };
    while offset + header_len <= data.len() {
        let id = &data[offset..offset + id_len];
        if id[0] == 0 {
            break; // padding
        }
        let size = match major {
            2 => {
                let b = &data[offset + 3..offset + 6];
                (usize::from(b[0]) << 16) | (usize::from(b[1]) << 8) | usize::from(b[2])
            }
            3 => be_u32(&data, offset + 4).unwrap_or(0) as usize,
            _ => syncsafe_u32(&data[offset + 4..offset + 8]) as usize,
        };
        let format_flags = if major == 2 { 0 } else { data[offset + 9] };
        let is_picture = if major == 2 {
            id == b"PIC"
        } else {
            id == b"APIC"
        };
        offset += header_len;
        if size == 0 || offset + size > data.len() {
            break;
        }
        let frame = &data[offset..offset + size];
        offset += size;
        if !is_picture {
            continue;
        }
        let picture = match major {
            // 2.3: 0x80 compressed, 0x40 encrypted.
            3 if format_flags & 0xC0 != 0 => None,
            3 => parse_apic(major, frame),
            // 2.4: 0x08 compressed, 0x04 encrypted, 0x02 unsynchronised, 0x01 data length indicator.
            4 if format_flags & 0x0C != 0 => None,
            4 => {
                let body = if format_flags & 0x01 != 0 {
                    frame.get(4..).unwrap_or_default()
                } else {
                    frame
                };
                if format_flags & 0x02 != 0 || tag_unsync {
                    parse_apic(major, &remove_unsync(body))
                } else {
                    parse_apic(major, body)
                }
            }
            _ => parse_apic(major, frame),
        };
        pictures.extend(picture);
    }
    pictures
}

/// `APIC` (2.3/2.4: encoding, MIME, type, description, data) or `PIC` (2.2: encoding, 3-char format, …).
fn parse_apic(major: u8, frame: &[u8]) -> Option<Picture> {
    let encoding = *frame.first()?;
    let mut pos = 1;
    if major == 2 {
        pos += 3;
    } else {
        pos += frame.get(pos..)?.iter().position(|b| *b == 0)? + 1;
    }
    let kind = u32::from(*frame.get(pos)?);
    pos += 1;
    pos = if matches!(encoding, 1 | 2) {
        // UTF-16 description: ends at the first aligned 00 00.
        let mut end = None;
        let mut i = pos;
        while i + 1 < frame.len() {
            if frame[i] == 0 && frame[i + 1] == 0 {
                end = Some(i + 2);
                break;
            }
            i += 2;
        }
        end?
    } else {
        pos + frame.get(pos..)?.iter().position(|b| *b == 0)? + 1
    };
    Some(Picture {
        kind: Some(kind),
        data: frame.get(pos..)?.to_vec(),
    })
}

/// Undoes ID3 unsynchronisation (`FF 00` → `FF`).
fn remove_unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        if data[i] == 0xFF && data.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

// ── FLAC ───────────────────────────────────────────────────────────────────────

fn flac_pictures(path: &Path) -> Option<Vec<Picture>> {
    let mut file = fs::File::open(path).ok()?;
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic).ok()?;
    if &magic[0..3] == b"ID3" {
        // Some taggers prepend a non-standard ID3v2 tag before the fLaC marker.
        let mut rest = [0_u8; 6];
        file.read_exact(&mut rest).ok()?;
        let tag_size = u64::from(syncsafe_u32(&rest[2..6]));
        file.seek(SeekFrom::Start(10 + tag_size)).ok()?;
        file.read_exact(&mut magic).ok()?;
    }
    if &magic != b"fLaC" {
        return None;
    }
    let mut pictures = Vec::new();
    for _ in 0..128 {
        let mut header = [0_u8; 4];
        file.read_exact(&mut header).ok()?;
        let is_last = header[0] & 0x80 != 0;
        let block_type = header[0] & 0x7f;
        let length =
            (usize::from(header[1]) << 16) | (usize::from(header[2]) << 8) | usize::from(header[3]);
        if block_type == 6 || block_type == 4 {
            let mut block = vec![0_u8; length];
            file.read_exact(&mut block).ok()?;
            if block_type == 6 {
                pictures.extend(parse_flac_picture(&block));
            } else {
                pictures.extend(vorbis_comment_pictures(&block));
            }
        } else {
            file.seek(SeekFrom::Current(length as i64)).ok()?;
        }
        if is_last {
            break;
        }
    }
    Some(pictures)
}

/// A FLAC `PICTURE` block body (also the payload of Vorbis `METADATA_BLOCK_PICTURE`).
fn parse_flac_picture(block: &[u8]) -> Option<Picture> {
    let kind = be_u32(block, 0)?;
    let mime_len = be_u32(block, 4)? as usize;
    let desc_at = 8usize.checked_add(mime_len)?;
    let desc_len = be_u32(block, desc_at)? as usize;
    // Width, height, colour depth and palette size (4 × u32) follow the description.
    let data_len_at = desc_at
        .checked_add(4)?
        .checked_add(desc_len)?
        .checked_add(16)?;
    let data_len = be_u32(block, data_len_at)? as usize;
    let data_at = data_len_at + 4;
    Some(Picture {
        kind: Some(kind),
        data: block.get(data_at..data_at.checked_add(data_len)?)?.to_vec(),
    })
}

// ── Vorbis comments (FLAC, Ogg Vorbis, Opus) ───────────────────────────────────

/// Pictures in a Vorbis comment block, starting at the vendor-string length.
fn vorbis_comment_pictures(data: &[u8]) -> Vec<Picture> {
    let mut pictures = Vec::new();
    let Some(vendor_len) = le_u32(data, 0) else {
        return pictures;
    };
    let mut pos = 4 + vendor_len as usize;
    let Some(count) = le_u32(data, pos) else {
        return pictures;
    };
    pos += 4;
    for _ in 0..count {
        let Some(len) = le_u32(data, pos) else { break };
        pos += 4;
        let Some(comment) = data.get(pos..pos + len as usize) else {
            break;
        };
        pos += len as usize;
        let Some(eq) = comment.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (key, value) = (&comment[..eq], &comment[eq + 1..]);
        if key.eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE") {
            if let Ok(block) = STANDARD.decode(value) {
                pictures.extend(parse_flac_picture(&block));
            }
        } else if key.eq_ignore_ascii_case(b"COVERART") {
            // Legacy: base64 image data with no picture type.
            if let Ok(data) = STANDARD.decode(value) {
                pictures.push(Picture { kind: None, data });
            }
        }
    }
    pictures
}

// ── Ogg (Vorbis, Opus) ─────────────────────────────────────────────────────────

fn ogg_pictures(path: &Path) -> Option<Vec<Picture>> {
    let file = fs::File::open(path).ok()?;
    let packets = read_ogg_packets(BufReader::new(file), 2)?;
    let comment = packets.get(1)?;
    let body = if let Some(rest) = comment.strip_prefix(b"\x03vorbis") {
        rest
    } else {
        comment.strip_prefix(b"OpusTags")?
    };
    Some(vorbis_comment_pictures(body))
}

/// The first `want` packets of the file's first logical stream. A cover makes the comment packet span
/// many pages, which is why this reassembles packets instead of scanning a fixed head.
fn read_ogg_packets(mut reader: impl Read, want: usize) -> Option<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    let mut current = Vec::new();
    let mut serial = None;
    let mut total = 0usize;
    while packets.len() < want {
        let mut header = [0_u8; 27];
        if reader.read_exact(&mut header).is_err() {
            break;
        }
        if &header[0..4] != b"OggS" {
            return None;
        }
        let page_serial = le_u32(&header, 14)?;
        let mut lacing = vec![0_u8; usize::from(header[26])];
        reader.read_exact(&mut lacing).ok()?;
        let mut body = vec![0_u8; lacing.iter().map(|l| usize::from(*l)).sum()];
        reader.read_exact(&mut body).ok()?;
        if *serial.get_or_insert(page_serial) != page_serial {
            continue;
        }
        let mut pos = 0;
        for len in lacing.iter().map(|l| usize::from(*l)) {
            current.extend_from_slice(&body[pos..pos + len]);
            pos += len;
            total += len;
            if total > MAX_TAG_BYTES {
                return None;
            }
            if len < 255 {
                packets.push(std::mem::take(&mut current));
                if packets.len() == want {
                    break;
                }
            }
        }
    }
    Some(packets)
}

// ── MP4 (M4A, AAC, ALAC) ───────────────────────────────────────────────────────

fn mp4_pictures(path: &Path) -> Option<Vec<Picture>> {
    let region = read_mp4_metadata_region(path).ok()?;
    Some(parse_mp4_pictures(&region))
}

/// `covr` pictures under `moov/udta/meta/ilst` (or `moov/meta/ilst`); `region` holds the `moov` atom.
fn parse_mp4_pictures(region: &[u8]) -> Vec<Picture> {
    let Some(moov) = mp4_child(region, b"moov") else {
        return Vec::new();
    };
    let meta = mp4_child(moov, b"udta")
        .and_then(|udta| mp4_child(udta, b"meta"))
        .or_else(|| mp4_child(moov, b"meta"));
    let Some(meta) = meta else {
        return Vec::new();
    };
    // `meta` is a full box (4 bytes of version/flags first), except in some QuickTime-style files.
    let children = if meta.get(4..8) == Some(b"hdlr".as_slice()) {
        meta
    } else {
        meta.get(4..).unwrap_or_default()
    };
    let Some(covr) = mp4_child(children, b"ilst").and_then(|ilst| mp4_child(ilst, b"covr")) else {
        return Vec::new();
    };
    mp4_children(covr)
        .filter(|(kind, _)| kind == b"data")
        // A `data` atom starts with a 4-byte type indicator (13 JPEG, 14 PNG) and a 4-byte locale.
        .filter_map(|(_, payload)| payload.get(8..))
        .map(|data| Picture {
            kind: None,
            data: data.to_vec(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bb-embedded-art-{}", uuid::Uuid::now_v7()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn cleanup(path: &Path) {
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    fn syncsafe(n: usize) -> [u8; 4] {
        [
            ((n >> 21) & 0x7f) as u8,
            ((n >> 14) & 0x7f) as u8,
            ((n >> 7) & 0x7f) as u8,
            (n & 0x7f) as u8,
        ]
    }

    fn apic(kind: u8, image: &[u8]) -> Vec<u8> {
        let mut body = vec![0];
        body.extend_from_slice(b"image/jpeg\0");
        body.push(kind);
        body.extend_from_slice(b"desc\0");
        body.extend_from_slice(image);
        body
    }

    fn id3_frame(major: u8, id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut frame = id.to_vec();
        if major == 4 {
            frame.extend_from_slice(&syncsafe(body.len()));
        } else {
            frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        }
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(body);
        frame
    }

    fn id3_tag(major: u8, frames: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = frames.concat();
        let mut tag = b"ID3".to_vec();
        tag.extend_from_slice(&[major, 0, 0]);
        tag.extend_from_slice(&syncsafe(body.len() + 16));
        tag.extend_from_slice(&body);
        tag.extend_from_slice(&[0; 16]); // padding
        tag
    }

    fn flac_picture_block(kind: u32, image: &[u8]) -> Vec<u8> {
        let mut block = kind.to_be_bytes().to_vec();
        block.extend_from_slice(&10u32.to_be_bytes());
        block.extend_from_slice(b"image/jpeg");
        block.extend_from_slice(&0u32.to_be_bytes());
        block.extend_from_slice(&[0; 16]);
        block.extend_from_slice(&(image.len() as u32).to_be_bytes());
        block.extend_from_slice(image);
        block
    }

    fn vorbis_comments(comments: &[Vec<u8>]) -> Vec<u8> {
        let mut data = 3u32.to_le_bytes().to_vec();
        data.extend_from_slice(b"bb!");
        data.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for comment in comments {
            data.extend_from_slice(&(comment.len() as u32).to_le_bytes());
            data.extend_from_slice(comment);
        }
        data
    }

    fn picture_comment(kind: u32, image: &[u8]) -> Vec<u8> {
        let mut comment = b"METADATA_BLOCK_PICTURE=".to_vec();
        comment.extend_from_slice(STANDARD.encode(flac_picture_block(kind, image)).as_bytes());
        comment
    }

    #[test]
    fn mp3_front_cover_wins_over_an_earlier_picture() {
        let tag = id3_tag(
            3,
            &[
                id3_frame(3, b"TIT2", b"\0Song"),
                id3_frame(3, b"APIC", &apic(4, PNG)),
                id3_frame(3, b"APIC", &apic(3, JPEG)),
            ],
        );
        let mut file = tag;
        file.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        let path = temp_file("song.mp3", &file);
        let cover = read_embedded_cover(&path).expect("cover");
        assert_eq!(cover.ext, ".jpg");
        assert_eq!(cover.bytes, JPEG);
        cleanup(&path);
    }

    #[test]
    fn id3v24_frame_with_unsync_and_length_indicator() {
        let image = [0xFF, 0xD8, 0xFF, 0x00, 0xE0, 9];
        let body = apic(3, &image);
        let mut unsynced = Vec::new();
        for (i, b) in body.iter().enumerate() {
            unsynced.push(*b);
            if *b == 0xFF && body.get(i + 1).is_some_and(|n| *n == 0 || *n >= 0xE0) {
                unsynced.push(0);
            }
        }
        let mut payload = syncsafe(body.len()).to_vec();
        payload.extend_from_slice(&unsynced);
        let mut frame = b"APIC".to_vec();
        frame.extend_from_slice(&syncsafe(payload.len()));
        frame.extend_from_slice(&[0, 0x03]);
        frame.extend_from_slice(&payload);
        let pictures = parse_id3v2_pictures(4, 0, frame);
        let cover = choose_cover(pictures).expect("cover");
        assert_eq!(cover.bytes, image);
    }

    #[test]
    fn id3v22_pic_and_utf16_description() {
        let mut body = vec![1];
        body.extend_from_slice(b"PNG");
        body.push(3);
        body.extend_from_slice(&[0xFF, 0xFE, b'x', 0, 0, 0]);
        body.extend_from_slice(PNG);
        let mut frame = b"PIC".to_vec();
        frame.extend_from_slice(&[0, 0, body.len() as u8]);
        frame.extend_from_slice(&body);
        let cover = choose_cover(parse_id3v2_pictures(2, 0, frame)).expect("cover");
        assert_eq!(cover.ext, ".png");
        assert_eq!(cover.bytes, PNG);
    }

    #[test]
    fn mp3_without_a_picture_has_no_cover() {
        let tag = id3_tag(4, &[id3_frame(4, b"TIT2", b"\0Song")]);
        let path = temp_file("plain.mp3", &tag);
        assert!(read_embedded_cover(&path).is_none());
        cleanup(&path);
    }

    #[test]
    fn flac_picture_block_and_vorbis_picture() {
        let mut file = b"fLaC".to_vec();
        let streaminfo = [0_u8; 34];
        file.extend_from_slice(&[0, 0, 0, 34]);
        file.extend_from_slice(&streaminfo);
        let comments = vorbis_comments(&[b"TITLE=Song".to_vec(), picture_comment(0, PNG)]);
        file.push(4);
        file.extend_from_slice(&(comments.len() as u32).to_be_bytes()[1..]);
        file.extend_from_slice(&comments);
        let picture = flac_picture_block(3, JPEG);
        file.push(0x80 | 6);
        file.extend_from_slice(&(picture.len() as u32).to_be_bytes()[1..]);
        file.extend_from_slice(&picture);
        let path = temp_file("song.flac", &file);
        let cover = read_embedded_cover(&path).expect("cover");
        assert_eq!(
            cover.bytes, JPEG,
            "front cover block beats the other picture"
        );
        cleanup(&path);
    }

    fn ogg_page(serial: u32, seq: u32, packet_parts: &[(&[u8], bool)]) -> Vec<u8> {
        // Each part is a slice of packet bytes and whether the packet ends on this page.
        let mut lacing = Vec::new();
        let mut body = Vec::new();
        for (part, ends) in packet_parts {
            let mut left = part.len();
            while left >= 255 {
                lacing.push(255);
                left -= 255;
            }
            if *ends {
                lacing.push(left as u8);
            } else {
                assert_eq!(left, 0, "unterminated parts must be multiples of 255");
            }
            body.extend_from_slice(part);
        }
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0, 0]);
        page.extend_from_slice(&[0; 8]);
        page.extend_from_slice(&serial.to_le_bytes());
        page.extend_from_slice(&seq.to_le_bytes());
        page.extend_from_slice(&[0; 4]);
        page.push(lacing.len() as u8);
        page.extend_from_slice(&lacing);
        page.extend_from_slice(&body);
        page
    }

    #[test]
    fn opus_cover_spanning_pages() {
        let image: Vec<u8> = [JPEG, &[7_u8; 600]].concat();
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&vorbis_comments(&[picture_comment(3, &image)]));
        let split = 255 * 2;
        let mut file = ogg_page(7, 0, &[(b"OpusHead\x01\x02", true)]);
        file.extend_from_slice(&ogg_page(7, 1, &[(&tags[..split], false)]));
        file.extend_from_slice(&ogg_page(7, 2, &[(&tags[split..], true)]));
        let path = temp_file("song.opus", &file);
        let cover = read_embedded_cover(&path).expect("cover");
        assert_eq!(cover.bytes, image);
        cleanup(&path);
    }

    fn mp4_box(kind: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut b = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(payload);
        b
    }

    #[test]
    fn m4a_covr_after_mdat() {
        let mut data = 14u32.to_be_bytes().to_vec();
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(PNG);
        let covr = mp4_box(b"covr", &mp4_box(b"data", &data));
        let ilst = mp4_box(b"ilst", &covr);
        let hdlr = mp4_box(b"hdlr", &[0; 25]);
        let meta = mp4_box(b"meta", &[[0_u8; 4].as_slice(), &hdlr, &ilst].concat());
        let moov = mp4_box(b"moov", &mp4_box(b"udta", &meta));
        let file = [
            mp4_box(b"ftyp", b"M4A \0\0\0\0"),
            mp4_box(b"mdat", &[0; 64]),
            moov,
        ]
        .concat();
        let path = temp_file("song.m4a", &file);
        let cover = read_embedded_cover(&path).expect("cover");
        assert_eq!(cover.ext, ".png");
        assert_eq!(cover.bytes, PNG);
        cleanup(&path);
    }

    #[test]
    fn non_image_pictures_and_other_formats_are_ignored() {
        let tag = id3_tag(3, &[id3_frame(3, b"APIC", &apic(3, b"GIF89a..."))]);
        let path = temp_file("gif.mp3", &tag);
        assert!(read_embedded_cover(&path).is_none());
        cleanup(&path);
        let wav = temp_file("song.wav", b"RIFF");
        assert!(read_embedded_cover(&wav).is_none());
        cleanup(&wav);
    }
}
