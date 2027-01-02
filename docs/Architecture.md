# Architecture

BoogieBox is a self-hosted music library application for Windows and Linux. The packaged runtime is a Rust Axum server with a React client, SQLite storage, optional Tauri desktop shell (Windows only), FFmpeg-powered audio processing, and optional Python assets for BoogieMix deep analysis.

## Runtime Shape

- `server-rs/` contains the primary backend runtime.
- `client/` contains the browser/mobile React application.
- `desktop/` contains the Tauri 2 desktop wrapper.
- `Services/boogiemix/python/` contains optional Python worker assets for deep music analysis.
- `build-server-rust.bat` builds the standalone Windows server release and installer flow.
- `build-server-rust.sh` builds the standalone Linux server release and tarball flow.
- `build-desktop.bat` builds the desktop shell release flow.
- `installer/` holds the Inno Setup script (Windows) and the systemd unit plus `install.sh` (Linux).
- `website/` is the static public landing page (not served by the app).

The server owns authentication, setup, the SQLite database connection, scanning, post-scan jobs, transcoding, metadata/artwork providers, BoogieMix planning/rendering, the optional DLNA MediaServer, Play On (playback on LAN UPnP/DLNA renderers), and static delivery of the built client.

## Backend

The Rust backend is split into two crates:

- `server-rs/crates/boogiebox-server`: Axum HTTP server, route handlers, workers, streaming, provider calls, and runtime configuration.
- `server-rs/crates/boogiebox-db`: SQLite schema, migrations, and query helpers.

Important server modules:

