# API

BoogieBox exposes a JSON REST API under `/api`. The React client uses `client/src/api.ts` as the main typed wrapper around these endpoints.

## Conventions

- Authenticated requests use the browser session cookie and `credentials: include`.
- Most successful JSON responses use camelCase fields.
- Error responses generally include an `error` field.
- Streaming and artwork endpoints may return binary responses instead of JSON.
- API routes are implemented in `server-rs/crates/boogiebox-server/src/routes/`.

## Setup And System

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/system/status` | Report setup state, FFmpeg status, and discovery metadata (no sign-in needed, so it never includes log or data paths). |
| `POST` | `/api/system/setup` | Complete first-run setup by selecting the database folder. |
| `POST` | `/api/system/select-folder` | Open the native folder picker during local first-run setup. |
| `POST` | `/api/system/backups/inspect` | First-run only: validate a backup folder (`{path}`) and summarize it. |
| `POST` | `/api/system/setup-restore` | First-run only: restore a backup into an empty database folder (`{backupPath, dbFolder, remaps}`). |

## Artist Credits (Admin)

A track or album can credit several artists, each with a role (`main`, `featured`, `composer`, `remixer`,
`conductor`, `producer`, `performer`), read from tags at scan time and, where a library allows it, from
MusicBrainz recordings and Discogs tracklists.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/admin/artist-credits/review` | Combined artists ("A feat. B") from older scans that carry user data, with the artists they now split into. |
| `POST` | `/api/admin/artist-credits/review/{id}/split` | Move the rating/favourite/star to the main artist (never overwriting) and remove the combined artist. `404` when it isn't listed. |
| `POST` | `/api/admin/artist-credits/review/{id}/keep` | Keep the name as one artist (added to the never-split list; the next scan re-links it). |
| `GET` | `/api/admin/artist-credits/libraries/{id}` | The library's credit sources `{ exact, matched, discogs }`: MusicBrainz for recording ids in tags (default on), for ids a search found (off), Discogs tracklists (off; needs the Discogs token). |
| `PUT` | `/api/admin/artist-credits/libraries/{id}` | Save them; tracks with credits already fetched are re-linked at once. |
| `GET` | `/api/admin/artist-credits/rules` | Split rules: `{ separators, titleFeat, exceptions, available }` (enabled separators, "(feat. X)" in titles, never-split names, every separator that can be turned on). |
| `PUT` | `/api/admin/artist-credits/rules` | Save `{ separators, titleFeat, exceptions }` (unknown separators dropped, names de-duplicated); applied from the next scan. |
| `GET` | `/api/admin/editions/preview` | Album editions report (changes nothing): `{ tracksTotal, tracksWithReleaseId, tracksWithVersion, splits, merges, groups, copies }` — albums whose tracks name more than one release (`editions: [{ key, label, trackCount, year }]`, `locked`, `untaggedTracks`); album rows that are one album spelled differently (`merges: [{ key, albums: [{ id, title, albumArtist, trackCount, locked, survivor }] }]`, survivor first); albums (after the merge) that are versions of one album (`groups: [{ key, albums }]`); tracks held in more than one file (`copies: [{ albumId, albumTitle, albumArtist, discNumber, trackNumber, title, copies: [{ trackId, format, folder, duration, preferred }] }]`, preferred first). Based on tags stored by the last scan. |
| `POST` | `/api/admin/artist-credits/preview` | `{ rules, names[] }` → how unsaved rules read up to 20 names: `[{ text, credits: [{ name, role }], kept, off }]` (`kept`: `neverSplit`/`knownArtist`; `off`: separators in the name that are off). |

Album artist edits, and track edits that create an album or change the artist, re-link the artists the new text
names, split like a scan of that text.

## Backups (Admin)

While a restore swaps the database, every `/api` and `/rest` call except `/api/system/status` answers
`503 {code: "restoring"}`; the status reports `restoring` and `restoreStep`.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/admin/backups` | Settings, running job, last failure, next run, staleness and the list of backups. |
| `PUT` | `/api/admin/backups/settings` | Save `{schedule, day, time, keep, path, includeAllArtwork, includeMixes}`. |
| `POST` | `/api/admin/backups` | Back up now (202; one backup or restore at a time, 409 otherwise). |
| `GET` | `/api/admin/backups/health` | `ok`, `failed`, `stale` or `off`, for the sidebar warning. |
| `POST` | `/api/admin/backups/inspect` | Validate a backup folder (`{path}`) and summarize it. |
| `POST` | `/api/admin/backups/{name}/restore` | Restore a listed backup (`{remaps}`); signs everyone out. 202 `pending` if it must finish at the next start. |
| `POST` | `/api/admin/backups/restore-from` | Restore a backup from another folder (`{path, remaps}`). |
| `DELETE` | `/api/admin/backups/{name}` | Delete a backup. |

## Updates (Admin)

Once a day (setting `updateCheckEnabled`, on unless `"false"`) the server asks
`api.github.com/repos/yossironnen/BoogieBox/releases` for the newest release, sending only
`User-Agent: BoogieBox`. Pre-releases count, drafts don't. A failed check waits until the next day.
`BOOGIEBOX_UPDATE_CHECK_URL` overrides the feed. Nothing is downloaded.
Setting `updateSkippedVersion` (`x.y.z`, empty clears) silences the sidebar notice until a newer release.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/admin/updates` | Cached result: `{enabled, currentVersion, latest: {version, url, publishedAt} \| null, updateAvailable, checkedAt, skippedVersion}`. |
| `POST` | `/api/admin/updates/check` | Check now; same shape. 409 `disabled` while off, 502 `unreachable` when GitHub can't be reached. |

## Authentication

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/auth/me` | Return the current authenticated user. |
| `POST` | `/api/auth/login` | Log in as a user. |
| `POST` | `/api/auth/logout` | End the current session. |

## Libraries And Scanning

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/libraries` | List configured music libraries. |
| `POST` | `/api/libraries` | Create a music library. |
| `PUT` | `/api/libraries/{id}` | Update library settings. |
| `DELETE` | `/api/libraries/{id}` | Remove a library. |
| `POST` | `/api/libraries/{id}/scan` | Start a scan for one library. |
| `PUT` | `/api/libraries/{id}/watch` | Switch scanning changed folders by itself on or off: `{ "enabled": true }` (library managers). Library rows carry it as `watch_enabled`; on by default. |
| `POST` | `/api/libraries/{id}/remove-missing-tracks` | Library managers: delete the tracks whose files are gone, after the user confirms. Every file is checked again first. |
| `GET` | `/api/scan-jobs/active` | List active scan jobs and status. |

Scan safety: when a library folder cannot be reached, its tracks are kept and the library reports `missing_kept`
with `missing_kept_reason`. A scan that would remove more than 200 tracks and more than 25% of a library also
keeps them; `remove-missing-tracks` is the explicit way to delete them.

## Music Browse And Search

