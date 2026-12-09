//! Which metadata providers a lookup asks, and in what order (ADR-0016). Every provider chain reads its order
//! here; none hard-codes it. The order is the built-in one unless an admin chose a custom order in Settings ›
//! Integrations (setting `metadataProviderOrder`). Providers that can't be used (no key, or the keyless switch
//! off) are skipped either way.
//!
//! Local sources (folder images, embedded art, tags) are not providers: they always come first and are not
//! listed here.

use rusqlite::Connection;
use serde_json::{json, Value};

/// The setting holding the admin's choice.
pub const ORDER_SETTING: &str = "metadataProviderOrder";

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

    /// The provider for a stable id.
    pub fn from_id(id: &str) -> Option<Self> {
        ALL_PROVIDERS.iter().copied().find(|p| p.id() == id)
    }

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Self::MusicBrainz => "MusicBrainz",
            Self::CoverArtArchive => "Cover Art Archive",
            Self::Deezer => "Deezer",
            Self::TheAudioDb => "TheAudioDB",
            Self::Discogs => "Discogs",
            Self::Spotify => "Spotify",
        }
    }
}

const ALL_PROVIDERS: &[Provider] = &[
    Provider::MusicBrainz,
    Provider::CoverArtArchive,
    Provider::Deezer,
    Provider::TheAudioDb,
    Provider::Discogs,
    Provider::Spotify,
];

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

/// Every kind, in the order Settings shows them.
pub const ALL_KINDS: &[DataKind] = &[
    DataKind::AlbumCovers,
    DataKind::AlbumDetails,
    DataKind::ArtistPhotos,
];

impl DataKind {
    /// Key in the `metadataProviderOrder` setting and the API.
    pub fn key(self) -> &'static str {
        match self {
            Self::AlbumCovers => "albumCovers",
            Self::AlbumDetails => "albumDetails",
            Self::ArtistPhotos => "artistPhotos",
        }
    }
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

/// The admin's custom order for every kind (only stored lists that survived normalisation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomOrder {
    album_covers: Vec<Provider>,
    album_details: Vec<Provider>,
    artist_photos: Vec<Provider>,
}

impl CustomOrder {
    fn list(&self, kind: DataKind) -> &[Provider] {
        match kind {
            DataKind::AlbumCovers => &self.album_covers,
            DataKind::AlbumDetails => &self.album_details,
            DataKind::ArtistPhotos => &self.artist_photos,
        }
    }

    fn list_mut(&mut self, kind: DataKind) -> &mut Vec<Provider> {
        match kind {
            DataKind::AlbumCovers => &mut self.album_covers,
            DataKind::AlbumDetails => &mut self.album_details,
            DataKind::ArtistPhotos => &mut self.artist_photos,
        }
    }
}

/// A stored list made whole: unknown ids, duplicates and providers that can't serve `kind` dropped, and the
/// providers it leaves out (one added by a later release, say) appended in the built-in order.
fn complete_list(kind: DataKind, stored: &Value) -> Vec<Provider> {
    let allowed = default_order(kind);
    let mut list: Vec<Provider> = Vec::new();
    for id in stored
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if let Some(p) = Provider::from_id(id) {
            if allowed.contains(&p) && !list.contains(&p) {
                list.push(p);
            }
        }
    }
    for p in allowed {
        if !list.contains(p) {
            list.push(*p);
        }
    }
    list
}

/// Reads the setting: `Some` only in custom mode.
fn parse_custom(raw: &str) -> Option<CustomOrder> {
    let value: Value = serde_json::from_str(raw).ok()?;
    if value["mode"].as_str() != Some("custom") {
        return None;
    }
    let mut order = CustomOrder::default();
    for kind in ALL_KINDS {
        *order.list_mut(*kind) = complete_list(*kind, &value[kind.key()]);
    }
    Some(order)
}

