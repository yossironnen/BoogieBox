# Project Structure

BoogieBox is organized around a Rust backend, React client, Tauri desktop shell, optional BoogieMix Python worker assets, and Windows/Linux build scripts.

## Top Level

| Path | Purpose |
| --- | --- |
| `README.md` | Public project overview. |
| `CLAUDE.md` / `agents.md` | Agent instructions and high-level architecture summary. |
| `CONTRIBUTING.md` | Contribution guidelines. |
| `VERSION` | Canonical app version (synced by `npm run version:bump`). |
| `package.json` | Root developer scripts for tests, linting, Semgrep, and Rust checks. |
| `setup-dev.bat` | Interactive developer environment bootstrap. |
| `dev.bat` | Development launcher (Windows). |
| `dev.sh` | Development launcher (Linux); mirrors `dev.bat`. |
| `build-server-rust.bat` | Rust standalone server release and installer build flow (Windows). |
| `build-server-rust.sh` | Rust standalone server release build flow (Linux). |
| `build-desktop.bat` | Tauri desktop release build flow. |
| `build-docker-linux-amd64.bat` / `.sh` | Builds the Linux amd64 Docker image (CPU-only BoogieMix). |
| `Dockerfile.linux-amd64` / `docker-compose.linux-amd64.yml` | Linux amd64 Docker image and compose definitions. |
| `docker/linux-amd64/` | Container entrypoint for the Linux image. |
| `docs/` | Public and project documentation. |
| `client/` | React and TypeScript client. |
| `e2e/` | Playwright UI release suite run against the packaged server build (see `e2e/README.md`). |
| `server-rs/` | Rust server and database crates. |
| `desktop/` | Tauri desktop shell. |
| `Services/boogiemix/python/` | Optional Python BoogieMix deep-analysis worker assets. |
| `installer/` | Installer definitions (Inno Setup for Windows, systemd unit and install script for Linux). |
| `scripts/` | Repo-level helper scripts (version sync, Semgrep runner, seed data, UPnP probe, stale-deps check). |
| `website/` | Static public landing page (published by `.github/workflows/pages.yml`). |
| `_site/` | Committed copy of the landing page build. |
| `.github/` | GitHub Pages and Docker image workflows. |
| `tools/` | Local binary caches for packaged dependencies such as FFmpeg and WinSW. |

## Docs

| Path | Purpose |
| --- | --- |
| `docs/Architecture.md` | Runtime architecture and component responsibilities. |
| `docs/API.md` | REST API overview. |
| `docs/Development.md` | Local setup, build, and verification workflow. |
| `docs/ProjectStructure.md` | Repository layout reference. |
| `docs/backend-safety.md` | Backend safety rules. |
| `docs/testing.md` | Testing expectations. |
| `docs/git.md` | Git workflow notes. |
| `docs/DockerLinux.md` | Linux Docker image usage. |
| `docs/Screenshots/` | Screenshots used by the README. |
| `docs/agents/` | Agent workflow documentation. |
| `docs/adr/` | Architecture Decision Records (MADR-style; `template.md`, files `NNNN-kebab-title.md`). |
| `docs/memory/` | Repo-tracked project memory for development sessions. |

## Client

| Path | Purpose |
| --- | --- |
| `client/src/App.tsx` | App shell, routing, and global state. |
| `client/src/api.ts` | API client and response normalization. |
| `client/src/components/` | Desktop views and shared React components. |
| `client/src/mobile/` | Mobile shell and mobile-specific views. |
| `client/src/platform/` | Browser and desktop platform abstraction. |
| `client/src/native/` | Desktop Hi-Res output ("This PC"): engine driver hook, links, badge wording, Audio output settings, Windows media controls. |
| `client/src/remote/` | Play On hooks, SSE stream, PlayerState bridge, output picker, and takeover prompt. |
| `client/src/jukebox/` | Guest jukebox: host panel and the guest page (`/jukebox`). |
| `client/src/activity/` | Activity feed (SSE with polling fallback) and web player heartbeat. |
| `client/src/smartPlaylistRules.ts` | Smart playlist rule model, validation, and wording (desktop and mobile). |
| `client/src/audio/` | EQ model, Vinyl Mode effects engine, volume levelling gain, and sleep timer. |
| `client/src/hooks/` | Shared data hooks. |
| `client/src/__tests__/` | Client test suites. |
| `client/src/types/` | Shared TypeScript data shapes. |
| `client/src/version.ts` | Client-visible app version. |
| `client/public/` | Static assets copied into the Vite build. |
| `client/build/` | Generated client build output. |

