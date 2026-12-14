"""The beat grid and the key in one madmom process, from one decode of the track.

    python madmom_runner.py <audio-file> [--key] [--beat] [--decode-sec S] [--key-sec S] [--beat-sec S]

Prints one JSON line per part as soon as it is done, the key first (a few seconds), then the beat grid:
    {"key": {...} | null}
    {"beat_grid": {...} | null}
so a crash during the beat grid still leaves the key, and the worker re-runs only what is missing. Diagnostics go
to stderr with the [keycnn] / [beatgrid] prefixes of key_runner.py and beatgrid_runner.py, whose detection this
reuses.

Before 0.9.228 the key and the beat grid each had their own process, each importing madmom and decoding the file
(through ffmpeg, at 44.1 kHz mono) again. The decode is the same one both made, so for tracks up to `--key-sec` /
`--beat-sec` they get exactly the samples they got before. `--decode-sec` stops decoding early for long DJ mixes,
whose key and beat grid only read their opening minutes anyway.

Same process isolation as the runners it replaces: madmom must not share a process with librosa (two OpenMP/BLAS
runtimes crash Python on Windows), and BLAS stays single-threaded.
"""
import argparse
import json
import os
import sys

os.environ.setdefault("KMP_DUPLICATE_LIB_OK", "TRUE")
os.environ.setdefault("OMP_NUM_THREADS", "1")
os.environ.setdefault("MKL_NUM_THREADS", "1")
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLE_RATE = 44100


def emit(obj):
    sys.stdout.write(json.dumps(obj, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def head(signal, seconds):
    """The first `seconds` of a decoded signal (the whole signal when it is shorter or `seconds` is None)."""
    if seconds is None:
        return signal
    samples = int(seconds * SAMPLE_RATE)
    return signal if len(signal) <= samples else signal[:samples]


def decode(path, seconds):
    """The track at 44.1 kHz mono, as madmom's beat and key processors would decode it themselves."""
    from madmom.audio.signal import Signal
    return Signal(path, sample_rate=SAMPLE_RATE, num_channels=1, stop=seconds)


def parse_args(argv):
    parser = argparse.ArgumentParser(description="BoogieMix beat grid + key (madmom)")
    parser.add_argument("path")
    parser.add_argument("--key", action="store_true")
    parser.add_argument("--beat", action="store_true")
    parser.add_argument("--decode-sec", type=float, default=None)
    parser.add_argument("--key-sec", type=float, default=None)
    parser.add_argument("--beat-sec", type=float, default=None)
    return parser.parse_args(argv)


def run(args):
    sys.path.insert(0, HERE)
    import beatgrid_runner
    import key_runner

    try:
        beatgrid_runner._apply_compat_shims()
    except Exception as exc:  # noqa: BLE001 - reported as a failure, like the runners did
        print(f"[beatgrid] compat shims failed: {exc}", file=sys.stderr)
        signal = None
    else:
        try:
            signal = decode(args.path, args.decode_sec)
        except Exception as exc:  # noqa: BLE001 - madmom's message names a missing ffmpeg
            print(f"[keycnn] key recognition failed: {exc}", file=sys.stderr)
            print(f"[beatgrid] beat grid detection failed: {exc}", file=sys.stderr)
            signal = None
    if args.key:
        emit({"key": key_runner.detect(head(signal, args.key_sec)) if signal is not None else None})
    if args.beat:
        emit({"beat_grid": beatgrid_runner.detect(head(signal, args.beat_sec)) if signal is not None else None})


def main(argv=None):
    args = parse_args(argv)
    if not (args.key or args.beat):
        print("nothing to do: pass --key and/or --beat", file=sys.stderr)
        return 2
    run(args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