- `src/main.rs`: process entry, Tokio runtime, and graceful shutdown.
- `src/lib.rs`: `AppState`, route mounting, setup and database-switch flow, middleware, and static client delivery.
- `src/routes/`: grouped API routes for auth, libraries/scans/schedules, music, playlists, settings, artwork, playback, crossfade, DLNA, Play On, providers, admin, BoogieMix, Subsonic credentials (passwords and API keys), favourites, internet radio, scrobbling accounts, Activity, backups, admin logs, volume levelling, and the saved play queue (`routes/play_queue_routes.rs`: `GET`/`PUT /api/play-queue`, `POST /api/play-queue/position`; the web player's queue lives in the same per-user row as Subsonic's saved play queue, with a revision so a page that fell behind another device stops saving over it).
- `src/auth.rs`: PIN hashing, sessions, brute-force tracking, and Axum auth extractors.
- `src/cors.rs`: local/LAN origin allowlist.
- `src/media_serve.rs`: shared ranged file serving and MP3/WAV transcodes for browser playback, DLNA, and Play On.
- `src/native.rs` + `routes/native_routes.rs`: links for the desktop Hi-Res engine (`POST /api/native/stream-tokens`, `/media/n/{token}`): the original file with Range, a 24-bit WAV for Opus/WMA, or the radio relay; tied to the sign-in, counted on the Activity page as `desktop`.
- `src/dlna.rs`: optional DLNA MediaServer (SSDP + ContentDirectory).
- `src/upnp/`: UPnP AV control point (XML parsing, device descriptions, SOAP, SSDP discovery, shared DIDL helpers).
- `src/remote/`: Play On: `RemoteManager` (in `AppState`), renderer registry, short-lived media tokens (`/media/r/{token}`), pure queue logic, and one session actor per renderer.
- `src/jukebox.rs`: guest jukebox ([ADR-0018](adr/0018-guest-access-for-the-jukebox.md)): one in-memory jukebox per Play On speaker. Guests get a pass that only `routes/jukebox_routes.rs` accepts; codes and passes are kept as hashes. Requests go through the host's session (`Command::EnqueueRequest`), which takes turns between guests. `route_access_tests.rs` checks that no other route opens with a pass.
- `src/subsonic/`: OpenSubsonic-compatible `/rest/{method}` API for third-party apps: parameter parsing (query + form), Subsonic-password auth (AES-GCM at rest, `subsonic.key` beside the database, cached; never the PIN), one node tree rendered to XML/JSON/JSONP, browse/list/search/playlist handlers, library-confined `stream`/`download` with a transcode limiter, and `getCoverArt` via the artwork cache. `routes/subsonic_routes.rs` manages the passwords for the UI. It also serves internet radio (`getInternetRadioStations` and admin edits), a jukebox that drives one Play On speaker (`jukeboxControl`), Opus/AAC streams and per-user play counts. Phase 3 added OpenSubsonic API keys (`apiKey` alone, SHA-256 hash only, own cache; `tokenInfo`), `timeOffset` for transcodes (`transcodeOffset`), a per-user saved play queue shared by the user's apps (`getPlayQueue`/`savePlayQueue` and the index-based pair), and `getScanStatus`/`startScan` (scans every library in turn via `scanner::spawn_scan_jobs`). Every request's hold of the shared database lock is logged (`debug`, `warn` above 250 ms); album lists page album ids before totalling tracks, and song pages pick ids in a join-free subquery, so 500-row sync pages stay within ~15 ms on a 100k-track library (`boogiebox-db` ignored test `subsonic_scale`).
- `src/activity.rs`: admin Activity page. `ActivityHub` (in `AppState`, reset on a database switch) counts bytes of every media response through `track_response` (range requests for one item collapse into one transfer that lingers 10 s), folds Subsonic downloads and uncached streams into per-app download sessions, keeps web player heartbeats, and queues history events that a background task writes to `activity_events` (7-day retention). `snapshot` merges it with Play On sessions, the now-playing list and the job tables in one short lock hold. `routes/activity_routes.rs` serves the snapshot, its SSE feed, the heartbeat and an admin mix-job cancel.
- `src/plays.rs`: shared play hub. The web player (`/played`, `/scrobble`), Play On sessions and Subsonic `scrobble` report plays here: it keeps the now-playing list for `getNowPlaying` and hands plays to the scrobble forwarder.
- `src/scrobbling/`: forwards plays to each user's own Libre.fm, ListenBrainz and own-server (Maloja, Koito) accounts. Secrets are AES-GCM encrypted with `subsonic.key`; plays wait in `scrobble_queue` and a background worker sends them in batches with retries. `routes/scrobble_routes.rs` connects accounts (ListenBrainz or own-server token, Libre.fm sign-in with a one-time callback state).
- `routes/favourites_routes.rs` (hearts over `subsonic_stars`) and `routes/radio_routes.rs` (stations and the stream relay the web player uses).
- `src/providers.rs`: Discogs, Deezer, Spotify, Cover Art Archive, LRCLIB, and lyrics.ovh clients.
- `src/provider_order.rs`: which online sources each lookup asks, in what order (ADR-0016): a built-in order per data kind (album covers, album details, artist photos), or the admin's custom order (`metadataProviderOrder`); sources without a key, or keyless ones while the free sources switch is off, are skipped.
- `src/album_art_sources.rs`: one album cover chain for the cover route, the grid's background fill and the post-scan lane: `folder`/`cover`/`front` image, embedded cover, the folder's only image, then the providers in order.
- `src/album_details.rs`: album release type, label, styles (and year when tags have none) from the providers in order, first step of each radio metadata scheduler pass; a release group found by search queues a Cover Art Archive cover lookup.
- `src/artist_photo_sources.rs`: artist photos from the providers in order (TheAudioDB by MusicBrainz id) for the photo route, the post-scan lane and the photo picker.
- `src/image_thumb.rs`: JPEG thumbnail generation.
- `src/home_cache.rs`: bounded, change-counter-invalidated Home query cache.
- `src/scanner.rs`: music library scanning. An unreachable folder keeps its tracks, and a scan that would remove more than 200 tracks and more than 25% of a library keeps them too (the library reports `missing_kept`); "Remove missing tracks" deletes them on request. A folder scan (`scan_jobs.scope_paths`) looks at, and removes from, only the folders it names. A file that was moved or renamed keeps its track (same size and name, else same size, length and tags or folder). Two scans of one library never run at once.
- `src/library_watcher.rs`: watches every library that has been scanned once and has `watch_enabled`, and queues a folder scan once changes have been quiet for 30 s (5 min at most). Fixed local drives report changes through the OS (`notify`); network, removable and FUSE folders, and folders whose watch fails, are listed every 5 min and compared. Changes made while the server was off are found by comparing with the library. A folder that is offline or suddenly empty changes nothing.
- `src/tag_bag.rs`: keeps every text tag a file carries (ReplayGain, MusicBrainz ids, multi-value credits), not only the fixed scanner fields.
- `src/post_scan.rs`: follow-up jobs after scans.
- `src/artwork_cache.rs`: artwork caching.
- `src/waveform_map.rs`: waveform generation.
- `src/bpm_analysis.rs`: BPM analysis.
- `src/loudness_analysis.rs`: volume levelling. Measures tracks without ReplayGain tags, and BoogieMix mixes, with FFmpeg's ebur128 filter into `track_loudness`; the web player applies the gain, and Play On and Subsonic transcodes can too.
- `src/lane_failures.rs`: shared by the waveform, BPM and loudness passes: a file that fails 3 times is left alone until restart; a missing file is only skipped for an hour.
- `src/mix_worker.rs`: BoogieMix planning and rendering (MP3 320 or 16-bit FLAC per job); before ordering, a mix gives its own tracks sound profiles (`sound_profiles::profile_mix_tracks`, up to 180 s). The filter graph goes to FFmpeg in a temp file, so long playlists fit the Windows command line.
- `src/beat_grid.rs`: beat-grid detection used for BoogieMix transitions.
- `src/mix_priority_gate.rs`: BoogieMix job priority/concurrency gating.
- `src/story_image.rs`: BoogieMix story image generation.
- `src/share_image.rs`: what the downloadable PNGs share: embedded font, colours, cached covers, encoding.
- `src/recap.rs`, `src/recap_image.rs`: Listening recap: a daily check that stores finished years in `listening_recaps`, and the recap as a PNG (`/api/user/recap*`). The numbers are worked out in `boogiebox-db/src/recap.rs`.
- `src/deep_analysis.rs`: optional BoogieMix deep-analysis queueing and status. The Python worker runs madmom (key + beat grid in one process, `madmom_runner.py`) beside the stem separation when the CPU has cores to spare.
- `src/demucs_host.rs`: with a GPU, one resident Demucs process per running analysis (model loaded once; idle 5 min, replaced after 500 requests); the worker's separation requests are checked and relayed to it over stdio.
- `src/sound_profiles.rs`: Deep Analysis 2.0 sound profiles (PANNs embeddings in `track_sound_profiles`): background lane, in-memory index, Sounds Like This / Sound Radio, library similarity percentiles, and the sound term in the BoogieMix order.
- `src/smooth_order.rs`: Smooth Order: orders a playlist of 3 to 500 tracks by sound so each leads into the next, first track kept, tracks without a profile last (`/api/playlists/{id}/smooth-order`). Only for playback; the stored order never changes.
- `src/live_blend.rs`: plans beat-matched transitions: where two songs meet, for how many bars and at what speeds (at most 3 % off). `live_blend/library.rs` reads the songs, gives the ready percentage and queues analysis of upcoming songs (`/api/crossfade/*`). The player does the blend (ADR-0017).
- `src/playlist_suggestions.rs`: tracks that sound like the last five added to a manual playlist, weak matches left out (`/api/playlists/{id}/suggestions`).
- `src/sound_journey.rs`: Sound Journeys: a path of tracks between two songs along slerp waypoints between their profiles (progress + continuity scoring, at most 2 per artist, never twice in a row) for `/api/tracks/{id}/journey` and Subsonic `findSonicPath`.
- `src/artist_radio.rs`: Artist Radio queue building.
- `src/similar_artists.rs`: locally-owned similar-artist resolution.
- `src/radio_metadata.rs`: background MusicBrainz/ListenBrainz tag, mood-tag and popularity collection. Song listen counts are asked for with a connected ListenBrainz account's token (an admin's first); a refused sign-in pauses them for six hours.
- `src/tag_taxonomy.rs`: style/mood tag normalization for Artist Radio.
- `src/db_warmup.rs`: background cache warm-up on startup and library switch.
- `src/db_maintenance.rs`: weekly late-night `PRAGMA incremental_vacuum` sweep.
- `src/logging.rs`: `boogiebox-server.log` plus live-toggled, dated scan and deep-analysis debug logs.
- `src/logs.rs`: admin Logs view: lists the log files, reads them backwards a page at a time, follows appended lines, and masks secrets. Clients name files by key, never by path.
- `src/backup.rs`: scheduled and on-demand backups, live restore without a restart, first-run restore, a restore left pending at startup, and the `--list-backups` / `--restore` CLI. The database half lives in `boogiebox_db::backup`.
- `src/shutdown_event.rs`: lets the Windows tray launcher stop the server it started (a named event, handled like Ctrl+C).
- `src/event_log.rs`: Windows Event Log startup banner.
- `src/ffmpeg.rs`: FFmpeg and FFprobe resolution.
- `src/settings.rs`: global and per-user settings normalization.
- `src/server_config.rs`: database locator and packaged runtime config.
- `src/bin/boogiebox.rs`: the Windows tray launcher (`boogiebox.exe`). It runs `boogiebox-server.exe` without a console window and shows a notification-area icon with "Open BoogieBox" and "Exit".
- `src/bin/`: also maintenance utilities (`probe-init`, `perf-bench`, `boogiemix-feature-stats`).

