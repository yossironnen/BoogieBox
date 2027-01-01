//! The Listening recap as a picture to keep or send (`GET /api/user/recap/image`): covers, totals and the top five
//! of each list. It never names the user.

use ab_glyph::{FontRef, PxScale};
use boogiebox_db::{
    music::EntityId,
    recap::{Recap, RecapEntry},
};
use image::{imageops, Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_rect_mut, draw_text_mut};
use imageproc::rect::Rect;
use std::path::Path;

use crate::artwork_cache::{
    build_artist_art_cache_key, cache_item_dir, find_existing_cached_image,
};
use crate::share_image::{
    album_art_thumb_root, draw_collage, encode_png, font, hash_to_fallback_color, load_album_thumb,
    text_w, ACCENT, BG, SURFACE_SUBTLE, TEXT,
};

const WIDTH: i32 = 1080;
const HEIGHT: i32 = 1350;
const MARGIN: i32 = 60;
const COLLAGE: u32 = 220;
const COLUMN_GAP: i32 = 40;
const ROWS: usize = 5;
const ROW_HEIGHT: i32 = 70;
const THUMB: u32 = 54;
/// Lighter than the story's muted grey: this picture is mostly seen small, on a phone.
const MUTED: Rgba<u8> = Rgba([161, 161, 170, 255]);

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn month_name(month: u32) -> Option<&'static str> {
    MONTHS.get((month as usize).checked_sub(1)?).copied()
}

/// "2026" or "December 2026".
fn period_name(recap: &Recap) -> String {
    match recap.month.and_then(month_name) {
        Some(month) => format!("{month} {}", recap.year),
        None => recap.year.to_string(),
    }
}

/// "Listening recap December 2026.png".
pub fn recap_image_name(recap: &Recap) -> String {
    format!("Listening recap {}.png", period_name(recap))
}

/// "History starts on August 6, 2026", from `2026-08-06`.
fn history_note(day: &str) -> Option<String> {
    let mut parts = day.split('-');
    let year = parts.next()?;
    let month = month_name(parts.next()?.parse().ok()?)?;
    let day: u32 = parts.next()?.parse().ok()?;
    Some(format!("History starts on {month} {day}, {year}"))
}

fn grouped(number: i64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn counted(number: i64, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        grouped(number),
        if number == 1 { one } else { many }
    )
}

/// Whole hours, minutes below one hour; the page words it the same way (`formatHours` in `recap.ts`).
fn hours(seconds: i64) -> String {
    if seconds < 3600 {
        return format!("{}m", (seconds as f64 / 60.0).round());
    }
    counted((seconds as f64 / 3600.0).round() as i64, "hour", "hours")
}

fn fit(font: &FontRef, scale: f32, text: &str, width: i32) -> String {
    if text_w(font, scale, text) <= width {
        return text.to_owned();
    }
    let mut kept: Vec<char> = text.chars().collect();
    while !kept.is_empty() {
        kept.pop();
        let shorter = format!("{}…", kept.iter().collect::<String>().trim_end());
        if text_w(font, scale, &shorter) <= width {
            return shorter;
        }
    }
    String::new()
}

/// Finds the picture of a list's row.
type Picture<'a> = &'a dyn Fn(&RecapEntry) -> Option<RgbaImage>;

struct Poster {
    canvas: RgbaImage,
    font: FontRef<'static>,
}

impl Poster {
    fn text(&mut self, color: Rgba<u8>, x: i32, y: i32, scale: f32, text: &str) {
        let scale = PxScale::from(scale);
        draw_text_mut(&mut self.canvas, color, x, y, scale, &self.font, text);
    }

    fn tiles(&mut self, recap: &Recap, y: i32) {
        let mut tiles = vec![
            ("Listening time", hours(recap.seconds)),
            ("Songs played", grouped(recap.plays.into())),
            ("Days with music", grouped(recap.active_days as i64)),
            (
                "Longest streak",
                counted(recap.longest_streak as i64, "day", "days"),
            ),
        ];
        if let Some(new) = &recap.new_artists {
            tiles.push(("New artists", grouped(new.count as i64)));
        }
        let width = (WIDTH - 2 * MARGIN) / tiles.len() as i32;
        for (i, (label, value)) in tiles.iter().enumerate() {
            let x = MARGIN + width * i as i32;
            self.text(TEXT, x, y, 30.0, value);
            self.text(MUTED, x, y + 40, 18.0, label);
        }
    }

