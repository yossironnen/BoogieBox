//! What the shareable PNGs have in common: the BoogieMix story (`story_image.rs`) and the Listening recap
//! (`recap_image.rs`). Font, colours, cached covers and PNG encoding.
//!
//! Pure `image`/`imageproc`/`ab_glyph` (no C bindings, Windows+Linux safe). Text uses Cascadia Mono, embedded at
//! compile time: it's already the app's own CSS monospace fallback (`client/src/base.css`), and its SIL Open Font
//! License explicitly permits bundling (see `assets/fonts/LICENSE-CascadiaMono.txt`).

use ab_glyph::{FontRef, PxScale};
use image::{Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_rect_mut, text_size};
use imageproc::rect::Rect;
use std::path::{Path, PathBuf};

static FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/CascadiaMono.ttf");

pub(crate) const BG: Rgba<u8> = Rgba([9, 9, 11, 255]);
pub(crate) const SURFACE_SUBTLE: Rgba<u8> = Rgba([24, 24, 27, 255]);
pub(crate) const TEXT: Rgba<u8> = Rgba([228, 228, 231, 255]);
pub(crate) const TEXT_MUTED: Rgba<u8> = Rgba([113, 113, 122, 255]);
pub(crate) const ACCENT: Rgba<u8> = Rgba([99, 102, 241, 255]);

// Same fixed palette + rolling hash as the client's `hashToFallbackColor`
// (client/src/components/MixStoryView.tsx) — bit-identical results for ASCII
// keys (track ids are UUIDs), so the downloaded PNG and the in-app view pick
// the same fallback color for the same track.
const FALLBACK_PALETTE: [[u8; 3]; 8] = [
    [0x6d, 0x5c, 0xe0],
    [0xc2, 0x47, 0x7d],
    [0xd9, 0x77, 0x06],
    [0x1c, 0x9c, 0x6d],
    [0x2b, 0x8b, 0xd1],
    [0xa3, 0x4c, 0xd6],
    [0xc2, 0x41, 0x0c],
    [0x0e, 0x94, 0x88],
];

pub(crate) fn hash_to_fallback_color(key: &str) -> Rgba<u8> {
    let mut hash: i32 = 0;
    for c in key.chars() {
        hash = hash.wrapping_mul(31).wrapping_add(c as i32);
    }
    let idx = (hash.unsigned_abs() as usize) % FALLBACK_PALETTE.len();
    let [r, g, b] = FALLBACK_PALETTE[idx];
    Rgba([r, g, b, 255])
}

pub(crate) fn font() -> FontRef<'static> {
    FontRef::try_from_slice(FONT_BYTES).expect("bundled CascadiaMono.ttf must parse")
}

pub(crate) fn text_w(font: &FontRef, scale: f32, text: &str) -> i32 {
    text_size(PxScale::from(scale), font, text).0 as i32
}

/// Root directory for cached 300px album art thumbnails
/// (`{db_folder}/art/album/thumb/300`), as `artwork_routes.rs` writes them.
pub(crate) fn album_art_thumb_root(db_folder: &Path) -> PathBuf {
    db_folder
        .join("art")
        .join("album")
        .join("thumb")
        .join("300")
}

pub(crate) fn load_album_thumb(thumb_root: &Path, album_id: &str) -> Option<RgbaImage> {
    let cache_key = crate::artwork_cache::build_album_art_cache_key(album_id);
    let item_dir = crate::artwork_cache::cache_item_dir(thumb_root, &cache_key);
    let path = crate::artwork_cache::find_existing_cached_image(&item_dir)?;
    Some(image::open(path).ok()?.into_rgba8())
}

/// Up to four covers in a square of `size` pixels.
pub(crate) fn draw_collage(
    canvas: &mut RgbaImage,
    thumb_root: &Path,
    album_ids: &[String],
    x: i32,
    y: i32,
    size: u32,
) {
    draw_filled_rect_mut(canvas, Rect::at(x, y).of_size(size, size), SURFACE_SUBTLE);
    if album_ids.is_empty() {
        return;
    }
    let tile = size / 2;
    for (i, album_id) in album_ids.iter().take(4).enumerate() {
        let Some(thumb) = load_album_thumb(thumb_root, album_id) else {
            continue;
        };
        let resized =
            image::imageops::resize(&thumb, tile, tile, image::imageops::FilterType::Triangle);
        let tx = x + (i as i32 % 2) * tile as i32;
        let ty = y + (i as i32 / 2) * tile as i32;
        image::imageops::overlay(canvas, &resized, tx as i64, ty as i64);
    }
}

pub(crate) fn encode_png(canvas: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    canvas
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("PNG encode of an in-memory RgbaImage cannot fail");
    bytes
}
