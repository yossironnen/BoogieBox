# UI release suite (Playwright)

End-to-end browser tests to run before publishing a release. They drive the **packaged server**
from `Releases/boogiebox-<VERSION>-win-rs` (or `-linux-rs`) against a generated music library in a
throwaway data folder, so they test what ships.

## One-time setup

```
npm install
npm run e2e:install        # downloads Playwright's Chromium
```

## Before a release

One command builds the release and runs the suite against it:

```
build-server-rust.bat --e2e                         # or ./build-server-rust.sh --e2e on Linux
```

`--e2e` combines with the other flags (e.g. `--no-test --no-installer --e2e`), installs Chromium if needed and
makes the build exit non-zero when a test fails. To run the suite on its own against an existing build:

```
npm run e2e
npm run e2e:report                                  # HTML report, traces and videos of failures
```

The suite itself takes about 7 minutes. Exit code is non-zero if anything fails. `npm run e2e` first checks that
Playwright and its Chromium browser are installed and prints the install command if not.

| Command | What it does |
| --- | --- |
| `npm run e2e` | Full suite, headless |
| `npm run e2e -- tests/desktop/playback.spec.ts` | One file |
| `npm run e2e -- -g "playlist"` | Tests whose name matches |
| `npm run e2e:headed` | Watch it run in a browser window |
| `npm run e2e:ui` | Playwright UI mode (step through, time-travel) |
| `npm run e2e:serve` | Start the sandbox server + library and leave it running (http://127.0.0.1:3917) |
| `npm run e2e:typecheck` | Type-check the suite |

## What a run does

1. Picks the server: `Releases/boogiebox-<VERSION>-*-rs`. If that folder is missing it falls back to the newest
   release folder and prints a warning. Set `BOOGIEBOX_E2E_STRICT_VERSION=1` to fail instead (use this for real
   release checks).
2. Wipes `tmp/e2e-run/` and copies in a fixture library of 10 short sine-tone tracks: MP3, FLAC and M4A, 3 artists,
   4 albums, `folder.jpg` covers and one album with only embedded covers. "Harbor Lights" (MP3) and "Antenna Bloom"
   (FLAC) carry ReplayGain tags; "Folded Orbit" is an untagged loud track for the loudness lane to measure. The audio
   is generated with FFmpeg once and cached in `tmp/e2e-fixtures/`.
   A fourth artist, Lumen Drift (8 more tracks), carries the album editions fixtures: "Salt Meridian" and its "(Deluxe Edition)",
   a FLAC copy of one Salt Meridian track in a second folder, one album spelled "Tidewater Vol 2" / "Tidewater Vol. 2",
   and a "Lumen Drift feat. Halcyon Vale" track. A fifth artist, Coral Ledger (5 tracks), has "Harbor Glass" in two folders
   tagged with two MusicBrainz release ids, which the scan splits into two albums (D4); the 2016 folder has no picture (its
   cover comes from the mock Cover Art Archive) and the 2019 one a single image with a name that doesn't say cover. Per-album specs skip these
   (`CORE_ALBUMS`); `editions.spec.ts` checks them.
3. Starts a mock of every online provider on port 3919 (`support/providers.ts`: MusicBrainz, ListenBrainz, Wikidata,
   Wikipedia, TheAudioDB, Deezer, Libre.fm, an own ListenBrainz-compatible server, the GitHub releases feed of the
   update check; lyrics, Discogs and Spotify answer 404) and points the server's `BOOGIEBOX_*_API_BASE` overrides at it, so a run never reaches the internet and
   provider answers never change. The Aurora Static files carry MusicBrainz artist (and, for Neon Tides, release
   group) ids the mock knows. Specs read the requests the server made at `GET /__requests`.
4. Starts the server on port 3917. Every place it could read a config locator or data folder from
   (`BOOGIEBOX_CONFIG_PATH`, `PROGRAMDATA`, `LOCALAPPDATA`, `HOME`, the working directory) points into `tmp/e2e-run/`,
   so a run never touches a real database. It refuses to start if a `boogiebox-config.json` sits next to the exe.
5. **setup** project: first-run setup through the UI, admin sign-in, add the library, scan.
6. **desktop** (1440×900) and **mobile** (Pixel 7) projects reuse that signed-in session.
7. Stops the server and the mock.

Every test also fails on uncaught page errors, app `console.error` output and any HTTP 5xx response. Every test starts
with the admin's saved play queue cleared (`support/test.ts`), because a page load would otherwise restore the queue
the previous test left.

## Coverage

| Area | Spec |
| --- | --- |
| First-run setup, library add + scan | `tests/first-run.setup.ts` |
| Every view and Settings tab renders, version, sidebar, Home command bar, Settings drill-down left bar (Home row, Advanced one section at a time with status hints, Back to Settings, reopens where left, collapsed icon rows) | `tests/desktop/shell.spec.ts` |
| Browse artists/albums, drill-down, per-format tags, M4A track numbers, Track Info bit depth, artwork (folder.jpg and embedded covers), genres, ratings, scan safety (offline folder, mass-removal brake, Remove missing tracks) | `tests/desktop/library.spec.ts` |
| Artist page: Top 5 Songs (owned songs play and queue each other, missing ones are listed only, Play Top 5; the top songs are mocked), albums as tiles or table with the choice remembered | `tests/desktop/artist-page.spec.ts` |
| Real audio playback per format, transport, queue, seek, auto-advance, OS media controls (MediaSession), sleep timer (minutes fade/pause with `page.clock`, end of track, cancel), Auto EQ (graph and band controls locked while on, own EQ kept, follows an album genre set in Edit metadata), Saved EQ (save for a song, status line, kept after a reload, remove), loudness levelling (ReplayGain tags, measured tracks, player gain, the Volume levelling and Server levelling settings cards, the Advanced "Server levelling" shortcut) | `tests/desktop/playback.spec.ts` |
| Saved play queue (`/api/play-queue`): a reload restores the queue, current track and position paused, with repeat; a paused page takes a newer queue saved on another device when it gets focus, a playing page keeps its own; Clear empties it | `tests/desktop/queue.spec.ts` |
| Keyboard shortcuts (transport, volume, mute, `/` search, `?` help) and when they stay quiet | `tests/desktop/shortcuts.spec.ts` |
| Playlist create / add / rename / play / delete, M3U import (preview tiles, not-found download, file order), smart playlist API (preview, create, manual edits refused, export), steering pills (steer API, pills that are on, Reset, queue prompt, editor "Pills on" line), Style rule field, BoogieMix start panel File format (FLAC hint for lossy tracks, the job asks for FLAC, "· FLAC" in the status popover; the job is answered by the test) | `tests/desktop/playlists.spec.ts` |
| Search by title/artist/album, genre filter | `tests/desktop/search.spec.ts` |
| Album editions and credits: spelling variants merged at scan, duplicate copies (copies chip, Track Info "Other copies"), versions (badge, Versions Group/Show all, edition label, "originally" year line, Other versions, pin), Original year and Composer smart rule fields, artist page Year sort by original year, featured artists (Featured Show, stats, Credits section, track row links, Track Info Credits tab), Now Playing "Go to artist" chooser, Settings › Libraries Check editions (locked and untagged rows mocked), Artist credits preview, never-split names and per-library sources | `tests/desktop/editions.spec.ts` |
| PIN users, wrong PIN, non-admin UI, sign-out, delete | `tests/desktop/users.spec.ts` |
| Favourites (incl. Home Favourites card art and counts), radio stations, themes (incl. Dark (classic) kept by the server), Subsonic switch, Activity (web playback; running background passes, mocked), Home (Continue listening hero: open, Play album, Shuffle; Recent Albums View all; Let's Boogie! range, streak day chain, record ring, daily bars, top artist photo and link from `/api/user/listening`; listening tabs), Home smart playlists | `tests/desktop/features.spec.ts` |
| Free music sources against the mock providers: Wikipedia/TheAudioDB bios and credits, ListenBrainz stats and top songs, Deezer top songs (neither in the library: plain rows, no links), album text by release group (tagged, and found by a release-group search), Refresh Metadata MusicBrainz results, the Free music sources switch (off: no MusicBrainz request; Artist Radio note), Libre.fm sign-in through the callback, own server connect (wrong token refused) and disconnect, no Last.fm left in Settings | `tests/desktop/providers.spec.ts` |
| Mobile shell, browse, search, theme picker, Now Playing, OS media controls, Equalizer sheet fit and Saved EQ block, Sleep tool, M3U import sheet, steering pills, Scrobbling targets, album versions (badge, Other versions, pin) and copies chip, Sounds Like This / Sound Radio (Track Actions sublines, sheet, Now Playing wave tool), Journey From Here (sheet, search, path, Play journey), admin tools beat tracking warning, a reload keeps the queue in the mini player (paused where it was), BoogieMix file format FLAC hint, Smooth Order, Suggestions, swiping a playlist track away, Match the beat | `tests/mobile/mobile.spec.ts` |
| Smooth Order and playlist Suggestions with mocked profiles and answers (`support/playlists.ts`): plays the order it gets and leaves the playlist alone, off under 3 and over 500 tracks, the real server's "no sound profiles yet"; Add puts the next suggestion in the same place, Refresh, none for smart playlists, neither without profiles | `tests/desktop/sound-playlists.spec.ts` |
| Settings › Advanced: Match the beat under Crossfade (ready percentage, kept after a reload), a BPM analysis run in progress (mocked) | `tests/desktop/advanced.spec.ts` |
| Scan when files change: the switch per library, and a real run of it (files added, renamed and deleted are scanned after about 30 s, a renamed file stays the same track). The scan safety tests in `library.spec.ts` switch it off while they move folders | `tests/desktop/watch.spec.ts` |
| Backup: back up now (with an uploaded cover), schedule/keep, delete | `tests/desktop/backup.spec.ts` |
| Update check against the mock releases feed: About "Updates" card and sidebar notice for a newer release, "Up to date", switch off (no request), unreachable feed keeps the cached result | `tests/desktop/updates.spec.ts` |
| BoogieMix "Deep Analysis 2.0" card with mocked setup/status answers: not installed, Install (step progress, output), Cancel, failed (reason, Try again), ready with GPU, Remove, sound model row (Download, progress, Cancel without a confirm, ready + sound profile count), beat tracking warning, Linux hint | `tests/desktop/boogiemix-setup.spec.ts` |
| "Sounds Like This" and Sound Radio with mocked profiles and picks (`support/boogiemix.ts`): track menu entries, the modal list and playing a pick, Sound Radio from the menu and from the modal, the dock wave button, the real server's "no sound profile yet" answer; "Sonically Similar" albums on the album page (tiles, opening one, hidden without profiles) | `tests/desktop/sounds-like.spec.ts` |
| Sound journeys with mocked profiles and paths (`support/boogiemix.ts` `mockSoundJourney`): "Journey from here…" in the track menu, destination search and "From your queue", length chips (request count), Play journey, Play from a stop, Change destination, Save as playlist (numbered second copy), Add to queue, a destination without a profile, the real server's "no sound profile yet" for the start | `tests/desktop/journey.spec.ts` |
| Desktop app links API: track link with `Range` and no session, per-item errors, radio link (`decode: live`), the engine's Activity row (source `desktop`) | `tests/desktop/native.spec.ts` |
| Restore (project `restore`, runs last because it signs everyone out): live restore, first-run restore on a second fresh server with a remapped music folder | `tests/restore/restore.spec.ts` |

Not covered (needs hardware or a real service): Play On renderers, DLNA, BoogieMix rendering/deep analysis, the real
provider services (only the mock is tested), the desktop (Tauri) shell: its connection screen, This PC output in Play On,
Audio output settings, Pure mode, the EQ and levelling on This PC, remember-progress playlists and gapless AAC on the native
engine (only the server API it uses is in `native.spec.ts`). Activity's running background passes finish too fast on the
fixture library to catch, so their rows are mocked. Steering pill suggestions are not covered either: the
server offers a pill only with at least 10 tracks behind it and style tags from providers, so the tests turn pills on
over the API instead.

## Options

| Variable | Default | Purpose |
| --- | --- | --- |
| `BOOGIEBOX_E2E_SERVER_EXE` | release for `VERSION` | Test a specific `boogiebox-server(.exe)` |
| `BOOGIEBOX_E2E_STRICT_VERSION` | off | `1` = fail when the `VERSION` build is missing |
| `BOOGIEBOX_E2E_PORT` | `3917` | Server port |
| `BOOGIEBOX_E2E_PORT2` | `3918` | Port of the second, fresh server the first-run restore test starts |
| `BOOGIEBOX_E2E_PROVIDER_PORT` | `3919` | Port of the mock providers |
| `BOOGIEBOX_PRUNE_BRAKE_MIN` | `2` | Passed to the server: lowers the scan's mass-removal brake floor (normally 200 tracks) so the fixture library can trip it |

## Writing tests

- Import `test`, `expect` and helpers from `support/test.ts`, not from `@playwright/test`.
- Prefer roles and accessible names (`getByRole('button', { name: 'Play All' })`); the app labels most controls.
- Tests share one server and run serially. Give anything you create a `uniqueName()` and delete it at the end.
- Never log the stored admin session out; sign other users in with `browser.newContext()` (see `users.spec.ts`).
