# ADR-0016: Metadata provider order (system default, admin override)

## Status
Accepted (owner, 2026-12-08)

## Context
BoogieBox fills missing album covers, album details (release type, label, styles) and artist photos from online
providers. Some need no key (MusicBrainz, Cover Art Archive, Deezer, TheAudioDB); others need one the admin
sets up (Discogs, Spotify). Until now each chain was hard-coded, and several gave nothing without a key: album
covers fell back to Discogs only, album details skipped entirely with no Discogs or Spotify key.

Measurements on the keyless test library (`wip/keyless-metadata-first-plan.md`, phase 0) showed the providers
are not equally good at every field: Deezer is useful for covers but labels most singles and compilations
"album" and reports distributors rather than original labels; MusicBrainz covers 73 % of albums with curated
release types. No single "keyless first" or "keyed first" rule is right for every field, and admins know
their own library and which sources they trust.

## Decision Drivers
- A clean install with no keys must still get covers and album details.
- When a better source is configured, it should be used where it is better.
- Admins should be able to choose, without the default becoming their job.
- Unconfigured providers must never cause failed calls or silent gaps.

## Options Considered

### Option 1: keyless first, keyed providers as fallback only
Pros:
- Simple; same behaviour with or without keys.

Cons:
- A configured Discogs never wins a field where it is more accurate.

### Option 2: per-field order by measured quality, fixed in code
Pros:
- Best default; keyed sources lead only where they measure better.

Cons:
- Admins cannot change it when their library behaves differently.

### Option 3: Option 2 as the default, plus an admin override per data type
Pros:
- Good default with no setup; full control when wanted.
- Unconfigured providers can be placed ahead of time and start working once a key is added.

Cons:
- More UI and settings to maintain; the custom order must survive new providers added in later releases.

## Decision
We will use Option 3. Each data type (album covers, album details, artist photos) has a built-in order chosen
per field by measured quality. Settings › Integrations has an "Automatic / Custom" choice; Custom lets an
admin reorder providers per data type. Providers that need a key can be ordered while unconfigured; they are
shown as "not configured" and skipped until they are. Keyless providers also follow the existing keyless
switch (`radioKeylessProviders`). Local sources (folder images, embedded art, tags) always come first and are
not part of the order. A value already set by a provider is never replaced by another provider automatically.

## Rationale
It keeps the zero-setup default strong, lets keyed sources win where the data shows they are better, and gives
admins control without making them configure anything.

## Consequences
- Every provider chain reads its order from one resolver (`provider_order.rs`); no chain hard-codes order.
- Automatic mode can improve between releases (new defaults apply); custom orders are kept, with new providers
  appended at the end.
- Settings needs the provider-order section, with copy approved by the owner.
- Follow-up: per-field quality comparisons (release type, label, styles) on a database with Discogs set.

## Related
- `wip/keyless-metadata-first-plan.md` (decisions D1 revised, D6; phases 1, 2, 5)
- `wip/keyless-phase0/` (measurements)