Every scan merges album rows that are one album spelled differently (ADR-0014). A merged-away album id keeps
working: `/api/albums/{id}…`, `/api/favourites/album/{id}` and `/api/crossfade/overrides/album/{id}` answer
`308 Permanent Redirect` to the album it became (covers only after their own 404, so cached covers never wait on the
database). Subsonic (`getAlbum`, `getCoverArt`, `star`/`unstar`, `setRating`, `getMusicDirectory`) and DLNA
`album:{id}` containers resolve such ids the same way. In DLNA album lists, albums of one artist that share a
title get their year in brackets ("Greatest Hits (2010)").

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/search` | Search tracks, artists, albums, and playlists. |
| `GET` | `/api/album-versions` | Albums that share their edition group with another (for one card per album, decision E6): `[{ albumId, group, label, year, originalYear, trackCount, plays, pinned }]`; `plays` and `pinned` are the signed-in user's. |
| `GET` | `/api/albums/{id}/versions` | `{ label, originalYear, pinned, versions: [{ id, title, label, year, trackCount, format }] }` — the album's edition label, original year, the user's pin and every version (itself included, oldest first). |
| `PUT`/`DELETE` | `/api/albums/{id}/version-pin` | "Show this version first" / stop: the album is the card its versions show for this user. `{ pinned }`; 404 for an album with no edition group. |
| `GET` | `/api/artists` | Browse artists: those that own an album or are a main artist on a track. `include_featured=true` also lists artists credited only as featured (and those owning no album). |
| `GET` | `/api/artists/{id}` | Fetch artist detail. |
| `GET` | `/api/albums` | Browse albums. |
| `GET` | `/api/albums/{id}` | Fetch album detail. |
| `GET` | `/api/albums/latest` | Fetch recently added albums. |
| `GET` | `/api/artists/{id}/similar` | Similar artists owned locally (Deezer, ListenBrainz). |
| `GET` | `/api/artists/{id}/credits` | The artist's Credits: `{ counts, performed_tracks, tracks }` — tracks they are credited on other than as the track's own artist (up to 500, each with `roles` and `artists`), track counts per role, and how many tracks they perform on in all. `library_ids` filters. |
| `GET` | `/api/artists/{id}/tracks` | The artist page's Play: every track the artist performs on (own albums first, then those they are a main or featured artist on); `scope=main` only their own. Up to 2000. |
| `GET` | `/api/tracks/{id}/sounds-like` | Signed in. "Sounds Like This" (Deep Analysis 2.0): tracks whose sound profile is closest to this track's (a copy uses its preferred copy's profile). Query: `limit` (1-200, default 50), `library_ids` (comma-separated). Leaves out the seed's own album, the same song elsewhere (same title without version suffixes and the same artist, or the same title and a length within 2 s), and more than 2 tracks per artist (names compared without accents). Returns `{ seed, tracks }`, each track row with `similarity` (cosine, -1..1). `409 no_profile` when the track has no sound profile; `404` for an unknown track. |
| `GET` | `/api/albums/{id}/sounds-like` | Signed in. "Sonically Similar" albums: albums whose average sound profile is closest to this album's, with a correction for albums that are close to everything. Query: `limit` (1-50, default 12). Leaves out albums by the same artist, other versions of the album, singles, Various Artists albums and albums with less than half of their tracks profiled; at most one album per artist. Returns `{ albums }`, each album row with `similarity` (cosine, -1..1); empty when the album has no sound profiles. `404` for an unknown album. |
| `GET` | `/api/tracks/{id}/sound-radio` | Signed in. Sound Radio: `{ seed, tracks }` where `tracks` starts with the seed, then up to `limit` (1-200, default 60) tracks picked as for `sounds-like` with up to 3 per artist, shuffled inside bands of 8 by similarity and spread so one artist rarely plays twice in a row. `library_ids` as above. `409 no_profile` / `404` as above. |
| `GET` | `/api/tracks/{id}/journey` | Signed in. Sound Journey: a path of tracks from this track to `to` (a track id, required), each step a small move in sound towards the destination. Query: `count` (3-100, default 25, both ends included), `library_ids` as above. Returns `{ tracks }`, starting with this track and ending with `to`; each row has `to_start` and `to_end` (0–1, how alike it is to each end as a percentile among the library's sound profiles; 1 at that end, -1 when unknown). No song, album or the ends' albums twice, at most 2 tracks per artist (the ends count) and never the same artist twice in a row. A small library can give a shorter path. `400` without `to`; `404` for an unknown track; `409` with `error` `same_song`, `no_profile_start` or `no_profile_end`. |
| `GET` | `/api/artists/{id}/radio` | Build an Artist Radio queue. Query: `limit` (10-300, default 100), `focus` (`similar`\|`mood`), `moods` (comma-separated: `chill,melancholic,uplifting,energetic,dark,dreamy,romantic,aggressive`), `variety` (0-1). Returns `artist`, `tags`, `moods`, `mix`, `coverage`, `degraded` (non-error notice when data is thin) and `tracks`, each with a `radio_reason` (`seed`\|`similar`\|`mood`\|`style`). Never 404s for a known artist. |
| `GET` | `/api/artists/{id}/radio/options` | What the radio options popover offers: seed `tags`, `autoMoods`, per-mood availability and library-wide tagging progress. |
| `GET` | `/api/tracks/{id}` | Fetch track detail. |
| `GET` | `/api/tracks/{id}/credits` | Track Info credits: `{ creditText, credits: [{ role, subRole, artistId, name, creditedName, mbid, source }] }`, main first. `404` for an unknown track. |
| `GET` | `/api/genres` | List library genres. |
| `GET` | `/api/library-radio/tracks` | A library radio queue for Home's genre cards: `genres` (comma-separated) and/or `library_id`, `limit` (default 200, at most 500). The old `/api/auto-dj/tracks` path still answers for one release. |
| `GET` | `/api/stats` | Fetch library statistics. |

## Playback

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/tracks/{id}/stream` | Stream or transcode a track (requires a session). |
| `GET` | `/api/tracks/{id}/waveform` | Fetch cached waveform data (signed-in users, like the lyrics and EQ profile below). |
| `GET` | `/api/tracks/{id}/lyrics` | Fetch cached or provider lyrics. |
| `GET` | `/api/tracks/{id}/eq-profile` | Auto EQ curve for a track: `{ eqProfile, source }`. Picks from a locked album genre (set in Edit metadata) first, then the cached artist profile, the track's genre tags, the artist's tags; `Manual` (flat) with source `default` when nothing maps. |
| `GET` | `/api/tracks/{id}/saved-eq` | The signed-in user's saved EQ for this song, else for its album: `{ scope: "track" \| "album" \| null, bands, hasTrack, hasAlbum, albumId }`. `404` for an unknown track. |
| `PUT` / `DELETE` | `/api/tracks/{id}/saved-eq` | Save (body `{ bands }`: exactly 7 parametric bands within the player's limits, else `400`) or remove the user's EQ for this song. `404` for an unknown track. |
| `PUT` / `DELETE` | `/api/albums/{id}/saved-eq` | Same for the album. A song's own curve wins over its album's. Curves are removed with their song or album and follow an album merged by a rename. |
| `GET` | `/api/tracks/{id}/sonic-fingerprint` | Fetch Sonic Fingerprint (stem analysis, sections, transition windows) for a track. |
| `POST` | `/api/tracks/{id}/played` | Record a track play event (also lists it in Subsonic `getNowPlaying` as "BoogieBox" and tells the user's scrobbling services it started). Optional `?output=native&client=NAME` when the desktop app's own engine plays it: Activity lists it as the desktop app on that PC. |
| `POST` | `/api/tracks/{id}/scrobble` | The web player says a play counts (played half its length or 4 minutes; tracks of 30 s or less never count). Body `{ startedAt }` (Unix seconds, optional). Queued for the user's scrobbling accounts; does not change play counts. |
| `GET` | `/api/user/history` | Fetch listening history for the current user. |
| `GET` | `/api/user/listening` | Home "Let's Boogie!": every local day the user listened, `days: [{ day, plays, seconds }]` (`day` `YYYY-MM-DD`, seconds = the played tracks' lengths), and `top_artist: { id, name, plays } \| null` counted from `from_day`. Query: `tz_offset_minutes` (minutes the listener's clock is ahead of UTC), `from_day` (`YYYY-MM-DD`; anything else gives no top artist). |
| `GET` | `/api/user/recap/periods` | Listening recap: years with plays (or a kept recap), newest first, `{ years: [{ year, months }] }`. Query: `clock` (see below). |
| `GET` | `/api/user/recap` | Listening recap of the signed-in user for `year` (and optional `month`, 1–12): `{ year, month, enough, historyFrom, plays, skipped, seconds, activeDays, longestStreak, newArtists, artists, albums, tracks, genres, byMonth, byHour, byDecade }`. A play counts after half the song or 4 minutes; `seconds` is an estimate; `enough` is `false` when there are too few plays for a recap. `clock` is the listener's UTC offset in minutes at the start of the period, then `unixSeconds:offset` for each change (`-300,1772953200:-240`); UTC without it. A finished year is stored and served from there. `400` for a bad period or clock. |
| `GET` | `/api/user/recap/image` | The same recap, same query, as a 1080 × 1350 PNG download (`Listening recap 2026.png`): covers, totals and the top five of each list, without the user's name. |
| `GET` | `/api/play-queue` | The signed-in user's saved play queue, shared with Subsonic `getPlayQueue`/`savePlayQueue`: `{ queue: null }` or `{ queue: { entries: [{ id, kind, track? }], currentIndex, positionSec, webState, revision, changedAt, changedBy, deviceId } }`. Entry `id` is a track id, `boogiemix:<outputId>` or `radio:<stationId>` (`kind` `track`, `mix`, `radio`; track entries carry the track row). Entries that no longer exist are dropped; when the current one is gone, the next one becomes current and the position starts at 0. `changedAt` is UTC `YYYY-MM-DD HH:MM:SS`. |
| `PUT` | `/api/play-queue` | Save the queue: `{ ids, currentIndex, positionSec, webState, deviceId, client }`. At most 10,000 ids of up to 200 characters (the server keeps the 1,000 around the current one); `400` for too many, an empty or too-long id, or `currentIndex` outside the list. Returns `{ revision }`. A Subsonic `savePlayQueue` clears `webState` and `deviceId` and bumps the revision. |
| `POST` | `/api/play-queue/position` | Save only the place in the queue: `{ revision, currentIndex, positionSec, deviceId, client }` (sent every few seconds while playing and as a beacon when the page closes). Returns `{ saved: false }` when `revision` is not the stored one (another device changed the queue), else `{ saved: true }`. |
| `POST` | `/api/tracks/loudness` | Volume levelling values `{ ids }` (up to 200 track ids or `boogiemix:<outputId>` mixes): gains and peaks per id; ids without values are left out. |

Per-user play counts: every row in `play_history` also updates `user_track_stats` (database triggers), so each
user's own counts are available without scanning the history. Subsonic `playCount`/`played` use them; the web UI's
counts stay global.

Album track lists (`/api/albums/{id}/tracks`, `/api/albums/by-group/tracks`), playlist tracks (`/api/playlists/{id}/tracks`,
smart-playlist previews), search results (`/api/search` `tracks`) and the single-track detail carry
`artists: [{ id, name, role }]` (main then featured) so each name can be a link; other lists show `artist`, the
tagged text.

Album rows (grid, artist page, album detail) carry `edition_label` and `original_year`; artist releases sort by
original year.

Edition split (D4): a scan splits an unlocked album whose tracks carry two or more editions (MusicBrainz release
id, else a version tag) into one album per edition. The earliest edition keeps the album id and the untagged
tracks; each later edition gets a new album with a copy of the ratings, stars, saved EQ, styles and album artists.
The editions are versions of one album (`edition_label` = version tag, else year). `GET /api/admin/editions/preview`
lists what the next scan would split. Lists that fold albums by title and album artist (`group_by=album_artist`,
latest, search, home top rated) keep split editions apart; `GET /api/albums/by-group/tracks` takes an optional
`album_id` to list only that album's edition.

Duplicate copies (decision E15): when an album holds a track in more than one file (same disc, number,
title, length within 2 s), album track lists return only the preferred copy (lossless, then bit depth, sample
rate, bitrate), which carries `copies: [{ id, format, folder }]` for the files it stands for; album play,
shuffle, queue and the album's `track_count`/length use these lists. The single-track detail lists every other
copy in `copies`. Search, playlists, smart playlists, Subsonic and DLNA list every file. Every scan stores which
track is a copy of which (`tracks.copy_of`).

`GET /api/tracks/{id}` (the single-track detail) also carries `bits_per_sample` for lossless files (FLAC, WAV,
AIFF, ALAC), filled by the scanner; list rows leave it out. Existing tracks get it at their next scan.

## Desktop App Native Engine

Stream links for the Windows desktop app's own audio engine, which plays outside the web page and has no session
cookie. Links are random, kept in memory, tied to the sign-in that asked for them (revoked at sign-out) and last the
item's length plus 6 hours.

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/api/native/stream-tokens` | Signed in. Body `{ ids, client? }`: 1 to 50 track ids, `boogiemix:{outputId}` mixes (the user's own) or `radio:{stationId}` internet radio stations, and the app's machine name for the Activity page. Answers `{ tokens }`, one entry per id in order: `{ id, url, expiresAt, format, sampleRate, bitsPerSample, channels, duration, decode }` or `{ id, error }` with `not_found`, `file_missing` or `unsupported`. `url` is `/media/n/{token}`. `decode` is `native` (the original file; the app decodes it), `live` (a radio station through the server's relay: no `Range`, no length, no `format`) or `server_wav` (Opus and WMA: the server decodes to 24-bit WAV at the source rate; needs a known duration, else `unsupported`). `400` for an empty or longer list. |
| `GET`/`HEAD` | `/media/n/{token}` | No cookie: the link is the authorization. The original file with `Range`, or the server WAV (byte-exact `Range`). `404` unknown or revoked, `410` expired (ask for a new link). Counted on the Activity page as source `desktop`. |

## Favourites

Hearts in the web UI. They are the same per-user data as stars in Subsonic apps (`subsonic_stars`).

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/favourites/ids` | `{ tracks, albums, artists }` id lists, newest first. |
| `GET` | `/api/favourites?limit=` | Full rows `{ artists, albums, tracks }` in the usual web shapes, newest first (at most 1000 each). |
| `PUT` | `/api/favourites/{track\|album\|artist}/{id}` | Add a favourite (`404` when the item does not exist). |
| `DELETE` | `/api/favourites/{track\|album\|artist}/{id}` | Remove a favourite. |

## Internet Radio

Shared by every user; only admins edit. The same stations appear in Subsonic apps (`getInternetRadioStations`).

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/radio-stations` | List stations `{ id, name, streamUrl, homepageUrl }` by name. |
| `POST` | `/api/radio-stations` | Admin: add a station `{ name, streamUrl, homepageUrl }` (`201`). Name 1–200 characters; URLs must be http(s), at most 2048 characters. |
| `PUT` | `/api/radio-stations/{id}` | Admin: replace a station's fields. |
| `DELETE` | `/api/radio-stations/{id}` | Admin: delete a station. |
| `GET` | `/api/radio-stations/{id}/stream` | Relay the station for the web player (any signed-in user). Follows one `.pls`/`.m3u` level, refuses HLS (`415`) and non-audio responses (`502`), sends no `Content-Length` (`Accept-Ranges: none`), at most 8 relays at once (`503`). |

## Scrobbling

Each user connects their own accounts; the server sends plays from the web player, Play On speakers and Subsonic
apps. Tokens and session keys are stored AES-256-GCM encrypted with `subsonic.key` and are never returned.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/scrobble/accounts` | `{ accounts: [{ service, accountName, needsReconnect, connectedAt, lastScrobbleAt, pending, address }] }`. `service` is `librefm`, `listenbrainz` or `server` (own ListenBrainz-compatible server; `address` is its address). |
| `PUT` | `/api/scrobble/listenbrainz` | Connect ListenBrainz with `{ token }` (validated with ListenBrainz first; `400` when refused, `502` when unreachable). |
| `POST` | `/api/scrobble/librefm/connect` | Start the Libre.fm sign-in: body `{ origin }`; returns `{ url }`. No admin setup (Libre.fm takes BoogieBox's built-in placeholder key). |
| `GET` | `/api/scrobble/librefm/callback?state&token` | Where Libre.fm sends the user back (no session cookie needed: the one-time `state` (10 minutes) names the user; returns a small HTML page). |
| `PUT` | `/api/scrobble/server` | Connect the user's own ListenBrainz-compatible server (Maloja, Koito) with `{ address, token }`. `address` is http(s) with an optional path (e.g. `…/apis/listenbrainz`); a trailing `/1` or `/` is dropped. The token is checked with the server's `/1/validate-token`; a server without one (404/405) is accepted without a user name. Returns `{ ok, accountName, address }`; `400` for a bad address or a refused token, `502` when unreachable. |
| `DELETE` | `/api/scrobble/{librefm\|listenbrainz\|server}` | Disconnect and drop queued plays. |

Delivery: plays are queued and sent in batches (Libre.fm 50, ListenBrainz 100) by a background worker. Temporary
failures retry with backoff (1 minute doubling to 6 hours); plays are dropped after 14 days or 20 attempts; at most
1000 plays wait per account. A rejected token or session marks the account `needsReconnect` and keeps its plays.
"Now playing" is sent when a track starts (best effort). Play On sessions scrobble once the speaker's position
passes the same threshold as the web player.

## Playlists

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/playlists` | List playlists. |
| `POST` | `/api/playlists` | Create a playlist. With `kind: "smart"` and a `definition` (rules, sort, limit), creates and evaluates a smart playlist in one step; invalid rules answer `400` `code: "invalid_rules"` with `errors[]` (`path`, `code`). Playlist rows carry `kind` (`manual` / `smart`). |
| `GET` | `/api/playlists/{id}` | Fetch playlist detail and tracks. |
| `PUT` | `/api/playlists/{id}` | Update playlist metadata. |
| `DELETE` | `/api/playlists/{id}` | Delete a playlist. |
| `POST` | `/api/playlists/{id}/tracks` | Add tracks to a playlist. |
| `PUT` | `/api/playlists/{id}/tracks/order` | Reorder playlist tracks. |
| | | Adding, removing or reordering tracks of a smart playlist answers `409` `code: "smart_playlist"`. |
| `GET` | `/api/playlists/{id}/export.m3u` | Download a playlist as M3U (smart playlists are brought up to date first; `503` `timed_out` if that fails). |
| `POST` | `/api/playlists/import/preview` | Match an M3U/M3U8 file (`{ contentBase64, remaps? }`, ≤ 2 MB, ≤ 10,000 entries) against library tracks. Returns each entry's status (`matched` / `ambiguous` / `unmatched` / `remote` / `duplicate`), candidates for ambiguous lines, totals, and up to 3 suggested folder swaps. File problems answer `413`/`422` with `code` `too_big` / `too_long` / `empty`. Nothing is written. |
| `POST` | `/api/playlists/import/commit` | Create a playlist from `{ name, description?, trackIds }` in that order, in one transaction (unknown ids and repeats skipped). Returns `{ playlist, added }`; `409` when the name is taken. |
| `POST` | `/api/playlists/smart-preview` | Evaluate unsaved rules `{ definition }` for the signed-in user: `{ trackCount, totalDuration, tracks (first 20), missingLibraryIds }`. Nothing is written. `429` `busy` when too many previews are waiting. |
| `GET` | `/api/playlists/smart-styles` | Styles in the library for a `style` rule, most tracks first: `[{ style, trackCount }]`. Up to 500, each with at least 3 tracks. A `style` rule reads track, album and artist tags: operators `is`, `is_not`, and `is_within` (also narrower kinds, such as "atmospheric black metal" within "black metal"). An `artist` rule matches the track's artist, album artist or any artist credited as main or featured; a `composer` rule (`is`, `is_not`, `contains`, `not_contains`) matches the composer tag text or any credited composer. An `original_year` rule (same operators as `year`) reads the album's original year — the earliest of its versions, refreshed each scan — else the track's original-year tag, else its year. |
| `GET` | `/api/playlists/{id}/smart-definition` | The owner's rules with `schemaVersion`, `editRevision`, `membershipRevision`, `evaluatedAt`, `supported` (false when a newer version stored them) and `missingLibraryIds`. |
| `PUT` | `/api/playlists/{id}/smart-definition` | Replace the rules `{ definition, expectedEditRevision }` and re-evaluate, all or nothing. `409` `edit_conflict` (with the current `editRevision`) when they changed meanwhile; `409` `unsupported` for rules from a newer version. |
| `GET` | `/api/playlists/{id}/steer` | A smart playlist's steering pills, after refreshing it: `{ active, pills, pool, tagged, fewTags, popularSource, addedTrackIds, editRevision }`. Each entry in `pills` is a pill plus its `count`; send it back without `count` to turn it on. `popularSource` is `external` when at least half the matching tracks have an outside play count (ListenBrainz listens, or Last.fm scrobbles kept from before), otherwise `local`. Empty when every match already fits or no pill would change enough. `429` `busy` when too many are waiting. `404` for other users' and manual playlists. |
| `PUT` | `/api/playlists/{id}/steer` | Replace the pills `{ steer }` (up to 3) and re-evaluate, all or nothing: `{ steer, snapshot }`. A pill is `{ kind: "style", tag, direction: "more"\|"less"\|"deeper" }`, `{ kind: "mood", bucket, direction: "more"\|"less" }` or `{ kind: "signal", signal: "favourites"\|"popular"\|"new"\|"faster"\|"slower"\|"energetic"\|"calmer" }`. Moves `editRevision` but doesn't check it, so a rules editor open elsewhere gets its usual conflict when it saves. `400` `invalid_rules` with `bad_steer` errors. Pills only choose among tracks the rules match. |
| `GET` | `/api/playlists/{id}/snapshot` | Playlist and tracks from one read, smart playlists refreshed first: `{ playlist, tracks, membershipRevision, refreshError }`. `refreshError` (`timed_out` / `unsupported` / `failed`) means the last result is shown. |
| `POST` | `/api/playlists/{id}/refresh` | Re-evaluate a smart playlist now; returns the snapshot. |
| `GET` | `/api/playlists/{id}/summary` | One playlist's card row; a smart playlist is refreshed first when its inputs changed. The client asks for the smart cards on screen, one at a time. |
| `GET` | `/api/playlists/{id}/suggestions` | Suggestions: library tracks that sound like the ones added to the playlist last. Query: `limit` (1-50, default 24). Returns `{ tracks }`; each row has `similarity` (cosine, −1..1) to the addition it was picked for. The last five additions with a sound profile take turns, newest first. Left out: the playlist's own tracks, their copies and other versions, those five tracks' albums, tracks the user rated 2 stars or lower, and weak matches (so the list can be short); at most 2 tracks per artist. Empty when there is nothing to go by. `404` for other users' playlists; `409` `smart_playlist` for smart ones. |
| `GET` | `/api/playlists/{id}/smooth-order` | Smooth Order: the playlist's tracks in an order where each leads into the next by sound and tempo: `{ trackIds, profiled, total }`. The first track with a sound profile stays first; tracks without one come last in playlist order. Changes nothing; a smart playlist uses its stored tracks without a refresh. The same playlist always gives the same order. `404` for other users' playlists; `400` `too_many_tracks` over 500; `409` `no_profile` when fewer than 3 tracks have a sound profile. |
| `POST` | `/api/playlists/{id}/static-copy` | Save a smart playlist's current tracks as a new ordinary playlist `{ name, description? }`; returns `{ playlist, added }`. |

## Crossfade

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/crossfade/config` | Crossfade in effect, optionally for `entity_type` + `entity_id` (album or playlist override): `{ mode, duration, source, beatMatch }`. `beatMatch` is the `crossfadeBeatMatch` setting. |
| `GET` | `/api/crossfade/plan` | Where two songs blend on the beat. Query: `from`, `to`, `seconds` (the crossfade length, which picks 4 or 8 bars). Returns `{ matched: true, outStartSec, inStartSec, lengthSec, outRate, inRate, beatSec }`, or `{ matched: false, reason }` with `no_grid`, `tempo` or `short`. `404` for an unknown track. |
| `GET` | `/api/crossfade/ready` | `{ percent }`: share of the library whose beats are known well enough, from a sample, kept for 10 minutes. |
| `POST` | `/api/crossfade/upcoming` | `{ trackIds }` (the first 5 count): queues Deep Analysis for songs about to play. Returns `{ queued }`; 0 unless beat matching and Deep Analysis are on. |
| `GET` | `/api/crossfade/reference/{id}` | A stretch of a track as recorded, 16-bit little-endian mono at 12 kHz. Query: `start`, `seconds` (at most 40). The player finds this sound in what it plays to line the beats up. |

## Ratings And Metadata

| Method | Path | Purpose |
| --- | --- | --- |
| `PATCH` | `/api/artists/{id}/rating` | Set an artist rating. |
| `PATCH` | `/api/albums/{id}/rating` | Set an album rating. |
| `PATCH` | `/api/tracks/{id}/rating` | Set a track rating. |
| `GET` | `/api/integrations/metadata-search` | Search metadata providers. Results carry `providerId` (MusicBrainz release group, Discogs release, Spotify album). |
| `GET` | `/api/integrations/provider-order` | Admin: metadata source order `{ mode: auto\|custom, kinds: [{ key, providers: [{ id, name, needsKey, status: ready\|needs_key\|keyless_off }], defaultOrder }] }`. Saved through `PUT /api/settings` `metadataProviderOrder`. |
| `PUT` | `/api/albums/{id}/metadata` | Apply metadata to an album. |
| `PUT` | `/api/artists/{id}/metadata` | Apply metadata to an artist. |

## Artwork

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/albums/{id}/cover` | Serve cached album cover thumbnail. |
| `GET` | `/api/albums/{id}/art` | Serve full-size album artwork. |
| `POST` | `/api/albums/{id}/artwork` | Upload or assign album artwork. |
| `POST` | `/api/albums/{id}/cover/from-result` | Cache the cover of an applied Refresh Metadata result `{ provider, providerId }`; the server builds the image URL from the id. |
| `GET` | `/api/artists/{id}/photo` | Serve artist photo. |
| `POST` | `/api/artists/{id}/artwork` | Upload or assign artist artwork. |

## Analysis Jobs

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/api/waveforms/map/run` | Generate missing waveform rows. |
| `GET` | `/api/waveforms/map/status` | Report waveform mapping status. |
| `POST` | `/api/bpm/run` | Run BPM analysis for missing BPM values. |
| `GET` | `/api/bpm/status` | Report BPM analysis status. |
| `GET` | `/api/admin/loudness/status` | Admin: how much of the library has volume levelling values, how many files failed, and whether measuring is on and running. |

The waveform, BPM and loudness passes give up on a file after 3 failed tries (until restart), and BPM
"no beat found" is remembered until the file changes. Background deep analysis skips a track after 3 failures on
the same file; "Analyse all" and library or playlist runs still retry it.

## BoogieMix

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/api/boogiemix/create` | Create a BoogieMix job (generic). |
| `POST` | `/api/playlists/{id}/boogiemix/jobs` | Create a BoogieMix job for a specific playlist. A smart playlist's job keeps the tracks picked at request time; if one of them later leaves the library or moves, the job fails instead of mixing something else. Body: `style`, `quality` (`standard`/`high_quality`), `default_crossfade_sec`, `order_mode`, `name`, `format` (`mp3` = 320 kbps, default; `flac` = 16-bit 44.1 kHz). The job carries `output_format`. On Windows a playlist whose file paths together pass the command-line limit (~175 long NAS paths) fails at once with a message to split it. |
| `GET` | `/api/boogiemix/jobs/{jobId}` | Fetch BoogieMix job status, transitions, and logs. |
| `POST` | `/api/boogiemix/jobs/{jobId}/cancel` | Cancel a running or pending BoogieMix job. |
| `GET` | `/api/playlists/{id}/boogiemix/outputs` | List rendered mix outputs for a playlist. |
| `GET` | `/api/boogiemix/outputs/{outputId}/file` | Download a rendered mix file. |
| `GET` | `/api/boogiemix/deep-analysis/status` | Report deep-analysis runtime health, queue, and cache state. |
| `POST` | `/api/boogiemix/deep-analysis/playlists/{playlistId}/queue` | Queue deep analysis for all tracks in a playlist. A smart playlist is refreshed first; the response adds `membershipRevision` for the selection queued. |
| `GET` | `/api/boogiemix/deep-analysis/playlists/{playlistId}/progress` | Fetch deep-analysis progress for a playlist. A smart playlist is counted as stored (not refreshed) and the response adds `membershipRevision`. |
| `POST` | `/api/boogiemix/deep-analysis/libraries/{libraryId}/queue` | Queue deep analysis for all tracks in a library. |
| `POST` | `/api/boogiemix/deep-analysis/pause` | Pause background deep-analysis jobs. |
| `POST` | `/api/boogiemix/deep-analysis/resume` | Resume paused background deep-analysis jobs. |
| `POST` | `/api/boogiemix/deep-analysis/cache/clear` | Clear the deep-analysis cache. |
| `GET` | `/api/boogiemix/deep-analysis/setup` | Admin. In-app setup status: `{ supported, state, kind, step, stepPercent, startedAtMs, finishedAtMs, error, exitCode, lines, installed, freeBytes, requiredBytes, soundModel, soundModelRequiredBytes }`. `state` is `idle`, `running`, `succeeded`, `failed` or `cancelled`; `kind` is `full` (the whole environment, Windows only) or `sound_model` (only the Deep Analysis 2.0 sound model), `null` before the first run; `step` is `{ index, total, key }` (a full run has 9 steps, the 8th `sound_model`); `stepPercent` 0–100 when the step reports it; `error` is a reason key; `soundModel` is `ready` or `missing`. |
| `POST` | `/api/boogiemix/deep-analysis/setup/install` | Admin, Windows. Set up the environment in `%PROGRAMDATA%\BoogieBox\boogiemix` (Python, PyTorch, Demucs, the sound model). `409` with `not_supported`, `already_running`, `jobs_running`, `script_missing` or `low_disk`. Answers the status. |
| `POST` | `/api/boogiemix/deep-analysis/setup/sound-model` | Admin, Windows and Linux. Download only the sound model (PANNs CNN14, 327 MB, from Zenodo; resumes a partial download, checks the SHA-256) into an environment that predates it. Deep-analysis jobs keep running. `409` with `already_running`, `not_installed` (no BoogieMix Python), `script_missing` or `low_disk`. Answers the status. |
| `GET` | `/api/boogiemix/sound-profiles/status` | Signed in. Deep Analysis 2.0 sound profiles: `{ modelReady, profiled, total, running, failed, paused, hold }`. `total` counts tracks that need a profile (a copy shares its preferred track's); `profiled` those with one from the current model; `running` while a batch is being profiled; `failed` files given up on since the server started; `paused` when deep analysis is off or its Pause background is on; `hold` is why the lane waits (`disabled`, `paused`, `no_model`, `setup`, `scan`, `mix_render`, `deep_analysis`) or `null`. Profiles are made in the background once the sound model is downloaded; while the lane has tracks to do, background deep-analysis jobs wait for it, and it waits for deep-analysis jobs someone asked for. |
| `POST` | `/api/boogiemix/deep-analysis/setup/cancel` | Admin. Stop the running setup: a full run deletes the half-built environment, a sound model run keeps its partial file for the next try. `409` `not_running`. |
| `POST` | `/api/boogiemix/deep-analysis/setup/remove` | Admin, Windows. Delete the environment and the model cache, sound model included. Stored analysis is kept. `409` with `not_supported`, `already_running`, `jobs_running` or `not_installed`; `500` `remove_failed`. |

## Play On (UPnP/DLNA Renderers)

All routes require a session and return `404` while the `remotePlaybackEnabled` setting is off. State-changing routes are rate-limited per user (`429`). A command on a renderer whose session another user is actively holding returns `409` with `code: "session_in_use"`, `ownerName`, `deviceName`, `status` and `nowPlaying`. Resend it with `takeover: true` (query `takeover=true` for `DELETE`) after the user confirms. Sessions are saved (`remote_sessions`) and come back after a server restart once the renderer is found again: still playing if the speaker kept our stream, otherwise paused at the saved position.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/remote/renderers` | List known renderers, with online state, capabilities and a live-session summary (`heldByOther`). Hidden renderers are returned to admins only. |
| `POST` | `/api/remote/renderers/refresh` | Trigger an immediate network search. |
| `PATCH` | `/api/remote/renderers/{udn}` | Admin: set `alias` (`null` clears), `formatPolicy` (`auto`/`direct`/`lossless`/`mp3`) and `hidden`. |
| `GET` | `/api/remote/renderers/{udn}/icon` | Renderer icon proxied from the device. |
| `GET` | `/api/remote/diagnostics` | Admin: discovery state (`running`, `detectedInterfaces`, `searchInterfaces`, `lastSearchMs`, `lastError`, `httpPort`) and renderer/online/session counts. Works while Play On is off. |
| `GET` | `/api/remote/sessions/{udn}` | Current session snapshot (`404` when idle). |
| `POST` | `/api/remote/sessions/{udn}/load` | Replace the queue and play: `items: [{kind: "track"|"mix", id, radioReason?}]`, `startIndex`, `startAtSec`, `queueSource`, `shuffle`, `repeat`, `resumed` (handoff: the start item's play was already recorded, so it is not counted again). |
| `POST` | `/api/remote/sessions/{udn}/command` | `cmd`: `play`, `pause`, `toggle`, `stop`, `next`, `prev`, `seek` (value s), `jump` (value qid), `shuffle`/`mute` (bool), `repeat` (`off`/`one`/`all`), `volume` (0–100). |
| `POST` | `/api/remote/sessions/{udn}/queue` | `op`: `enqueue` (`items`, `mode` `end`/`next`), `remove` (`qid`), `move` (`qid`, `toIndex`), `clear`. |
| `POST` | `/api/remote/sessions/{udn}/transfer` | Move queue and position to `toUdn` (target loads first; the source is then stopped). |
| `DELETE` | `/api/remote/sessions/{udn}` | End the session; `stop` defaults to the `remoteReleaseStopsRenderer` setting. |
| `GET` | `/api/remote/events` | Server-Sent Events: `renderers`, `session` (full snapshot), `position`, `takeover`, `notice`, `sessionEnded`. |
| `GET`/`HEAD` | `/media/r/{token}` | Unauthenticated media for renderers. The token is random, short-lived and scoped to one track, mix or cover. |

### Guest jukebox (Play On)

People on the home network ask for songs on a Play On speaker without an account (ADR-0018). Everything here answers
`404` until an admin sets `guestJukeboxEnabled` to `true`. Errors carry `{ code, error }`.

Host (signed in; only the user using the speaker):

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/jukebox/{udn}` | `{ active: false }`, or the jukebox: approval on or off, `codeNumber` (changes with every new code), guests with their waiting songs, requests to decide, and `urls` (this server's addresses, for the QR code). |
| `POST` | `/api/jukebox/{udn}` | Start one (`approve?`). Answers like `GET` plus `code`, which is given only here: only its hash is kept. Calling it again makes a new code; the old one stops working and guests stay. `409 no_session` when the user isn't using the speaker. |
| `PATCH` | `/api/jukebox/{udn}` | `{ approve }`: whether requests wait for the host. |
| `DELETE` | `/api/jukebox/{udn}` | End it. Passes stop working and waiting requests leave the queue. |
| `POST` | `/api/jukebox/{udn}/requests/{id}/approve` or `/decline` | Decide a waiting request. |
| `DELETE` | `/api/jukebox/{udn}/guests/{id}` | Block a guest and drop their waiting songs. |

`GET /api/remote/events` sends the host a `jukebox` event (`{ udn }`) when any of this changes.

Guests (home network only, and not on behalf of anyone outside it; the pass is the cookie `bb_guest`, which no other
route accepts). Without a pass: `401`. Jukebox over, or blocked: `410`.

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/api/jukebox/guest/join` | `{ code, name }` (name 1–24 characters). Sets the pass. At most 10 a minute per address and 30 guests. |
| `GET` | `/api/jukebox/guest/state` | The song playing, the next ten, and the guest's own requests. Other guests' names are never included. |
| `GET` | `/api/jukebox/guest/events` | SSE: `state` (same body) on every change, `ended` at the end. |
| `GET` | `/api/jukebox/guest/search?q=` | Up to 30 songs. At most 2 searches a second per guest, 100 characters. |
| `GET` | `/api/jukebox/guest/art/{albumId}` | Small album cover. |
| `POST` | `/api/jukebox/guest/requests` | `{ trackId }` → `{ status: "added" \| "waiting" }`. `409` with `already_queued`, `played_recently` (30 minutes), `too_many_waiting` (3 per guest) or `queue_full` (50). |
| `DELETE` | `/api/jukebox/guest/requests/{id}` | Take back an own waiting request. |

A jukebox ends when the host ends it, after 12 hours, when the speaker is taken over, released or its music is moved to
another speaker, when the setting or Play On is switched off, when the host's account is deleted, and when the server
restarts. A request starts a stopped speaker, but not a paused one or one that the sleep timer stopped.

## Activity (Admin)

The desktop Activity page. Everything except the heartbeat is admin-only (`403` otherwise). Live transfers are kept in memory and counted as response bodies are sent (web streams, Subsonic `stream`/`download`, Play On media, DLNA, the radio relay and BoogieMix downloads). History (plays, finished downloads, DLNA/radio streams over 30 s, Play On stops) is stored in `activity_events` for 7 days and merged with finished BoogieMix jobs and scans.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/activity` | Snapshot: `totals` (`playing`, `downloading`, `mixJobs`, `transcodes`, `subsonicTranscodeLimit`, `activeUsers`, `serverJobs`), `playing` (source `web`/`subsonic`/`playOn`/`dlna`/`radio`/`desktop`, user, client, item, `positionSec`, `durationSec`, `estimated`, `sampledAtMs`, `status`, `delivery`, and `outputFormat` on desktop rows), `downloads` (`offlineSync` sessions per user and app, or single `file` downloads), `mixJobs` (with `canCancel`), `serverJobs` (scans, post-scan queue by type, deep-analysis counts) and `recent` (last 24 h, newest first). DLNA rows name the device when it is a known renderer and never show its address. |
| `GET` | `/api/activity/events` | Server-Sent Events: `snapshot` with the same body, sent when something changed (at most once a second; job tables are re-read every 2 s while connected). |
| `POST` | `/api/activity/heartbeat` | Any signed-in user: the web player's `{playerId, trackId, positionSec, durationSec, paused, stopped}` (`trackId` is a track id, `mx-{outputId}` or `st-{stationId}`). The desktop app's native engine adds `output: "native"`, `client` (machine name, up to 64 characters) and `outputFormat` (up to 120); its row has source `desktop`. `204`. A player that stops reporting for 45 s is dropped. |
| `POST` | `/api/activity/mix-jobs/{jobId}/cancel` | Cancel any user's queued or analysing/planning BoogieMix job (`409` once rendering or finished). |

## Logs (Admin)

The Settings → Logs view. Files are named by key (`server`, `server.1`, `scan.<date>`, `deep.<date>`), never by a path.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/admin/logs` | The log folder and every log file, by source. |
| `GET` | `/api/admin/logs/{key}/lines` | A page of lines ending at `before`; `limit`, `level` and `q` (search) filter it. |
| `GET` | `/api/admin/logs/{key}/follow` | Server-Sent Events: `lines` (`{lines, end}`) for lines added after `from`, and `rotated` when the file was replaced or a debug log moved to a new day. |
| `GET` | `/api/admin/logs/{key}/download` | The whole file, with secrets masked. |

## Subsonic Apps (OpenSubsonic `/rest`)

Third-party Subsonic apps use `GET`/`POST` `/rest/{method}` (`.view` suffix optional; POST takes a form body).
Off until an admin sets `subsonicApiEnabled=true`. Apps sign in with `u` plus `p` (plain or `enc:<hex>`) or
`t`+`s` (`t = md5(password + salt)`), using the user's **Subsonic password**, never the PIN, or with an
OpenSubsonic **API key** alone (`apiKey`, no `u`). API keys are stored as SHA-256 only, so a replaced
`subsonic.key` does not affect them. Responses are XML by default, `f=json`, or `f=jsonp&callback=`;
failures are HTTP 200 with a Subsonic `error` (0 generic/unsupported, 10 missing parameter, 40 wrong
credentials or locked out after 5 failures for a minute — also for a user who has only an API key, 43 conflicting
mechanisms including `apiKey` with `u`, 44 invalid API key, 50 not allowed, 70 not found; 41 is not used). `/rest` CORS allows any origin without credentials. Responses never include filesystem paths: `path`
is a virtual `Artist/Album/NN - Title.ext`. `AlbumID3` carries OpenSubsonic `version` (the edition label, e.g.
"2010 Deluxe") and `originalReleaseDate` (`{ year }`, the earliest year of the album's edition group).

Supported: `ping`, `getLicense`, `getOpenSubsonicExtensions` (no sign-in needed; lists `formPost`,
`songLyrics`, `transcodeOffset`, `indexBasedQueue`, `apiKeyAuthentication` and `sonicSimilarity`), `tokenInfo` (the API key's
username; error 0 when signed in another way), `getUser` (`jukeboxRole` is true when a jukebox speaker is set and Play On is on), `getMusicFolders` (folder ids are 1-based positions of the libraries), `getIndexes`,
`getArtists`, `getArtist`, `getAlbum`, `getSong`, `getGenres`, `getMusicDirectory`, `getAlbumList`/`getAlbumList2`
(`random`, `newest`, `highest`, `frequent`, `recent`, `alphabeticalByName`, `alphabeticalByArtist`, `starred`,
`byYear`, `byGenre`; `frequent` and `recent` use the user's own plays), `getRandomSongs`, `getSongsByGenre`, `getStarred`/`getStarred2`, `star`/`unstar`
(`id` resolves song → album → artist; `albumId`, `artistId`), `setRating` (whole stars 1–5, 0 clears),
`search2`/`search3` (an empty query pages through everything, which is how apps sync), `getPlaylists`,
`getPlaylist` (a smart playlist is refreshed first; smart playlists are listed `readonly`), `createPlaylist` (a taken name gets " (2)"; with `playlistId` it replaces the entries; returns the
playlist), `updatePlaylist` (`name`, `comment`, `songIndexToRemove…` then `songIdToAdd…`; `public` ignored; entry edits of a smart playlist, here or via `createPlaylist`, answer error 50),
`deletePlaylist`, `getLyrics` (cache only), `getLyricsBySongId` (cache, then LRCLIB/lyrics.ovh within 5 s;
synced lines in ms), `getArtistInfo`/`getArtistInfo2` (local bio, else the cached About text; similar
artists in the library), `getAlbumInfo`/`getAlbumInfo2` (local notes, else the cached About text), `getSimilarSongs`/`getSimilarSongs2` (Instant Mix:
tracks that sound like the song, or the album's or artist's tracks averaged, when it has Deep Analysis 2.0 sound
profiles, in Sound Radio order with at most 3 per artist and the seed's own tracks left out; otherwise an Artist
Radio queue seeded by the song's, album's or artist's artist; provider lookups capped at 2 s), `getSonicSimilarTracks` (OpenSubsonic `sonicSimilarity`: songs that sound like the song, most alike first, as `sonicMatch` entries with `similarity` 0–1, the pair's percentile among the library's sound profiles; `count` 1–300, default 10; at most 2 per artist and the song's own album left out; a song without a sound profile gets an Artist Radio list with `similarity` -1; album or artist ids answer error 70), `findSonicPath` (`startSongId` to `endSongId` as for `/api/tracks/{id}/journey`; `count` 3–100, default 25; `similarity` is measured against the start song; same song or an end without a sound profile answers error 0), `getTopSongs` (by stored
popularity counts first, then local plays), `getNowPlaying` (what apps, the BoogieBox web player and Play On
speakers reported in the last 10 minutes, all users; `playerName` is the app, "BoogieBox" or the speaker),
`scrobble` (`submission=true` counts a play at `time`, ignoring repeats within 30 s, and queues it for the user's
scrobbling accounts; `submission=false` marks now playing), `stream`, `download` (original file),
`getCoverArt` (`al-`/`ar-`/`tr-`/`pl-`/`mx-` ids; 300 or 800 px), `getInternetRadioStations` (all users; the
station's own URL), `create`/`update`/`deleteInternetRadioStation` (admins, else error 50), `jukeboxControl`,
`getScanStatus` (`scanning`; `count` = files scanned so far while scanning, else the track count; `lastScan`) and
`startScan` (admins and library managers, else error 50; scans every library in turn, reusing a scan already
queued; `fullScan` is ignored because scans are incremental), `getPlayQueue`/`savePlayQueue` and
`getPlayQueueByIndex`/`savePlayQueueByIndex` (one saved queue per user, shared by all their apps; up to 1000
entries and a song may repeat; `current` picks the first occurrence of that song, `currentIndex` a position;
`changedBy` is the saving app's `c`; saving no `id` clears the queue; songs that no longer exist, and other users'
mixes, are left out when the queue is read, and the saved position is dropped if the current entry is gone. The web
player does not share this queue).

`playCount` and `played` are the signed-in user's own (album `playCount` sums the user's plays of its tracks).

Multiple artists: a song's `artists` lists every main and featured artist, `albumArtists` every album artist,
and `contributors` the composer, remixer, conductor, producer and performer credits (`role`, `subRole` for a
performer's instrument, `artist`); `displayComposer` joins the composers. `artist`/`displayArtist` stay the tagged
text ("A feat. B"). An album belongs to each of its album artists (`getArtists`, `getArtist`). `search2`/`search3`
also find artists credited only on songs (`albumCount` 0); `getArtist` for one lists the albums they appear on.
`getArtists` lists album artists only.

Jukebox: `jukeboxControl` drives the Play On speaker chosen in `subsonicJukeboxRenderer` as the requesting user.
Actions `get` (status plus `entry` songs), `status`, `set` (replace the queue; keeps playing if it was),
`start`, `stop` (pause), `skip` (`index`, `offset` seconds), `add`, `clear`, `remove` (`index`), `shuffle`,
`setGain` (`gain` 0–1 → speaker volume). Status: `currentIndex`, `playing`, `gain`, `position`. A speaker held by
another user returns error 50 ("in use by …"); no speaker, Play On off or the speaker offline returns error 0.

Playlists: a track appears at most once per BoogieBox playlist, so repeated song ids are dropped. Each user also
sees a read-only **BoogieMix** playlist (`bm-mixes`, `readonly=true`) listing their rendered mixes newest first,
each as one long song `mx-{outputId}` (album and artist "BoogieMix"). Mixes stream and download as the original
file from the BoogieMix output folder only, are never counted as plays, can't be starred or rated, and the
playlist can't be edited or deleted (error 50). Transitions and Mix Story chapters are not shown.

`stream` serves the original file unless the app asks for `format=mp3`, the file needs conversion to play, or
`maxBitRate` is below the file's bitrate; MP3 bitrates are 128/192/256/320 and at most `subsonicMaxTranscodes`
conversions run at once (HTTP 503 after a 10 s wait). `format=opus` streams Ogg Opus (64/96/128/160/192 kbps,
default 128; MP3 at the same cap when FFmpeg has no `libopus`) and `format=aac` (or `m4a`) streams AAC in ADTS
(96/128/192/256 kbps, default 192). These have no `Content-Length` and no byte ranges (`Accept-Ranges: none`).
`timeOffset` (seconds, OpenSubsonic `transcodeOffset`) starts an MP3, Opus or AAC conversion that far into the track;
an MP3 started this way is sized for the rest of the track and offers no byte ranges, and an offset at or past the
end returns an empty stream. The original file ignores `timeOffset` (apps seek it with byte ranges). Files outside their library folders are never served.
Other spec methods return error 0 "Not supported by BoogieBox". Half-star ratings are shown rounded up to whole
stars.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/subsonic/credentials` | Current user: `enabled`, `hasPassword`, `updatedAt`, `lastUsedAt`, `lastClient`, `serverUrls` (never the password). |
| `PUT` | `/api/subsonic/credentials/password` | Current user: set or change the Subsonic password (`{ password }`). Rules: 8–128 characters, at least one symbol, no control characters, not the PIN. A violation returns `400` with `error` and `rule` (`too_short`, `too_long`, `needs_symbol`, `invalid_characters`, `same_as_pin`). |
| `DELETE` | `/api/subsonic/credentials/password` | Current user: remove the Subsonic password. |
| `PUT` | `/api/admin/users/{id}/subsonic-password` | Admin: set another user's Subsonic password (same rules). |
| `DELETE` | `/api/admin/users/{id}/subsonic-password` | Admin: remove another user's Subsonic password. |
| `POST` | `/api/subsonic/credentials/api-key` | Current user: create an API key, replacing any existing one (apps using the old key are signed out). Returns `{ apiKey }` once (`Cache-Control: no-store`); only its hash is kept. `GET /api/subsonic/credentials` reports `hasApiKey` and `apiKeyCreatedAt`. |
| `DELETE` | `/api/subsonic/credentials/api-key` | Current user: revoke the API key (`404` when there is none). |
| `DELETE` | `/api/admin/users/{id}/subsonic-api-key` | Admin: revoke another user's API key (admins cannot create keys for others). `GET /api/admin/users` reports `hasSubsonicApiKey`. |

Settings (global, admin): `subsonicApiEnabled` (`true`/`false`, default `false`), `subsonicMaxTranscodes`
(1–8, default 3), `subsonicIgnoredArticles` (up to 20 words, default `The El La Los Las Le Les`),
`subsonicJukeboxRenderer` (a Play On renderer UDN, empty = no jukebox). `guestJukeboxEnabled` (default `false`) allows guest jukeboxes. Subsonic
passwords are stored AES-256-GCM encrypted with the key file `subsonic.key` next to `boogiebox.db`; when moving
the database by hand, move `subsonic.key` with it or users must set their Subsonic passwords again. Apps send
the password (or its hash, or the API key) in the URL over plain HTTP. BoogieBox is for your home network only:
do not expose it to the internet. To listen away from home, download music to the app while on the home network.

## Admin, Settings, And Providers

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/settings` | Read global settings. |
| `PUT` | `/api/settings` | Update global settings. |
| `GET` | `/api/user/settings` | Read current user settings. |
| `PUT` | `/api/user/settings` | Update current user settings. |
| `GET` | `/api/admin/users` | List all users (admin only), including `hasPin` and `hasSubsonicPassword`. |
| `POST` | `/api/admin/users` | Create a user (admin only). |
| `PUT` | `/api/admin/users/{id}/permissions` | Update user scan/edit permissions (admin only). |
| `PUT` | `/api/admin/users/{id}/pin` | Set or clear a user PIN (admin only). |
| `DELETE` | `/api/admin/users/{id}` | Delete a user (admin only). |
| `GET` | `/api/admin/queues` | Fetch scan, post-scan, mix, and analysis queue snapshots. |
| `POST` | `/api/admin/browse-folder` | Browse the server filesystem for folder selection. |
| `GET` | `/api/admin/fs/browse` | List directory contents on the server filesystem. |
| `GET` | `/api/admin/provider-usage` | Fetch provider usage statistics. |
| `GET` | `/api/artists/{id}/about` | Signed in. An artist's bio, no key needed: the English Wikipedia summary via MusicBrainz → Wikidata, else TheAudioDB (free key). `{ source, summary, full, url, stats }`; `source` is `wikipedia`, `theaudiodb` or `null` (nothing found); `stats` is `{ listens, listeners }` from ListenBrainz or `null`. Cached a week (nothing found: a day). `404` unknown artist. |
| `GET` | `/api/albums/{id}/about` | Same for an album's description (Wikipedia via its release group, else TheAudioDB by release group or artist + title); `stats` is always `null`. |
| `GET` | `/api/artists/{id}/top-songs` | Signed in. An artist's top songs: ListenBrainz listen counts by the artist's MusicBrainz id (ListenBrainz wants a sign-in for most artists, so a connected ListenBrainz account's token is used, an admin's first), else Deezer's order (no key). `{ source, tracks: [{ name, listens, url }] }`; `source` is `listenbrainz`, `deezer` or `null`; `listens` is `null` for Deezer. Cached a week (an empty answer a day). `404` unknown artist. |
| `GET` | `/api/radio/metadata/status` | Artist Radio metadata collection mode, provider availability and progress (`tracksChecked`/`tracksTotal`, `artistsTagged`/`artistsTotal`). |

Volume levelling settings: per user `loudnessMode` (`off` | `track` | `album` | `auto`) and `loudnessPreampDb`
(−6 to 6 in steps of 0.5); global (admin) `loudnessAnalysisEnabled` (measure tracks without ReplayGain tags),
`loudnessPlayOnMode` (`off` | `track` | `album` | `auto`) and `loudnessSubsonicTranscodeMode` (`off` | `track` |
`album`, applied to Subsonic transcodes). Gains never push a peak above −1 dBTP. Subsonic songs carry `replayGain`.

Artist Radio settings (global, admin): `radioTrackTagSync` (`off` | `lazy` | `full`, default `full`) controls
MusicBrainz track-tag collection (`lazy`: only for a starting radio's tracks); `radioKeylessProviders` (`true`/`false`, default `true`) enables MusicBrainz and
ListenBrainz (no key needed).

## Implementation Notes

Use the route modules as the source of truth when adding or changing endpoints. Keep `client/src/api.ts` and `client/src/types/` aligned with response payload changes.
