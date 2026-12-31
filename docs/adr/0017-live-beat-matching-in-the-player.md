# ADR-0017: Live beat matching is done in the player, lined up by the sound itself

## Status
Accepted (2026-12-30, after the listening check)

## Context
With Crossfade on, two songs of similar tempo should blend on the beat. The start time of an `<audio>` element isn't
exact, and its position clock is wrong by 25-150 ms depending on browser, stream type and seeks (measured 2026-12-30,
`wip/live-beat-matching-plan.md` §0). A blend that is 30 ms off sounds worse than a plain crossfade.

## Decision Drivers
- 15 ms or better in Edge and Firefox, also in a hidden tab
- Seek, skip, EQ, levelling and lyrics keep working
- A plain crossfade whenever it can't be sure

## Options Considered

### Option A: two live players, lined up by their position clocks
Pros:
- Simple

Cons:
- Misses by a constant that differs per browser, stream type and whether the song was skipped into

### Option B: two live players, lined up by the sound they make
The server sends a few seconds of each song as a reference; the player finds them in what each player outputs.

Pros:
- 40 of 40 test runs within 10 ms, most within 2 ms; real songs within 7 ms and no drift
- No constants per browser or format; the lock check measures what is heard

Cons:
- One small request per song and some correlation work in the browser

### Option C: the server renders the blend as a clip
Pros:
- BoogieMix accuracy

Cons:
- Two more joins to hide, an FFmpeg run per song, skipping gets complicated

## Decision
Option B. The pitch follows the speed (`preservesPitch = false`), at most 3 % or half a semitone, because Edge's
pitch-keeping stretch moves single beats by about 10 ms. Waiting is timed in a worker, not in the page.

## Rationale
It is the only live option that met the target in both browsers without per-browser corrections.

## Consequences
- The next song needs about 4 s of silent playing before the blend, so an entry is never in its first 4 s
- What error is left comes from the beat grids (up to about 20 ms), not from the player
- The player listens through a `ScriptProcessorNode`: worklets don't exist on plain-HTTP pages, which is how BoogieBox
  is reached on the LAN. Its buffers can get lost, so a clock is recorded beside the songs
- Muted or at volume 0 there is nothing to hear, so the plain crossfade is used

## Desktop Hi-Res engine (2026-12-31)
The engine needs no lining up: it decodes both songs itself, and its seeks land on the sample FFmpeg (and so the beat
grid) has at that time. The page sends the server's plan (`setBlend`); the engine bends both songs with a sinc
varispeed, so pitch follows speed there too and no time-stretching library is needed. Real songs: beats within 0.03 ms.
Pure mode and exclusive-mode rate changes get no blend.

## Related
- `desktop/src-tauri/crates/boogiebox-audio/src/blend.rs`
- `wip/live-beat-matching-plan.md`
- `server-rs/crates/boogiebox-server/src/live_blend.rs`
