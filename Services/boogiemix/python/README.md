# BoogieMix Deep Analysis Worker (Windows)

## Requirements
- Python 3.10+ (`python --version`)
- FFmpeg on PATH (`ffmpeg -version`)
- PowerShell

Python packages are installed from `requirements.txt` with shared bounds in
`constraints.txt`. Update both files together and verify on the supported
Python lines before rebuilding installer assets.

## Automatic setup
Tries CUDA PyTorch when `nvidia-smi` is available, falls back to CPU PyTorch, and downloads the default Demucs model into the app-local cache.

```powershell
cd Services\boogiemix\python
.\bootstrap_env.ps1 -Auto -PrimeDemucsModel
```

## CPU setup
```powershell
cd Services\boogiemix\python
.\bootstrap_env.ps1 -CpuOnly
```

## GPU setup (CUDA)
```powershell
cd Services\boogiemix\python
.\bootstrap_env.ps1 -Cuda -PrimeDemucsModel
```

## Runtime checks
Server startup probes:
- python availability
- ffmpeg availability
- demucs callable
- torch import
- CUDA GPU availability
The installer uses automatic setup when the optional BoogieMix feature is selected.

If unavailable, BoogieMix falls back to standard analysis automatically.

## Notes
- This worker is analysis-only (no playback path use).
- Deep analysis runs in background jobs and cached DB rows.
- Demucs model weights are cached under `model-cache\torch` beside this script so service accounts can reuse the installer download.
- Temporary demucs outputs are cleaned unless `boogiemixDeepAnalysisCleanupTemp=false`.

## Worker output (schema v2)
The worker prints a single JSON object on stdout for the Rust deep-analysis worker. Fields:

- `analysis_schema_version` — always `2`.
- `stem_feature_json` — 1 Hz envelopes for `vocals`, `drums`, `bass`, `other`, plus a `summary` block (densities, instrumentalRatio, hasLongIntro/Outro).
- `vocal_windows_json`, `drum_windows_json`, `bass_windows_json` — windows where each stem is meaningfully present (`start`, `end`, `strength`, `average`).
- `section_json` — heuristic section guesses (`intro`, `verse`, `chorus`, `breakdown`, `build`, `drop`, `outro`, `unknown`) with `vocalDensity`, `drumDensity`, `energy`, `confidence`.
- `phrase_boundaries_json` — list of 16-beat phrase starts in seconds, derived from drum-onset autocorrelation.
- `transition_windows_json` — `intro`, `outro`, and instrumental safe-windows with `vocalRisk`, `drumContinuity`, `bassRisk`, `recommendedMinCrossfade`, `recommendedMaxCrossfade`.
- `intro_outro_refined_json`, `transition_hints_json` — convenience summaries.
- `confidence` — overall analysis confidence (low when Demucs fell back to synthetic).
- `energy_score_refined`, `bpm_refined`.

The worker enforces hard caps: max 128 windows per category, 64 sections, 256 phrase boundaries, ~60 KB total JSON. The Rust side rejects rows larger than 64 KB.

## Deep Analysis 2.0 sound profiles
`sound_profile_worker.py` gives each track a 256-number sound profile (style, instruments, vocals, production) for
"sounds like" and BoogieMix ordering. Plan: `wip/deep-analysis-2-plan.md`; decision: `docs/adr/0015-deep-analysis-2-sound-profiles.md`.

- Model: PANNs CNN14 (`Cnn14_mAP=0.431.pth`, 327 MB, CC BY 4.0, Zenodo record 3987831). Never shipped in a release:
  `sound_model.py --dest <dir>` downloads it (resumable, SHA-256 checked). Setup runs it as step 8 of 9; Settings ›
  Deep Analysis 2.0 › Download runs it on its own. It lands in `%PROGRAMDATA%\BoogieBox\model-cache\panns` (Windows)
  or `$TORCH_HOME/panns` (Linux install).
- `panns_cnn14.py` is the network (MIT, Qiuqiang Kong) with a plain-PyTorch front end built from the checkpoint's own
  tensors: no torchlibrosa, torchaudio, librosa or scipy.
- Per track: three 10 s clips at 25/50/75 % (32 kHz mono via FFmpeg), the 2048-number embedding averaged over the
  clips, times `profile_projection_v1.npy` (fixed, SHA-256 pinned), stored as 256 float16 numbers (512 bytes).
- Protocol: JSON lines in (`{id, path, duration}`), one ready line then one line per track out
  (`{id, profile}` base64 or `{id, error}`); see the module docstring.
- Tests: `python -m unittest discover -s tests` from this folder with the BoogieMix Python.
