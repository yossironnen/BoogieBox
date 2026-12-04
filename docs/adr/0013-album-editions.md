# ADR-0013: Album editions — one album row per edition, grouped by release group

## Status
Accepted (2026-12-04; decisions E1-E8 as recommended). Plan: `wip/album-editions-plan.md`. Builds on ADR-0012 (multi-artist credits).
Amended by ADR-0014 (Accepted, 2026-12-04): the tag split (E1, E4, E5) is deferred to phase D4; D1 merges
spelling variants and finds duplicate copies instead.

## Context
Albums are one row per (title, album artist). Different releases with the same title merge into one album (two
track 1s, one cover, both versions played back to back), while differently titled editions ("… (2010 Deluxe)")
are unrelated albums. Ratings, stars, favourites, saved EQ, styles and Subsonic ids are keyed by album id, so any
change to album identity must keep them. Tracked migrations run once and are append-only (ADR-0004).

## Decision Drivers
- Never lose user data attached to an album
- Split only when the tags say two releases differ (no guessing)
- Keep existing album ids where possible (apps cache them)
- Group editions for browsing without hiding any

## Options Considered

### Keep (title, album artist) and only add an "other versions" link
Pros:
- No identity change, no migration risk

Cons:
- Merged editions stay merged (the main complaint)

### One row per edition, keyed by (title, album artist, edition key), grouped by release group
Pros:
- Fixes both problems; edition key comes from tags only (MusicBrainz release id, version tag)
- The first edition a scan meets keeps the old row and id; later editions get a copy of its user data

Cons:
- Album identity changes at scan time; needs a report-only pass first and careful tests

### Split by folder, year or format heuristics
Pros:
- Also splits untagged duplicates

Cons:
- False splits (multi-disc folders, inconsistent year tags); hard to undo

## Decision
We will make an album row one edition, keyed by (title, album artist, edition key) where the edition key is the
MusicBrainz release id, else an explicit version tag, else empty; group editions by release group id, else by
album artist and title with a fixed list of edition words removed; store the original year; and run a
report-only pass before the scanner changes anything. Locked albums are not split.

## Rationale
Tags are the only reliable signal; claiming the existing row keeps ids and user data; grouping keeps browsing
tidy while every edition stays reachable.

## Consequences
- New tracked migration (columns only, no split); scanner change behind the D0 report
- Subsonic apps see each edition as an album with `version` and `originalReleaseDate`
- Untagged duplicate copies stay merged; a library-health report (F09) can list them later
- Follow-up: UI copy approval (plan §11), decisions E1–E8

## Related
- ADR-0004 append-only tracked migrations
- ADR-0012 multi-artist credits
- `wip/album-editions-plan.md`, `wip/mockups/album-editions-mockup.html`
