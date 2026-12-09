//! Which metadata providers a lookup asks, and in what order (ADR-0016). Every provider chain reads its order
//! here; none hard-codes it. Today only the built-in order exists; the admin's custom order (Settings ›
//! Integrations, `metadataProviderOrder`) comes in a later phase of `wip/keyless-metadata-first-plan.md`.
//!
//! Local sources (folder images, embedded art, tags) are not providers: they always come first and are not
//! listed here.

use rusqlite::Connection;

/// An online metadata source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provider {
    /// MusicBrainz (keyless; through the shared request queue).
    MusicBrainz,
    /// Cover Art Archive (keyless, by MusicBrainz release or release-group id).
    CoverArtArchive,
    /// Deezer public API (keyless).
    Deezer,
    /// TheAudioDB with its free key (keyless; artist photos by MusicBrainz id).
    TheAudioDb,
    /// Discogs (needs the admin's personal access token).
    Discogs,
    /// Spotify (needs the admin's app client id and secret).
    Spotify,
}

impl Provider {
    /// Stable id, as stored in settings and provider usage stats.
    pub fn id(self) -> &'static str {
        match self {
            Self::MusicBrainz => "musicbrainz",
            Self::CoverArtArchive => "coverartarchive",
            Self::Deezer => "deezer",
            Self::TheAudioDb => "theaudiodb",
            Self::Discogs => "discogs",
            Self::Spotify => "spotify",
        }
    }

    /// True when the provider only works once the admin has set up a key.
    pub fn needs_key(self) -> bool {
        matches!(self, Self::Discogs | Self::Spotify)
    }
}

/// A kind of data the providers are asked for; each has its own order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataKind {
    /// Album front covers.
    AlbumCovers,
    /// Album release type, record label, year (when tags have none) and styles.
    AlbumDetails,
    /// Artist photos.
    ArtistPhotos,
}

/// The built-in order for `kind`. Phase 0 of the plan measured it: for covers, Cover Art Archive answers
/// most often and is curated; Deezer fills a further 12 % of coverless albums; Discogs, when set up, catches
/// part of the rest. For album details, MusicBrainz agrees with Discogs/Spotify on 89 % of the albums they
/// typed and classifies far more (61 of 103 albums they had left as plain "album" on the dev library), so it
/// leads even when keys are set; Deezer is left out (its types and labels disagree, see the plan's phase 0).
/// Artist photos keep the order they always had (Deezer, Discogs, Spotify), with TheAudioDB added after Deezer
/// for artists with a MusicBrainz id.
pub fn default_order(kind: DataKind) -> &'static [Provider] {
    match kind {
        DataKind::AlbumCovers => &[
            Provider::CoverArtArchive,
            Provider::Deezer,
            Provider::Discogs,
        ],
        DataKind::AlbumDetails => &[Provider::MusicBrainz, Provider::Discogs, Provider::Spotify],
        DataKind::ArtistPhotos => &[
            Provider::Deezer,
            Provider::TheAudioDb,
            Provider::Discogs,
            Provider::Spotify,
        ],
    }
}

/// What this install can use right now.
#[derive(Clone, Debug, Default)]
pub struct Availability {
    /// The keyless switch (`radioKeylessProviders`, default on): off means no keyless provider is asked.
    pub keyless_on: bool,
    /// The Discogs token, when one is set.
    pub discogs_token: Option<String>,
    /// The Spotify app's client id and secret, when both are set.
    pub spotify: Option<(String, String)>,
}

impl Availability {
    /// Reads the switch and the keys from settings.
    pub fn load(conn: &Connection) -> Self {
        let get = |key: &str| {
            boogiebox_db::artwork::get_setting(conn, key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        Self {
            keyless_on: get("radioKeylessProviders").is_none_or(|v| v != "false"),
            discogs_token: get("discogsToken"),
            spotify: get("spotifyClientId").zip(get("spotifyClientSecret")),
        }
    }

    /// True when `provider` can be asked: its key is set, or it is keyless and the switch is on.
    pub fn can_use(&self, provider: Provider) -> bool {
        match provider {
            Provider::Discogs => self.discogs_token.is_some(),
            Provider::Spotify => self.spotify.is_some(),
            Provider::MusicBrainz
            | Provider::CoverArtArchive
            | Provider::Deezer
            | Provider::TheAudioDb => self.keyless_on,
        }
    }
}

/// The providers to ask for `kind`, in order, leaving out the ones this install can't use.
pub fn effective_order(kind: DataKind, availability: &Availability) -> Vec<Provider> {
    default_order(kind)
        .iter()
        .copied()
        .filter(|p| availability.can_use(*p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn_with(settings: &[(&str, &str)]) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT)")
            .unwrap();
        for (k, v) in settings {
            conn.execute("INSERT INTO settings(key, value) VALUES (?1, ?2)", [k, v])
                .unwrap();
        }
        conn
    }

    #[test]
    fn covers_use_keyless_providers_first_and_discogs_only_with_a_token() {
        let none = Availability::load(&conn_with(&[]));
        assert_eq!(
            effective_order(DataKind::AlbumCovers, &none),
            [Provider::CoverArtArchive, Provider::Deezer]
        );
        let keyed = Availability::load(&conn_with(&[("discogsToken", " tok ")]));
        assert_eq!(keyed.discogs_token.as_deref(), Some("tok"));
        assert_eq!(
            effective_order(DataKind::AlbumCovers, &keyed),
            [
                Provider::CoverArtArchive,
                Provider::Deezer,
                Provider::Discogs
            ]
        );
    }

    #[test]
    fn album_details_ask_musicbrainz_first_and_keyed_providers_only_when_set_up() {
        let none = Availability::load(&conn_with(&[]));
        assert_eq!(
            effective_order(DataKind::AlbumDetails, &none),
            [Provider::MusicBrainz]
        );
        let keyed = Availability::load(&conn_with(&[
            ("discogsToken", "tok"),
            ("spotifyClientId", "id"),
            ("spotifyClientSecret", "secret"),
        ]));
        assert_eq!(
            effective_order(DataKind::AlbumDetails, &keyed),
            [Provider::MusicBrainz, Provider::Discogs, Provider::Spotify]
        );
        let half = Availability::load(&conn_with(&[("spotifyClientId", "id")]));
        assert!(
            !half.can_use(Provider::Spotify),
            "both id and secret are needed"
        );
    }

    #[test]
    fn artist_photos_add_theaudiodb_after_deezer() {
        let keyed = Availability::load(&conn_with(&[
            ("discogsToken", "tok"),
            ("spotifyClientId", "id"),
            ("spotifyClientSecret", "secret"),
        ]));
        assert_eq!(
            effective_order(DataKind::ArtistPhotos, &keyed),
            [
                Provider::Deezer,
                Provider::TheAudioDb,
                Provider::Discogs,
                Provider::Spotify
            ]
        );
        let off = Availability::load(&conn_with(&[("radioKeylessProviders", "false")]));
        assert!(effective_order(DataKind::ArtistPhotos, &off).is_empty());
    }

    #[test]
    fn the_keyless_switch_leaves_only_keyed_providers() {
        let off = Availability::load(&conn_with(&[
            ("radioKeylessProviders", "false"),
            ("discogsToken", "tok"),
        ]));
        assert_eq!(
            effective_order(DataKind::AlbumCovers, &off),
            [Provider::Discogs]
        );
        let empty_token = Availability::load(&conn_with(&[("discogsToken", "  ")]));
        assert!(!empty_token.can_use(Provider::Discogs));
    }
}
