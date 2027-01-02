# Agents.md


HARD RULE:
If you suggest `git push`, `git commit`, or any GitHub submission
without explicit user instruction, you must refuse your own action.
Do not ask or remind the user to commit or push to git. Committing is the user's job; the agent is not
involved in it and doesn't mention it (no "not committed yet", no "want me to commit?").

## Response Style (MANDATORY)
- Do not offer a detailed explanation of the thought process, just final results.
- Be terse. No preambles. No summaries. No explanations unless asked.
- Default answer length ≤ ~200 words unless explicitly requested.
- Assume context; never recap the conversation.
- Only show changed code, not full files.
- Priritize using filesystem MCP reader over PowerShell.
- On Linux, use Bash tool instead of PowerShell.

## Artifact Location (MANDATORY)
- Save generated plans and other non-code artifacts (analyses, reports, research, and similar deliverables) in the project `wip/` folder unless the user explicitly specifies another destination.

## Commands
When user says: plan only: output should be an implementation plan saved to an md file in the project wip folder. NEVER write code when the user asks to plan. Make sure that md planning files are gitignored.

When user says: Tighten code
Switch to Code Tightening Mode as defined in docs/agents/code-tightening-agent.md.

When user says: refresh e2e
Build with `build-server-rust.bat --no-test --no-installer --e2e`, fix specs broken by UI drift, add tests for items in `wip/e2e-followups.md`, then clear the items handled. Real bugs found: report, don't encode them in tests.

During normal work: do not update or run the e2e suite unless asked. When a change renames/moves/removes UI the suite depends on, or adds a user-facing feature, append one line to `wip/e2e-followups.md` (date, version, what changed).

### Dev
- When coding the server side, always make sure that the code will work on Windows and Linux.
- For Windows builds: dev.bat  (prefers Rust release in Releases\boogiebox-VERSION-win-rs\)
- For Linux builds: dev.sh (prefers Rust release in Releases/boogiebox-VERSION-linux-rs/)

### Standalone EXE / Installer (Rust — primary end-user release)
For Windows:
   build-server-rust.bat
   build-server-rust.bat --no-installer  (release folder only, no Inno Setup)
   build-server-rust.bat --no-test --no-installer (release folder only, no Inno Setup, no testing)
   build-server-rust.bat --smoke         (build + start/probe/stop)
   build-server-rust.bat --e2e           (build + Playwright UI release suite, see e2e/README.md)
For Linux:
   build-server-rust.sh
   build-server-rust.sh --no-installer  (release folder only, no Inno Setup)
   build-server-rust.sh --no-test --no-installer (release folder only, no Inno Setup, no testing)
   build-server-rust.sh --smoke         (build + start/probe/stop)
   build-server-rust.sh --e2e           (build + Playwright UI release suite, see e2e/README.md)

### DB
Database is initialized/migrated by the Rust server at startup after first-run setup selects the data folder.

## Architecture (High-Level)

Self-hosted music library app. Supports Windows and Linux (server-only on Linux).

- Rust Axum API + React client
- SQLite via `rusqlite` in `server-rs`
- Music-only libraries; legacy movie/TV/video schema and UI have been removed
- Play On: playback on LAN UPnP/DLNA renderers (server-side queue + session actor per renderer)
- Async music scanner plus post-scan follow-up jobs for artwork, waveforms, BPM, loudness (volume levelling), and BoogieMix deep analysis
- Smart playlists (rule-picked, stored membership refreshed on demand), M3U/M3U8 import, scheduled backups with live restore
- Optional Python BoogieMix deep-analysis worker under `Services/boogiemix/python/`
- Standalone Rust server build/package flow via `build-server-rust.bat` for Windows  or 'build-server-rust.sh' for Linux