`boogiebox-db` modules are split by domain: `music`, `playback`, `playlists`, `smart_playlists` (rule validation, compiling and evaluation with a 1 s query budget, stored membership, freshness checks), `smart_steer` (steering pills re-weighting membership inside the rules), `smart_suggest` (which pills to offer), `popularity` (ListenBrainz listen counts, or Last.fm counts kept from before, behind "Popular"), `playlist_import` (M3U/M3U8 matching), `artwork`, `boogiemix`, `jobs`, `radio`, `remote`, `subsonic` (credentials, API keys, stars, play queues, paged sync listings), `scrobble`, `radio_stations`, `favourites`, `activity`, `loudness`, `saved_eq` (per-user EQ curves for a song or an album), `backup` (`VACUUM INTO` snapshots, manifest, retention, path remaps), and `maintenance`.

## Frontend

The React client is the main user interface for desktop browser, mobile browser, and the desktop shell.

Important client modules:

- `client/src/App.tsx`: top-level routing and global app state.
- `client/src/api.ts`: typed API client and URL helpers.
- `client/src/components/`: desktop views and shared UI components.
- `client/src/mobile/`: mobile shell and mobile-specific views.
- `client/src/platform/`: browser and Tauri desktop platform abstractions, including OS media controls (Media Session).
- `client/src/native/`: the desktop Hi-Res output ("This PC"): `useNativePlayer` sends the current and next song to the engine and follows its events, plus link cache, badge wording, Audio output settings and Windows media controls.
- `client/src/remote/`: Play On: `usePlayOn` orchestration, per-browser playback target, shared SSE stream (`/api/remote/events`), `remoteBridge` mapping `PlayerState` changes to server actions, output picker, and takeover prompt.
- `client/src/jukebox/`: guest jukebox: the host's panel (`useJukebox`, `JukeboxPanel`, in the desktop queue and a phone sheet) and the guest page at `/jukebox`. `index.tsx` loads either that page or `App`, so guests load none of the signed-in app; `guestApi.ts` is the page's own small client.
- `client/src/audio/`: Web Audio EQ model, Vinyl Mode effects engine, volume levelling gain, and the sleep timer.
- `client/src/hooks/`: shared data hooks (Home data, deep-analysis status, scan activity, adaptive accent, keyboard shortcuts, backup health, smart playlist re-checks).
- `client/src/recap/`: Listening recap: data and actions (`useRecap`), the parts both pages share, and the desktop page; the phone page is `mobile/views/MobileRecapView`.
- `client/src/smartPlaylistRules.ts`: smart playlist rule model, validation and wording, shared by the desktop and mobile editors.
- `client/src/playlistImport.ts`: M3U/M3U8 import helpers.
- `client/src/activity/`: Activity feed (SSE with polling fallback) and the web player heartbeat.
- `client/src/playQueue/`: the saved play queue: restore after sign-in (paused at the saved position), debounced saves, position beacons, picking up a newer queue from another device.
- `client/src/soundsLike/`: Sounds Like This, Sound Radio and the Sound Journey panel (desktop modal, mobile sheet); Smooth Order (`useSmoothOrder.ts`) and playlist Suggestions (`PlaylistSuggestions.tsx`).
- `client/src/components/SettingsNav.tsx`: the Settings section list (Personal / Server / System, the Advanced drill-down with status hints) shown in the app's left bar, and the settings search.
- `client/src/types/`: shared TypeScript payload types.
- `client/src/version.ts`: app version displayed by the client.

