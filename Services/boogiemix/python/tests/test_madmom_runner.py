"""madmom_runner decodes once and prints the key, then the beat grid, one JSON line each.

Run with the BoogieMix Python: python -m unittest tests.test_madmom_runner
"""
import contextlib
import io
import json
import os
import sys
import unittest
from unittest import mock

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import beatgrid_runner  # noqa: E402
import key_runner  # noqa: E402
import madmom_runner  # noqa: E402

KEY = {"key": "A", "mode": "minor", "confidence": 0.7, "camelot": "8A", "method": "cnn"}
GRID = {"beats": [0.5, 1.0, 1.5, 2.0], "downbeats": [0.5], "downbeats_real": True}


def run(argv, decode=None):
    """(exit code, printed lines, stderr) of madmom_runner.main with madmom's work replaced."""
    out, err = io.StringIO(), io.StringIO()
    signal = np.zeros(44100 * 30, dtype=np.int16)
    with mock.patch.object(madmom_runner, "decode", decode or mock.Mock(return_value=signal)), \
            mock.patch.object(beatgrid_runner, "_apply_compat_shims"), \
            mock.patch.object(key_runner, "detect", return_value=KEY) as key, \
            mock.patch.object(beatgrid_runner, "detect", return_value=GRID) as beat, \
            contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = madmom_runner.main(argv)
    lines = [json.loads(line) for line in out.getvalue().splitlines()]
    return code, lines, err.getvalue(), key, beat


class Runner(unittest.TestCase):
    def test_key_first_then_beat_grid_from_one_decode(self):
        decode = mock.Mock(return_value=np.zeros(44100 * 30, dtype=np.int16))
        code, lines, _, key, beat = run(["a.flac", "--beat", "--key", "--key-sec", "10", "--beat-sec", "20"], decode)
        self.assertEqual(code, 0)
        self.assertEqual(lines, [{"key": KEY}, {"beat_grid": GRID}])
        decode.assert_called_once_with("a.flac", None)
        # Each part reads only its opening seconds.
        self.assertEqual(len(key.call_args[0][0]), 44100 * 10)
        self.assertEqual(len(beat.call_args[0][0]), 44100 * 20)

    def test_only_the_parts_asked_for(self):
        _, lines, _, key, _ = run(["a.flac", "--beat", "--decode-sec", "1200"])
        self.assertEqual(lines, [{"beat_grid": GRID}])
        key.assert_not_called()
        self.assertEqual(run(["a.flac"])[0], 2)

    def test_a_failed_decode_reports_both_parts_empty(self):
        decode = mock.Mock(side_effect=RuntimeError("Try installing ffmpeg"))
        code, lines, err, _, _ = run(["a.flac", "--key", "--beat"], decode)
        self.assertEqual(code, 0)
        self.assertEqual(lines, [{"key": None}, {"beat_grid": None}])
        self.assertIn("[beatgrid] beat grid detection failed: Try installing ffmpeg", err)
        self.assertIn("[keycnn]", err)

    def test_head_keeps_short_signals_whole(self):
        signal = np.arange(44100 * 3)
        self.assertIs(madmom_runner.head(signal, None), signal)
        self.assertIs(madmom_runner.head(signal, 5), signal)
        self.assertEqual(len(madmom_runner.head(signal, 2)), 44100 * 2)


if __name__ == "__main__":
    unittest.main()