### Rust Server (`server-rs/crates/boogiebox-server/src`)
main.rs — startup, Tokio runtime, graceful shutdown  
lib.rs — AppState, route mounting, CORS, middleware  
auth.rs — PBKDF2-SHA512 PIN hashing, UUID v7 sessions, brute-force tracker, Axum extractors  
cors.rs — localhost/loopback/private-LAN/single-label origin allowlist  
server_config.rs — On Windows `boogiebox-config.json` locator (ProgramData, exe-adjacent, CWD, env overrides)  
server_config.rs — On Linux `boogiebox-config.json` locator (/etc/boogiebox/ or ~/.config/boogiebox/, exe-adjacent, CWD, env overrides)
settings.rs — global + per-user settings normalization  
ffmpeg.rs — FFmpeg/FFprobe resolution, transcode spawn, waveform generation  
scanner.rs — async music scan worker (ID3v2, FLAC, Ogg, MP4/M4A tag parsing, technical metadata; offline-folder guard + mass-removal brake; folder scans; moved and renamed files keep their track)  
library_watcher.rs — scans folders whose files changed: OS events on local drives, a listing every 5 min on network folders  
tag_bag.rs — keeps every text tag a file carries (ReplayGain, MusicBrainz ids, multi-value credits)  
loudness_analysis.rs — volume levelling: ebur128 measurement of untagged tracks and mixes into `track_loudness`  
lane_failures.rs — waveform/BPM/loudness lanes give up on a file after 3 failures (until restart)  
post_scan.rs — async post-scan lanes (art caching, artist ids, lyrics, Discogs album metadata)  
mix_worker.rs — BoogieMix render + AI planner + deep-analysis Python orchestration  
demucs_host.rs — resident Demucs process(es) for deep analysis (model loaded once; worker requests relayed over stdio)  
sound_profiles.rs — Deep Analysis 2.0 sound profiles: background lane, in-memory index, Sounds Like This / Sound Radio, BoogieMix sound term  
sound_journey.rs — Sound Journeys: path of tracks between two songs (`/api/tracks/{id}/journey`, Subsonic `findSonicPath`)  
smooth_order.rs — Smooth Order: playlist order where each track leads into the next, playback only (`/api/playlists/{id}/smooth-order`)  
live_blend.rs — Match the beat: where two songs meet on the beat (`/api/crossfade/plan`), ready percentage, reference clips; the player blends (ADR-0017)  
playlist_suggestions.rs — tracks that sound like the last ones added to a playlist (`/api/playlists/{id}/suggestions`)  
musicbrainz_gate.rs — one paced queue for every MusicBrainz request (user lookups before background passes)  
track_tag_lookup.rs — MusicBrainz track tags: several songs of one artist per search, tags of all matching recordings  
dlna.rs — SSDP + Axum DLNA server, ContentDirectory Browse, audio streaming  
media_serve.rs — shared ranged serving + MP3/WAV transcodes (browser, DLNA, Play On)  
native.rs — desktop Hi-Res engine links (`POST /api/native/stream-tokens`, `/media/n/{token}`: original file with Range, or 24-bit WAV for Opus/WMA)  
upnp/ — UPnP AV control point (XML, device descriptions, SOAP, SSDP discovery, DIDL helpers)  
remote/ — Play On: RemoteManager, renderer registry, media tokens (`/media/r/{token}`), queue, per-renderer session actors  
jukebox.rs — guest jukebox (ADR-0018): guests' passes, limits and requests on a Play On speaker, in memory (`/api/jukebox/*`)  
subsonic/ — OpenSubsonic-compatible `/rest` API for third-party apps (auth via per-user Subsonic password or OpenSubsonic API key, XML/JSON rendering, browse/search/stream/scrobble, internet radio, jukebox via Play On, saved play queue, scan status/start, transcode offsets; LAN-only)  
recap.rs — Listening recap: daily check that keeps finished years (`/api/user/recap`, computed in `boogiebox-db/src/recap.rs`)  
recap_image.rs / story_image.rs — downloadable PNGs (recap, BoogieMix story); shared font, colours and covers in share_image.rs  
plays.rs — shared play hub: now-playing list (web, Play On, Subsonic), play started/finished events, scrobble threshold  
backup.rs — scheduled/on-demand backups, live restore, first-run restore, `--list-backups`/`--restore` CLI  
logs.rs — admin Logs view (list, page backwards, follow, mask secrets; files named by key)  
shutdown_event.rs — lets the Windows tray launcher stop the server  
bin/boogiebox.rs — Windows tray launcher (`boogiebox.exe`)  
activity.rs — admin Activity page: live transfer tracking (byte-counted responses), download sessions, web player heartbeats, persisted 7-day history, snapshot builder  
scrobbling/ — Libre.fm, ListenBrainz and own-server (Maloja, Koito) scrobble forwarder (encrypted per-user accounts, queued delivery with retries, Libre.fm sign-in)  
providers.rs — Discogs, Deezer, Spotify, Cover Art Archive, LRCLIB, lyrics.ovh  
provider_order.rs — metadata source order per data kind (built-in or the admin's custom order; ADR-0016)  
album_art_sources.rs / artist_photo_sources.rs — album cover and artist photo chains (local first, then providers in order)  
album_details.rs — album release type, label, styles, year from providers in order (radio metadata scheduler)  
artwork_cache.rs — SHA-1 cache-key shards, UUID v7 markers, folder.jpg discovery  
image_thumb.rs — JPEG thumbnail generation (pure Rust `image` crate)  
deep_analysis.rs — Python/Demucs/Torch capability detection and job orchestration  
routes/ — Axum route modules per domain (admin, auth, settings, library [libraries/scans/schedules], music, playlist, playback, crossfade, artwork, provider, boogiemix, dlna, remote, remote_session, jukebox [guest jukebox: host + guest routes], subsonic [Subsonic password + API key management], favourites, radio [internet radio + stream relay], scrobble [scrobbling accounts], activity [admin Activity snapshot + SSE, heartbeat, admin mix cancel], backup, log [admin Logs], loudness, play_queue [saved play queue shared with Subsonic])


### Client (`client/src`)

`api.ts` — API client  
`App.tsx` — global state + routing  
`Player.tsx` — `<audio>` playback, queue, crossfade/preload logic  
`components/BrowseView.tsx` — music browse  
`components/HomeView.tsx` — home dashboard  
`components/PlaylistsView.tsx` — playlists + BoogieMix controls  
`components/SettingsPage.tsx` — settings/admin surfaces  
`components/ActivityView.tsx` — admin Activity page (desktop)  
`activity/` — Activity feed (SSE + polling fallback), web player heartbeat, types, wording  
`recap/` — Listening recap (desktop page + parts shared with `mobile/views/MobileRecapView`), its chart, clock and wording  
`playQueue/` — saved play queue: restore paused after sign-in, saves, position beacons, pick-up from another device  
`soundsLike/` — Sounds Like This, Sound Radio, Sound Journey panel, Smooth Order, playlist Suggestions (desktop + mobile)  
`components/SettingsNav.tsx` — Settings section list in the left bar (Personal/Server/System, Advanced drill-down with status hints) + settings search  
`smartPlaylistRules.ts` — smart playlist rule model, validation, wording (desktop + mobile)  
`components/SmartPlaylistEditor.tsx` — smart playlist rules editor with live preview  
`components/PlaylistImport.tsx` — M3U/M3U8 import preview  
`audio/` — EQ, Vinyl Mode, volume levelling gain, crossfade ramp, beat-matched transitions (`beatMatch.ts`), sleep timer  
`components/ContextMenu.tsx` — shared context menu  
`mobile/` — mobile shell and mobile-specific views  
`platform/` — browser/desktop platform abstraction  
`remote/` — Play On client (usePlayOn, SSE events, PlayerState bridge, output picker)  
`jukebox/` — guest jukebox: host panel (QR code, requests, guests) and the separate guest page at `/jukebox` (loaded by `index.tsx` instead of `App`)  
`native/` — desktop Hi-Res output ("This PC"): useNativePlayer drives the engine, links, badge wording, Audio output settings, Windows media controls  
`version.ts` — app version

### Desktop (`desktop/src-tauri`, Windows only)

`src/audio.rs` — hosts the engine, audio commands for the server page, settings in `desktop-config.json`  
`src/media_controls.rs` — Windows media controls (SMTC), taskbar buttons + progress  
`crates/boogiebox-audio/` — native engine: HTTP Range source, symphonia decode (AAC gapless trim), resample, EQ/levelling/crossfade, beat-matched blends (`blend.rs`), WASAPI shared/exclusive output  

## UI Design Conventions (MANDATORY)

The client follows an **icon-first design language**. Any new or redesigned UI surface (stat boxes, tabs, toggles, buttons, list rows, cards) MUST follow it:

- Every stat/metric value gets a small leading icon (left of the number/label), not a bare number or text-only pill. See `client/src/App.tsx` `StatsBar`, `client/src/components/HomeView.tsx` `StatsWidget` and the "Let's Boogie!" metric tiles for the reference pattern.
- Tabs and pill-style view toggles get an icon before the label (see Browse page Artists/Albums tabs), not text alone.
- Icons are inline SVG, `viewBox="0 0 24 24"`, stroke-based (`stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"`, `fill="none"`) unless a filled glyph reads better small (e.g. a play triangle). Typical size 14–20px inline, 28–40px when it anchors a card/tile.
- Stat/metric icons are colored `var(--accent)` at ~0.85 opacity; neutral chrome (tab icons, toggle icons) inherit `currentColor` from the button's own text color so active/inactive state is automatic.
- For an unbounded or highly variable list (e.g. genres), do not invent a unique icon per item — reuse one consistent generic icon for the whole list instead.
- Reuse an existing icon component in the same file before adding a new one; keep new icon components colocated near the components/styles that use them.
- A primary call-to-action button (e.g. "Start", a play action) can be icon-only once the icon is unambiguous — carry the text via `title`/`aria-label` for accessibility, not as visible label text.
- When replacing a native form control (`<select multiple>`, plain checkboxes) with a custom picker, prefer icon+label chips/cards over the native control, and add a search/filter input once the list can be long.

## Database

SQLite at `boogiebox.db` inside the folder selected during first-run setup. Packaged server installs store the locator in `%PROGRAMDATA%\BoogieBox\boogiebox-config.json` for Windows or '/etc/boogiebox/boogiebox-config.json' on Linux; source-tree/dev runs use repo-root `boogiebox-config.json`.

Schema and migrations live in `server-rs/crates/boogiebox-db`.

Core tables:
libraries, library_folders  
libraries -> tracks -> artists, albums  
tracks_fts (FTS5 unicode61)  
artist_ratings, album_ratings, track_ratings  
scan_jobs, scan_schedules, post_scan_jobs  
playlists (kind manual/smart), playlist_tracks, smart_playlist_definitions  
track_waveforms, track_loudness, track_deep_analysis  
mix_jobs, mix_job_tracks, mix_outputs  
upnp_renderers, remote_sessions  
subsonic_credentials, subsonic_stars, subsonic_play_queues, user_track_stats  
scrobble_accounts, scrobble_queue, internet_radio_stations  
activity_events  
user_saved_eq, track_popularity, listening_recaps  
settings, user_settings, provider_usage_stats  

Fresh databases are music-only. Upgrade migrations remove legacy movie/TV/video tables and settings.  
Albums are grouped/deduped by `(title, album_artist)`.  
Windows builds only: Preserve UNC paths in Rust route and filesystem handling.

## Change Logging (MANDATORY)

After EVERY file change:

Append to `changes.log`:

[YYYY-MM-DD HH:MM:SS] ACTION: <CREATE|MODIFY|DELETE> FILE: <path> DESCRIPTION: <brief>

Never skip. Create file if missing.


## Project Memory (MANDATORY)

Use the memory files in `docs/memory/` to preserve context across machines. They are gitignored (private notes, not for the public repo); each machine links the folder to one shared copy kept outside git.

At the start of a task:
- Read `docs/memory/CURRENT_STATE.md`
- Read `docs/memory/ACTIVE_WORK.md`

During work:
- Update `docs/memory/ACTIVE_WORK.md` when a task becomes active, blocked, or handed off
- Update `docs/memory/CURRENT_STATE.md` when durable project state changes
- Update `docs/memory/DECISIONS.md` for important decisions worth keeping
- For big decisions (architecture, product scope, cross-cutting rules, anything hard to reverse), also add an ADR in `docs/adr/`: copy `docs/adr/template.md` to `NNNN-kebab-title.md` (next number), status Proposed until the user accepts it. When a decision replaces an older ADR, mark the old one Superseded and link both ways.
- Update `docs/memory/ENVIRONMENT.md` only for machine-specific notes

Do not store secrets, tokens, or private credentials in memory files.

General memory rule:
All files under the docs/memory/archive folder have already been implemented and should not be used, except for reference if asked.

## Versioning (MANDATORY)

While iterating, run only targeted checks for what changed:
- Rust: `cargo test --manifest-path server-rs/Cargo.toml -p <crate> <test_filter>`
- Client: `npm --prefix client test -- <file_or_pattern>`

Once, before finishing, run the full checks scoped by what changed in the task:
- Rust changed (`.rs`): `npm run server-rs:test`, `npm run server-rs:fmt:check`, `npm run server-rs:clippy`
- Client/scripts changed (`.ts/.tsx/.js/.jsx/.css`, scripts): `npm --prefix client test`, `npm --prefix client run typecheck`, `npm run lint:eslint`
- Both changed: `npm test` and `npm run lint` (`lint` already includes clippy; do not run clippy again)
- Always: `npm run security:semgrep`
- Run independent checks (lint, semgrep, tests) in parallel where possible.
- Ensure all tests pass before finishing.

If ANY code file changes (`.ts/.tsx/.js/.jsx/.css/.rs` or scripts, including `e2e/` and tests):

1. Run `npm run version:bump` once per task that changes code, even when the current version was never committed or released. Never reuse the current version for new code changes.
2. Include updated `client/src/version.ts`
3. Windows builds only: ensure desktop/package metadata matches the app version:
   - `desktop/src-tauri/tauri.conf.json` `version`
   - `desktop/package.json` `version`
   - `desktop/src-tauri/Cargo.toml` `version`
4. Log version change in `changes.log`
5. Do NOT bump if no code changed.
6. Explicitly say if a version was bumped or not.

## Mandatory Rules (All Apply)

Do NOT push or commit to GitHUB unless explicitly asked.

Follow:
- docs/backend-safety.md
- docs/testing.md
- docs/git.md ONLY if asked to push to GIT