/// Validates and normalises a `metadataProviderOrder` value before it is saved: `mode` is `auto` or
/// `custom`; in custom mode every kind's list is completed (see [`complete_list`]).
pub fn normalize_order_setting(raw: &str) -> Result<String, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|_| "metadataProviderOrder must be JSON".to_owned())?;
    match value["mode"].as_str() {
        Some("auto") => Ok(json!({ "mode": "auto" }).to_string()),
        Some("custom") => {
            let mut out = json!({ "mode": "custom" });
            for kind in ALL_KINDS {
                let ids: Vec<&str> = complete_list(*kind, &value[kind.key()])
                    .iter()
                    .map(|p| p.id())
                    .collect();
                out[kind.key()] = json!(ids);
            }
            Ok(out.to_string())
        }
        _ => Err("metadataProviderOrder mode must be 'auto' or 'custom'".to_owned()),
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
    /// The admin's custom order, when one is chosen.
    pub custom: Option<CustomOrder>,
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
            custom: get(ORDER_SETTING).as_deref().and_then(parse_custom),
        }
    }

    /// Why `provider` is or isn't asked: `ready`, `needs_key` (Discogs, Spotify not set up) or `keyless_off`.
    pub fn status(&self, provider: Provider) -> &'static str {
        match (self.can_use(provider), provider.needs_key()) {
            (true, _) => "ready",
            (false, true) => "needs_key",
            (false, false) => "keyless_off",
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

/// The order for `kind`: the admin's custom one, else the built-in one. Includes providers that can't be
/// used right now (Settings shows them as such).
pub fn order(kind: DataKind, availability: &Availability) -> Vec<Provider> {
    match &availability.custom {
        Some(custom) => custom.list(kind).to_vec(),
        None => default_order(kind).to_vec(),
    }
}

/// The providers to ask for `kind`, in order, leaving out the ones this install can't use.
pub fn effective_order(kind: DataKind, availability: &Availability) -> Vec<Provider> {
    order(kind, availability)
        .into_iter()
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
    fn a_custom_order_is_completed_and_still_skips_unusable_providers() {
        let stored = r#"{"mode":"custom","albumCovers":["discogs","nope","discogs","musicbrainz","deezer"]}"#;
        let normalized = normalize_order_setting(stored).unwrap();
        let value: Value = serde_json::from_str(&normalized).unwrap();
        assert_eq!(
            value["albumCovers"],
            json!(["discogs", "deezer", "coverartarchive"]),
            "unknown, duplicate and wrong-kind ids dropped; the missing one appended"
        );
        assert_eq!(
            value["albumDetails"],
            json!(["musicbrainz", "discogs", "spotify"]),
            "a missing list is the built-in order"
        );

        let keyless_only = Availability::load(&conn_with(&[(ORDER_SETTING, &normalized)]));
        assert_eq!(
            order(DataKind::AlbumCovers, &keyless_only),
            [
                Provider::Discogs,
                Provider::Deezer,
                Provider::CoverArtArchive
            ]
        );
        assert_eq!(
            effective_order(DataKind::AlbumCovers, &keyless_only),
            [Provider::Deezer, Provider::CoverArtArchive],
            "Discogs listed first but not set up"
        );
        assert_eq!(keyless_only.status(Provider::Discogs), "needs_key");

        let keyed = Availability::load(&conn_with(&[
            (ORDER_SETTING, &normalized),
            ("discogsToken", "tok"),
        ]));
        assert_eq!(
            effective_order(DataKind::AlbumCovers, &keyed)[0],
            Provider::Discogs
        );
    }

    #[test]
    fn automatic_mode_ignores_stored_lists_and_bad_values_are_refused() {
        assert_eq!(
            normalize_order_setting(r#"{"mode":"auto","albumCovers":["discogs"]}"#).unwrap(),
            r#"{"mode":"auto"}"#
        );
        assert!(normalize_order_setting("not json").is_err());
        assert!(normalize_order_setting(r#"{"mode":"sometimes"}"#).is_err());
        let auto = Availability::load(&conn_with(&[(ORDER_SETTING, r#"{"mode":"auto"}"#)]));
        assert!(auto.custom.is_none());
        let off = Availability::load(&conn_with(&[("radioKeylessProviders", "false")]));
        assert_eq!(off.status(Provider::Deezer), "keyless_off");
        assert_eq!(off.status(Provider::Spotify), "needs_key");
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
