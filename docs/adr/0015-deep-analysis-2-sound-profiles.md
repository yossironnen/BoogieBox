# ADR-0015: Deep Analysis 2.0 — PANNs sound profiles

## Status
Accepted (2026-12-05, user: "approve S1-S10 and the copy as proposed")

## Context
"Sounds like" suggestions and BoogieMix's sound-flow ordering need a profile of how a track sounds. The existing
deep-analysis profile (`neuralEmbedding.embedding_16d`) is the loudness of the 16 lowest mel bands only, because
`mel_pca_v1.npy` never shipped. A quality check on the production copy found it barely better than random beyond
"electronic vs guitar music". A 2,000-track evaluation compared five profiles (today's, full mel 256, CLAP music,
AST AudioSet, PANNs CNN14). Evidence: `wip/sonic-similarity-check-2026-12-05.md`; plan: `wip/deep-analysis-2-plan.md`.

## Decision Drivers
- Similarity quality on the owner's library (genre family, artist, sub-genre agreement).
- CPU speed (the production server analysed without a GPU) and install size.
- Runs on the PyTorch the BoogieMix worker already installs; works on Windows and Linux.
- Licence allows distribution and attribution is simple.

## Options Considered

### PANNs CNN14 (AudioSet)
Pros:
- Near-best quality (metal 91 %, rock 45 %, electronic sub-genre 48 %, same artist 4.0 %).
- 0.2 s per track on CPU, 0.01 s on GPU; one 327 MB file; plain PyTorch.
- Weights CC BY 4.0, code MIT.

Cons:
- General audio model, weaker inside one electronic sub-genre.
- Its pip package is unusable on Windows; the network definition must be vendored.

### AST AudioSet
Pros:
- Slightly better on rock and same artist.

Cons:
- 4–5× slower on CPU; needs `transformers`.

### CLAP music / full mel 256
Cons:
- CLAP: weaker than PANNs/AST here, 1.5 GB. Mel 256: small gain over today.

## Decision
We will add sound profiles from PANNs CNN14 as "Deep Analysis 2.0", per plan S1–S10:
- S1 PANNs CNN14. S2 store a 256-number fixed random projection as float16 (+ model id/version), not the full 2048.
- S3 own lane and table (`track_sound_profiles`), independent of deep-analysis jobs, profiling every track.
- S4 the model is downloaded by BoogieMix setup after installation (sha256-pinned, resumable, mirror fallback),
  never bundled in the installer; existing installs get a Download action; Linux via `install.sh --with-boogiemix`.
- S5 torchaudio mel front end if it matches `torchlibrosa` within tolerance, else the `torchlibrosa` wheel.
- S6 AudioSet tags only after a trial (phase 5). S7 entry points: track menu, mobile Track Actions, Now Playing,
  Subsonic Instant Mix. S8 Subsonic `getSimilarSongs` uses sound profiles when the seed has one, else Artist Radio;
  an OpenSubsonic extension only after its spec is verified. S9 "Deep Analysis 2.0" names the Settings card / setup.
  S10 CUDA when the setup installed CUDA PyTorch, else CPU.
- Plan §8 UI copy approved (ADR-0006).

## Rationale
PANNs gives most of the best candidate's quality at a fraction of its CPU cost and install weight, on the existing
PyTorch. The fixed projection keeps storage at ~30 MB for 60k tracks with no measurable loss and no per-library
fitting. A separate lane avoids re-running Demucs/HPSS on 40k already-analysed tracks.

## Consequences
- Positive: real "sounds like" lists and radio; BoogieMix neighbours can match by sound as well as tempo/key.
- Trade-off: hours of background decoding over a NAS for large libraries; 327 MB model download.
- Follow-up: CC BY attribution in THIRD_PARTY_NOTICES (both build scripts) and About; BoogieMix change ships only if
  the before/after evaluation shows better sound flow without BPM/key regressions.

## Related
- ADR-0006 (UI copy approval)
- `wip/deep-analysis-2-plan.md`, `wip/sonic-similarity-check-2026-12-05.md`
