"""Neural key recognition (madmom's CNN key model), isolated in its own process.

Same reason as beatgrid_runner.py: madmom and librosa each load an OpenMP/BLAS runtime, and two of those in one
address space crash Python on Windows. Reads an audio path from argv and writes the key to stdout as JSON, or `null`
when madmom can't run or fails; diagnostics go to stderr.

Measured against the key tags on 84 files of a real library: 54 % the same key and 64 % the same, relative or a
fifth apart, where the worker's Krumhansl-Schmuckler key managed 31 % and 38 % (chance: 4 % and 17 %).
"""
import json
import os
import sys

os.environ.setdefault("KMP_DUPLICATE_LIB_OK", "TRUE")
os.environ.setdefault("OMP_NUM_THREADS", "1")
os.environ.setdefault("MKL_NUM_THREADS", "1")
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

# madmom's KEY_LABELS order: 12 major keys from A, then 12 minor keys from A.
_ROOTS = ['A', 'A#', 'B', 'C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#']
_CAMELOT_MAJOR = {
    'C': '8B', 'G': '9B', 'D': '10B', 'A': '11B', 'E': '12B', 'B': '1B',
    'F#': '2B', 'C#': '3B', 'G#': '4B', 'D#': '5B', 'A#': '6B', 'F': '7B',
}
_CAMELOT_MINOR = {
    'A': '8A', 'E': '9A', 'B': '10A', 'F#': '11A', 'C#': '12A', 'G#': '1A',
    'D#': '2A', 'A#': '3A', 'F': '4A', 'C': '5A', 'G': '6A', 'D': '7A',
}


def key_from_probabilities(probabilities):
    """The key dict for madmom's 24 class probabilities (KEY_LABELS order); confidence is the top probability."""
    probs = [float(p) for p in probabilities]
    if len(probs) != 24:
        return None
    best = max(range(24), key=probs.__getitem__)
    root, minor = _ROOTS[best % 12], best >= 12
    return {
        'key': root,
        'mode': 'minor' if minor else 'major',
        'confidence': round(probs[best], 3),
        'camelot': (_CAMELOT_MINOR if minor else _CAMELOT_MAJOR)[root],
        'method': 'cnn',
    }


def detect(file_path):
    try:
        from beatgrid_runner import _apply_compat_shims
        _apply_compat_shims()
        from madmom.features.key import CNNKeyRecognitionProcessor
        prediction = CNNKeyRecognitionProcessor()(file_path)
        return key_from_probabilities(prediction[0])
    except Exception as exc:
        print(f"[keycnn] key recognition failed: {exc}", file=sys.stderr)
        return None


def main():
    if len(sys.argv) < 2:
        print("usage: key_runner.py <audio-file>", file=sys.stderr)
        return 2
    json.dump(detect(sys.argv[1]), sys.stdout)
    sys.stdout.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
