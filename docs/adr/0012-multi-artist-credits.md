# ADR-0012: Multiple artists and contributor credits as link tables

## Status
Accepted (user, 2026-12-03). Implementation not started.

## Context
Each track and album links to exactly one artist (`tracks.artist_id`, `albums.artist_id`). A credit such as
"Calvin Harris feat. Rihanna" becomes its own artist row, with its own provider lookups, photo and ratings, and the
featured artist is not reachable. Composers and other roles are text only. Navidrome, Roon and Jellyfin link every
credited artist. Plan: `wip/multi-artist-credits-plan.md`.

## Decision Drivers
- Keep every existing query, rating, favourite, playlist and BoogieMix path working.
- Append-only tracked migrations (ADR-0004).
- Never lose user data attached to today's combined artist rows.
- Avoid over-splitting band names ("Simon & Garfunkel", "AC/DC").

## Options Considered

### Option 1: replace `artist_id` with a link table
Pros:
- One source of truth.

Cons:
- Touches every artist query (40+ files) at once; high regression risk.

### Option 2: link tables beside the kept `artist_id`
Pros:
- `artist_id` stays as the first main artist, so existing reads are unchanged; new features read the links.
- Can ship in phases.

Cons:
- Two places to keep consistent (scanner and merge/unmerge write both).

## Decision
We will add `track_artists` (track, artist, role, sub-role, position, credited name, source) and `album_artists`
beside the existing columns, filled by a pure scanner module from artist-list tags, MusicBrainz ids, role tags, then
configurable name splitting. A later phase (A2) adds provider credits: MusicBrainz exact recording lookups (on by default) and
matched MusicBrainz/Discogs credits (off by default, may only split names already in the tag); files always win. Album grouping by (title, album artist) is unchanged; editions are a later decision.
Defaults D1–D7 as recorded in `docs/memory/DECISIONS.md` (2026-12-03).

## Rationale
Option 2 gives multi-artist reads without rewriting every artist query, and each phase can ship alone.

## Consequences
- Featured, composer and remixer credits become real, clickable artists in UI, search, smart playlists and Subsonic.
- Combined artist rows without user data are removed; ones with user data wait for an admin decision.
- Merge/unmerge must also move link rows (`artist_merge_moves` gains credit entity types).
- Follow-up: album editions (F10), classical browse (F26).

## Related
- ADR-0004 append-only tracked migrations
- `wip/competitive-gap-analysis-0.9.147-2026-12-03.md` item #1