## Rust Server

| Path | Purpose |
| --- | --- |
| `server-rs/Cargo.toml` | Rust workspace manifest. |
| `server-rs/crates/boogiebox-server/` | Axum server crate. |
| `server-rs/crates/boogiebox-server/src/main.rs` | Process entry and graceful shutdown. |
| `server-rs/crates/boogiebox-server/src/lib.rs` | `AppState`, route mounting, setup and database-switch flow. |
| `server-rs/crates/boogiebox-server/src/routes/` | API route groups. |
| `server-rs/crates/boogiebox-server/src/scanner.rs` | Music scanning (with the offline-folder guard and mass-removal brake). |
| `server-rs/crates/boogiebox-server/src/library_watcher.rs` | Finds changed library folders and queues scans of just those. |
| `server-rs/crates/boogiebox-server/src/loudness_analysis.rs` | Volume levelling measurements. |
| `server-rs/crates/boogiebox-server/src/backup.rs` | Backups, restores, and the backup CLI. |
| `server-rs/crates/boogiebox-server/src/logs.rs` | Admin Logs view (list, page, follow, mask secrets). |
| `server-rs/crates/boogiebox-server/src/post_scan.rs` | Post-scan job handling. |
| `server-rs/crates/boogiebox-server/src/mix_worker.rs` | BoogieMix planning and rendering. |
| `server-rs/crates/boogiebox-server/src/deep_analysis.rs` | BoogieMix deep-analysis orchestration. |
| `server-rs/crates/boogiebox-server/src/media_serve.rs` | Shared ranged serving and transcodes (browser, DLNA, Play On). |
| `server-rs/crates/boogiebox-server/src/native.rs` | Desktop Hi-Res engine links (`/media/n/{token}`). |
| `server-rs/crates/boogiebox-server/src/dlna.rs` | Optional DLNA MediaServer. |
| `server-rs/crates/boogiebox-server/src/upnp/` | UPnP AV control point: XML, device descriptions, SOAP, SSDP discovery, DIDL helpers. |
| `server-rs/crates/boogiebox-server/src/remote/` | Play On manager, renderer registry, media tokens, queue, and per-renderer session actors. |
| `server-rs/crates/boogiebox-server/src/bin/boogiebox.rs` | Windows tray launcher (`boogiebox.exe`). |
| `server-rs/crates/boogiebox-server/src/bin/` | Also maintenance utilities (`probe-init`, `perf-bench`, `boogiemix-feature-stats`). |
| `server-rs/crates/boogiebox-db/` | SQLite schema, migrations, and query helpers. |
| `server-rs/crates/boogiebox-db/src/smart_playlists.rs` | Smart playlist rules engine and stored membership. |
| `server-rs/crates/boogiebox-db/src/playlist_import.rs` | M3U/M3U8 import matcher. |

## Route Groups

