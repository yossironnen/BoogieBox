# ADR-0014: Album identity — merge spelling variants, find duplicate copies

## Status
Accepted (2026-12-04; decisions E9–E15 as recommended). Amends ADR-0013: its tag-based split (E1, E4, E5) is deferred to phase
D4; its grouping, original year, primary edition and Subsonic decisions stand. Plan: `wip/album-editions-plan.md`.

## Context
A report-only pass (ADR-0013, D0) over the production library (59,771 tracks, 8,398 albums) found no album the tag
split would change: 2 % of tracks carry a MusicBrainz release id and none a version tag. What it did find is one
release spread over several album rows because its tags spell the album artist or title differently ("A & B" /
"A, B" / "A + B", "Vol 5" / "Vol. 5"), and albums holding the same tracks twice as FLAC and MP3. Albums are keyed
by `LOWER(TRIM(title))` + `LOWER(TRIM(album_artist))`, shared across libraries; ratings, stars, favourites, saved
EQ, styles and Subsonic ids are keyed by album id.

## Decision Drivers
- Fix what the owner's library actually has
- Never lose user data attached to an album
- Keep cached album ids working (Subsonic apps, links)
- Never touch files; no audio fingerprinting

## Options Considered

### Keep the tag split as phase D1 (ADR-0013)
Pros:
- Already planned and accepted
Cons:
- Changes nothing in the production library; leaves the spelling and copy problems

### Group spelling variants as "versions" without merging
Pros:
- No album identity change
Cons:
- Wrong for a release split inside one folder (half the album in each card); copies stay doubled

### Merge rows whose normalised album artist and title match; detect copies inside an album
Pros:
- One album per release; copies found by disc, track number, title and duration
- Merged-away ids kept as aliases
Cons:
- Album identity changes at scan time; needs a report first and merge tests per data type
- Merging FLAC and MP3 folders doubles tracks until the album page collapses copies

## Decision
We will key albums by a normalised match key (album artist with compilation spellings collapsed, and title; case,
punctuation and separators ignored; edition words kept). Each scan merges rows sharing a key into the row with the
most tracks. The survivor gets the higher rating per user, the union of stars and favourites, and its own EQ,
styles, About and art with gaps filled from the merged rows. Merged-away ids become aliases that every id lookup
resolves. Locked albums never merge. Within an album, tracks with the same disc, track number, normalised title
and a duration within 2 s are duplicate copies; the album page shows the preferred copy (lossless first). A
report-only pass lists merges and copies before the scanner changes anything, and the merge ships only with the
copy collapse.

## Rationale
The production report shows spelling variants and format copies, not tagged editions. Merging fixes the split
release; the copy rule handles both same-folder and merged copies; aliases keep apps working.

## Consequences
- New tracked migration (match key, edition columns, `album_aliases`); no merge in the migration
- Every album-by-id lookup (web, Subsonic, DLNA) gains an alias fallback
- ADR-0013's tag split waits for a library that needs it (D4); D0 columns keep collecting the tags
- New UI copy needs approval (plan §11)

## Related
- ADR-0004 append-only tracked migrations
- ADR-0006 UI copy approval
- ADR-0012 multi-artist credits
- ADR-0013 album editions (amended)
- `wip/album-editions-plan.md`