    /// One list. `picture` gives a row's picture, `None` for a list without pictures.
    fn list(
        &mut self,
        title: &str,
        entries: &[RecapEntry],
        (x, y): (i32, i32),
        picture: Option<Picture>,
    ) {
        if entries.is_empty() {
            return;
        }
        self.text(ACCENT, x, y, 24.0, title);
        let column = (WIDTH - 2 * MARGIN - COLUMN_GAP) / 2;
        for (i, entry) in entries.iter().take(ROWS).enumerate() {
            let y = y + 46 + ROW_HEIGHT * i as i32;
            self.text(MUTED, x, y + 15, 22.0, &(i + 1).to_string());
            let mut left = x + 30;
            if let Some(picture) = picture {
                match picture(entry) {
                    Some(image) => {
                        let image = cover_square(&image, THUMB);
                        imageops::overlay(&mut self.canvas, &image, left.into(), y.into());
                    }
                    None => draw_filled_rect_mut(
                        &mut self.canvas,
                        Rect::at(left, y).of_size(THUMB, THUMB),
                        hash_to_fallback_color(&entry.name),
                    ),
                }
                left += THUMB as i32 + 14;
            }
            let room = x + column - left;
            let name = fit(&self.font, 21.0, &entry.name, room);
            self.text(TEXT, left, y + 2, 21.0, &name);
            let plays = counted(entry.plays.into(), "play", "plays");
            let detail = match entry.artist.as_deref().filter(|name| !name.is_empty()) {
                Some(artist) => {
                    let end = format!(" · {plays}");
                    let room = room - text_w(&self.font, 17.0, &end);
                    fit(&self.font, 17.0, artist, room) + &end
                }
                None => plays,
            };
            self.text(MUTED, left, y + 31, 17.0, &detail);
        }
    }
}

/// The middle of a picture as a square of `size` pixels.
fn cover_square(image: &RgbaImage, size: u32) -> RgbaImage {
    let (width, height) = image.dimensions();
    let side = width.min(height).max(1);
    let middle = imageops::crop_imm(
        image,
        (width - side.min(width)) / 2,
        (height - side.min(height)) / 2,
        side,
        side,
    );
    imageops::resize(
        &middle.to_image(),
        size,
        size,
        imageops::FilterType::Triangle,
    )
}

fn artist_thumb(db_folder: &Path, id: &EntityId) -> Option<RgbaImage> {
    let root = db_folder
        .join("art")
        .join("artist")
        .join("thumb")
        .join("300");
    let folder = cache_item_dir(&root, &build_artist_art_cache_key(&id.to_string()));
    let path = find_existing_cached_image(&folder)?;
    Some(image::open(path).ok()?.into_rgba8())
}