| Path | Purpose |
| --- | --- |
| `routes/auth_routes.rs` | Login, logout, and current-user endpoints. |
| `routes/library_routes.rs` | Libraries, scan jobs, scan schedules, and "Remove missing tracks". |
| `routes/music_routes.rs` | Artists, albums, tracks, search, genres, stats, Artist Radio, and library radio. |
| `routes/playback_routes.rs` | Audio streaming, lyrics, history, and playback helpers. |
| `routes/playlist_routes.rs` | Playlists, playlist tracks, smart playlists, and M3U/M3U8 import and export. |
| `routes/artwork_routes.rs` | Artwork serving and caching. |
| `routes/settings_routes.rs` | Global and per-user settings. |
| `routes/boogiemix_routes.rs` | BoogieMix jobs, outputs, and deep-analysis status. |
| `routes/provider_routes.rs` | Metadata and provider integrations. |
| `routes/admin_routes.rs` | Admin users, libraries, folder browsing, queues, and diagnostics. |
| `routes/dlna_routes.rs` | Optional DLNA server controls. |
| `routes/crossfade_routes.rs` | Crossfade settings and overrides. |
| `routes/remote_routes.rs` | Play On renderer list/refresh/admin edits, icons, diagnostics, and `/media/r/{token}`. |
| `routes/remote_session_routes.rs` | Play On session load/command/queue/transfer/end and the `/api/remote/events` SSE stream. |
| `routes/native_routes.rs` | Desktop engine stream links and `/media/n/{token}` serving. |
| `routes/subsonic_routes.rs` | Subsonic password and API key management (the `/rest` API itself is in `src/subsonic/`). |
| `routes/favourites_routes.rs` | Favourites (hearts). |
| `routes/radio_routes.rs` | Internet radio stations and the stream relay. |
| `routes/scrobble_routes.rs` | Libre.fm, ListenBrainz and own-server scrobbling accounts. |
| `routes/activity_routes.rs` | Admin Activity snapshot, SSE feed, web player heartbeat, and mix-job cancel. |
| `routes/backup_routes.rs` | Backup settings, runs, restores, and first-run restore. |
| `routes/log_routes.rs` | Admin Logs view. |
| `routes/loudness_routes.rs` | Volume levelling values and status. |

## Desktop

| Path | Purpose |
| --- | --- |
| `desktop/package.json` | Desktop package metadata and scripts. |
| `desktop/src-tauri/tauri.conf.json` | Tauri app configuration. |
| `desktop/src-tauri/src/lib.rs` | Tauri app setup. |
| `desktop/src-tauri/src/commands.rs` | Client-callable desktop commands. |
| `desktop/src-tauri/src/config.rs` | Desktop config persistence. |
| `desktop/src-tauri/src/server.rs` | Server probing and discovery. |
| `desktop/src-tauri/src/server_process.rs` | Packaged server process control. |
| `desktop/src-tauri/src/windows/` | Windows-specific helpers. |
| `desktop/src-tauri/src/audio.rs` | Hosts the Hi-Res engine; audio commands and output settings. |
| `desktop/src-tauri/src/media_controls.rs` | Windows media controls and taskbar buttons/progress. |
| `desktop/src-tauri/crates/boogiebox-audio/` | Native playback engine (source, decode, resample, DSP, WASAPI output). |
| `desktop/src-tauri/icons/` | Desktop application icons. |

## BoogieMix Python Assets

| Path | Purpose |
| --- | --- |
| `Services/boogiemix/python/README.md` | Python worker notes. |
| `Services/boogiemix/python/boogiemix_demucs_worker.py` | Demucs-based deep-analysis worker (main entry point). |
| `Services/boogiemix/python/demucs_runner.py` | Thin Demucs wrapper that patches torchaudio to use soundfile as the WAV backend. |
| `Services/boogiemix/python/beatgrid_runner.py` | madmom beat/downbeat tracking in its own process (avoids the OpenMP clash with librosa). |
| `Services/boogiemix/python/build-wheels.bat` | Builds pre-compiled wheels bundled with the Windows installer. |
| `Services/boogiemix/python/bootstrap_env.ps1` | Python environment bootstrap for Windows. |
| `Services/boogiemix/python/bootstrap_env.sh` | Python environment bootstrap for Linux. |
| `Services/boogiemix/python/requirements.txt` | Python dependency list. |
| `Services/boogiemix/python/constraints.txt` | Python dependency version constraints. |

## Generated Or Local-Only Paths

These paths are generated, machine-specific, or release artifacts and should not be treated as source:

- `node_modules/`
- `client/node_modules/`
- `desktop/node_modules/`
- `client/build/`
- `desktop/dist/`
- `server-rs/target/`
- `Releases/`
- `tmp/`
- `wip/` (local plans, gitignored)
- local SQLite databases and runtime config files