### UI Design Language

The client uses an **icon-first design**: stat/metric boxes, tabs, and pill toggles all carry a small leading icon rather than bare text or numbers (see `App.tsx`'s `StatsBar`, `HomeView.tsx`'s `StatsWidget`/"Let's Boogie!" metrics, and the Browse page's Artists/Albums tabs). Icons are inline SVG (`viewBox="0 0 24 24"`, stroke-based, `currentColor`), sized ~14-20px inline or ~28-40px on cards/tiles; stat icons are tinted `var(--accent)`. Unbounded lists (e.g. genres) reuse one generic icon rather than a unique icon per item. New UI work should follow this convention — see `CLAUDE.md` for the full rule set.

## Desktop Shell

The `desktop/` project is a Tauri 2 wrapper around the web client. It provides Windows desktop packaging, local server discovery, and optional control of a packaged BoogieBox server executable.

Important desktop modules:

- `desktop/src-tauri/src/lib.rs`: Tauri application setup.
- `desktop/src-tauri/src/commands.rs`: commands exposed to the client.
- `desktop/src-tauri/src/config.rs`: desktop configuration handling.
- `desktop/src-tauri/src/server.rs`: server probing and discovery helpers.
- `desktop/src-tauri/src/server_process.rs`: optional packaged server process control.
- `desktop/src-tauri/src/windows/`: Windows-specific helpers.
- `desktop/src-tauri/src/audio.rs`: hosts the Hi-Res engine; the server page gets only the audio commands (a runtime capability for its origin); output settings live in `desktop-config.json`.
- `desktop/src-tauri/src/media_controls.rs`: Windows media controls (SMTC flyout, media keys, lock screen) and taskbar thumbnail buttons + progress while "This PC" plays.
- `desktop/src-tauri/crates/boogiebox-audio/`: the native engine (ADR-0009). The page keeps the queue and sends the current and next item; the engine reads each from `/media/n/{token}` with Range requests, decodes with symphonia (FLAC, ALAC, WAV, AIFF, MP3, AAC with gapless trim), resamples when needed, applies EQ, levelling, crossfade, beat-matched blends (`src/blend.rs`, ADR-0017) and dither unless Pure mode is on, and plays through WASAPI: exclusive mode at each file's own rate (bit-perfect at 100% volume), or shared mode through the Windows mixer. Same-format items join gaplessly; a lost device pauses and resumes within 30 s.

## Data Model

BoogieBox stores data in SQLite inside the folder selected during first-run setup. The packaged server stores the database-folder locator in `%PROGRAMDATA%\BoogieBox\boogiebox-config.json` on Windows or `/etc/boogiebox/boogiebox-config.json` on Linux; dev runs use the repo-root locator. Schema and migrations live in `boogiebox-db`; tracked migrations run once per id, so schema changes always add a new migration.

Core tables include:

- `users`, `sessions`
- `libraries`, `library_folders`, `artist_libraries`, `album_libraries`
- `tracks`, `artists`, `albums`, `tracks_fts`
- `artist_merges`, `artist_merge_members`, `artist_merge_moves`, `artist_name_aliases`
- `artist_ratings`, `album_ratings`, `track_ratings`, `play_history`
- `artist_styles`, `album_styles`, `track_tags`, `track_tag_sync`, `lastfm_cache` (the shared provider cache; the name is historical), `lyrics_cache`, `artist_eq_cache`
- `track_popularity`, `artist_popularity_sync` (ListenBrainz listen counts, or Last.fm scrobble counts kept from before, for the "Popular" steering pill)
- `scan_jobs`, `post_scan_jobs`, `scan_schedules`
- `playlists` (`kind` `manual` / `smart`), `playlist_tracks`, `smart_playlist_definitions`, `smart_playlist_content_revision`, `smart_playlist_user_revisions`, `crossfade_overrides`
- `track_waveforms`, `track_loudness`, `track_deep_analysis`, `track_mix_analysis`, `deep_analysis_jobs`
- `mix_jobs`, `mix_job_tracks`, `mix_job_logs`, `mix_outputs`, `mix_output_tracks`, `mix_transitions`, `boogiemix_plans`
- `upnp_renderers`, `remote_sessions`
- `subsonic_credentials` (encrypted Subsonic password, API key hash), `subsonic_stars`, `subsonic_play_queues`, `user_track_stats`
- `scrobble_accounts`, `scrobble_queue`, `internet_radio_stations`, `activity_events`
- `user_saved_eq` (per-user EQ curves saved for a song or an album)
- `settings`, `user_settings`, `provider_usage_stats`, `stats_cache`

## Background Work

Scanning discovers local music, writes normalized library rows, and queues post-scan work. Post-scan jobs handle artwork caching, waveform generation, BPM analysis, and optional deep-analysis work. Background loops also measure loudness for volume levelling, collect radio tags/moods, warm caches, run scheduled backups, and run weekly database maintenance. Smart playlists are re-evaluated on demand, when one is opened, its card is on screen, or BoogieMix, deep analysis, Subsonic or an export reads it, and only if its inputs changed (library content, the user's plays and ratings, or the clock for relative dates). BoogieMix rendering runs as a separate planning/rendering flow and writes downloadable mix outputs. Deep analysis shells out to the optional Python worker; Demucs (`demucs_runner.py`) and madmom beat tracking (`beatgrid_runner.py`) each run in their own process.

## Network Playback

- **DLNA MediaServer** (`dlna.rs`): optional; exposes the library to DLNA clients over SSDP + ContentDirectory.
- **Play On** (`upnp/` + `remote/`): BoogieBox acts as a UPnP AV control point. `RemoteManager` starts after setup (and after a database switch), discovers MediaRenderers, and runs one session actor per renderer that owns the server-side queue, drives the device over SOAP, polls state, keeps gapless `SetNext` prefetch in sync, and records plays. Renderers fetch audio and artwork from unauthenticated, short-lived token URLs (`/media/r/{token}`). Sessions persist in `remote_sessions` and are restored when the renderer is rediscovered. Another user's active session requires an explicit takeover. Play On does not depend on the DLNA server being enabled.

## Security Boundary

BoogieBox is intended for trusted local networks. It uses authenticated API sessions and protects local file access through server-side path validation, but it is not designed for direct public internet exposure. Play On renderer media is served without a session, behind random, short-lived tokens scoped to one track, mix, or cover. Subsonic apps send their password, token or API key in the request URL over plain HTTP, so the `/rest` API is for the home network too; apps download music for listening away from home. Opening BoogieBox to the internet (TLS, credential handling, CORS, rate limits) is future work, and the docs deliberately give no reverse-proxy or remote-access instructions.