/// Draws the picture. Blocking (reads covers, works through pixels): run it in `spawn_blocking`.
pub fn render_recap_image(recap: &Recap, db_folder: &Path) -> Vec<u8> {
    let covers = album_art_thumb_root(db_folder);
    let mut poster = Poster {
        canvas: RgbaImage::from_pixel(WIDTH as u32, HEIGHT as u32, BG),
        font: font(),
    };

    let mut text_x = MARGIN;
    if recap.enough {
        let albums: Vec<String> = recap
            .albums
            .iter()
            .filter_map(|album| album.album_id.as_ref())
            .map(EntityId::to_string)
            .filter(|id| load_album_thumb(&covers, id).is_some())
            .take(4)
            .collect();
        // Fewer than four covers would leave holes; one fills the square.
        match albums.as_slice() {
            [] => {}
            [one, ..] if albums.len() < 4 => {
                if let Some(cover) = load_album_thumb(&covers, one) {
                    let cover = cover_square(&cover, COLLAGE);
                    imageops::overlay(&mut poster.canvas, &cover, MARGIN.into(), MARGIN.into());
                }
                text_x += COLLAGE as i32 + 36;
            }
            four => {
                draw_collage(&mut poster.canvas, &covers, four, MARGIN, MARGIN, COLLAGE);
                text_x += COLLAGE as i32 + 36;
            }
        }
    }
    poster.text(ACCENT, text_x, MARGIN + 34, 32.0, "Listening recap");
    poster.text(TEXT, text_x, MARGIN + 78, 74.0, &period_name(recap));

    if recap.enough {
        if let Some(note) = recap.history_from.as_deref().and_then(history_note) {
            poster.text(MUTED, text_x, MARGIN + 170, 20.0, &note);
        }
        let y = MARGIN + COLLAGE as i32 + 40;
        draw_filled_rect_mut(
            &mut poster.canvas,
            Rect::at(0, y - 20).of_size(WIDTH as u32, 100),
            SURFACE_SUBTLE,
        );
        poster.tiles(recap, y);

        let album_cover = |entry: &RecapEntry| {
            let id = entry.album_id.as_ref()?;
            load_album_thumb(&covers, &id.to_string())
        };
        let artist_photo = |entry: &RecapEntry| artist_thumb(db_folder, entry.id.as_ref()?);
        let left = MARGIN;
        let right = MARGIN + (WIDTH - 2 * MARGIN + COLUMN_GAP) / 2;
        let top = y + 125;
        let bottom = top + 46 + ROW_HEIGHT * ROWS as i32 + 24;
        poster.list(
            "Top artists",
            &recap.artists,
            (left, top),
            Some(&artist_photo),
        );
        poster.list(
            "Top albums",
            &recap.albums,
            (right, top),
            Some(&album_cover),
        );
        poster.list(
            "Top songs",
            &recap.tracks,
            (left, bottom),
            Some(&album_cover),
        );
        poster.list("Top genres", &recap.genres, (right, bottom), None);
    } else {
        let y = MARGIN + COLLAGE as i32 + 40;
        poster.text(
            MUTED,
            MARGIN,
            y,
            28.0,
            "Not enough plays in this period yet",
        );
    }

    let footer = "Made with BoogieBox";
    let x = WIDTH - MARGIN - text_w(&poster.font, 16.0, footer);
    poster.text(MUTED, x, HEIGHT - 50, 16.0, footer);
    encode_png(&poster.canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, artist: Option<&str>) -> RecapEntry {
        RecapEntry {
            id: Some(EntityId::Str(format!("id-{name}"))),
            name: name.into(),
            artist: artist.map(str::to_owned),
            album_id: Some(EntityId::Str("album".into())),
            plays: 1,
            seconds: 60,
        }
    }

    fn recap(enough: bool) -> Recap {
        let entries = |count: usize| {
            let long = "A very long name that cannot fit in half of the picture";
            (0..count).map(|_| entry(long, Some(long))).collect()
        };
        Recap {
            year: 2026,
            month: None,
            enough,
            history_from: Some("2026-08-06".into()),
            plays: 1234,
            skipped: 3,
            seconds: 261_720,
            active_days: 96,
            longest_streak: 1,
            new_artists: None,
            artists: entries(50),
            albums: entries(3),
            tracks: entries(0),
            genres: entries(5),
            by_month: Vec::new(),
            by_hour: Vec::new(),
            by_decade: Vec::new(),
        }
    }

    #[test]
    fn words_match_the_page() {
        let mut recap = recap(true);
        assert_eq!(recap_image_name(&recap), "Listening recap 2026.png");
        recap.month = Some(12);
        assert_eq!(period_name(&recap), "December 2026");
        assert_eq!(
            history_note("2026-08-06").as_deref(),
            Some("History starts on August 6, 2026")
        );
        assert_eq!(history_note("2026-13-06"), None);
        let said = [0, 90, 3600, 261_720, 4_000_000].map(hours);
        assert_eq!(said, ["0m", "2m", "1 hour", "73 hours", "1,111 hours"]);
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn long_names_are_cut_to_their_room() {
        let font = font();
        assert_eq!(fit(&font, 20.0, "Short", 400), "Short");
        let cut = fit(&font, 20.0, "Un été à l'hôtel de la gare", 150);
        assert!(cut.ends_with('…') && text_w(&font, 20.0, &cut) <= 150);
        assert_eq!(fit(&font, 20.0, "Name", 0), "");
    }

    #[test]
    fn full_and_empty_recaps_are_drawn() {
        // No cached pictures there.
        let folder = Path::new("no-such-data-folder");
        let full = image::load_from_memory(&render_recap_image(&recap(true), folder));
        let full = full.unwrap().into_rgba8();
        assert_eq!(full.dimensions(), (1080, 1350));
        let empty = image::load_from_memory(&render_recap_image(&recap(false), folder));
        let empty = empty.unwrap().into_rgba8();
        // The lists are only there when there is enough to show.
        let drawn =
            |image: &RgbaImage| image.rows().skip(500).take(600).flatten().any(|p| *p != BG);
        assert!(drawn(&full));
        assert!(!drawn(&empty));
    }

    #[test]
    fn pictures_are_cropped_not_squeezed() {
        let wide = RgbaImage::from_fn(300, 100, |x, _| {
            if (100..200).contains(&x) {
                TEXT
            } else {
                ACCENT
            }
        });
        let square = cover_square(&wide, 54);
        assert_eq!(square.dimensions(), (54, 54));
        assert!(square.pixels().all(|pixel| *pixel == TEXT));
    }
}
