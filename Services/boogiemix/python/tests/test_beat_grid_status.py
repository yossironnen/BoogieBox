"""Why a deep analysis has no beat grid: boogiemix_demucs_worker.detect_beat_grid's status.

Run with the BoogieMix Python: python -m unittest tests.test_beat_grid_status
"""
import json
import os
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import boogiemix_demucs_worker as worker  # noqa: E402

GRID = {"beats": [0.5, 1.0, 1.5, 2.0], "bpm_neural": 120.0, "downbeats": [0.5], "downbeats_real": True}
NO_FFMPEG = ('[beatgrid] beat grid detection failed: "All attempts to load audio file \'x.flac\' failed. '
             'Try installing ffmpeg (or avconv on Ubuntu Linux)."')


class Outcome(unittest.TestCase):
    def test_a_grid_is_ok(self):
        self.assertEqual(worker.beat_grid_outcome(0, json.dumps(GRID), ""), (GRID, "ok", ""))

    def test_a_missing_ffmpeg_is_named(self):
        grid, status, detail = worker.beat_grid_outcome(0, "null", "[beatgrid] downbeat tracking failed: x\n" + NO_FFMPEG)
        self.assertEqual((grid, status), (None, "ffmpeg_missing"))
        self.assertIn("installing ffmpeg", detail)

    def test_a_madmom_error_is_a_failure(self):
        err = "UserWarning: pkg_resources\n[beatgrid] beat grid detection failed: boom"
        self.assertEqual(worker.beat_grid_outcome(0, "null", err),
                         (None, "failed", "[beatgrid] beat grid detection failed: boom"))

    def test_a_track_without_a_beat_is_not_a_problem(self):
        self.assertEqual(worker.beat_grid_outcome(0, "null", ""), (None, "no_beats", ""))
        # The downbeat tracker gave up but the beat tracker ran and found too few beats.
        self.assertEqual(worker.beat_grid_outcome(0, "null", "[beatgrid] downbeat tracking failed: short")[1],
                         "no_beats")

    def test_timeouts_crashes_and_garbage(self):
        self.assertEqual(worker.beat_grid_outcome(None, "", "timed out after 900s")[1], "timeout")
        self.assertEqual(worker.beat_grid_outcome(3221225477, "", "")[1], "failed")
        self.assertEqual(worker.beat_grid_outcome(0, "{not json", "")[1], "failed")


class Detect(unittest.TestCase):
    def test_off_and_madmom_missing(self):
        self.assertEqual(worker.detect_beat_grid("a.flac", use_madmom=False)[1], "off")
        with mock.patch.object(worker, "MADMOM_AVAILABLE", False):
            self.assertEqual(worker.detect_beat_grid("a.flac")[1], "madmom_missing")

    def test_without_ffmpeg_madmom_is_not_run(self):
        with mock.patch.object(worker, "MADMOM_AVAILABLE", True), \
                mock.patch.object(worker.shutil, "which", return_value=None), \
                mock.patch.object(worker, "run_cmd") as run:
            grid, status, detail = worker.detect_beat_grid("a.flac", duration_sec=200)
        self.assertEqual((grid, status), (None, "ffmpeg_missing"))
        self.assertIn("ffmpeg", detail)
        run.assert_not_called()

    def test_the_runner_result_comes_back_with_its_status(self):
        with mock.patch.object(worker, "MADMOM_AVAILABLE", True), \
                mock.patch.object(worker.shutil, "which", return_value="C:/ffmpeg/ffmpeg.exe"), \
                mock.patch.object(worker, "run_cmd", return_value=(0, json.dumps(GRID), "")):
            self.assertEqual(worker.detect_beat_grid("a.flac", duration_sec=200), (GRID, "ok", ""))
        # A crash is retried; the last attempt's outcome is reported.
        with mock.patch.object(worker, "MADMOM_AVAILABLE", True), \
                mock.patch.object(worker.shutil, "which", return_value="C:/ffmpeg/ffmpeg.exe"), \
                mock.patch.object(worker, "run_cmd", return_value=(3221225477, "", "crash")) as run:
            self.assertEqual(worker.detect_beat_grid("a.flac", duration_sec=200)[1], "failed")
        self.assertEqual(run.call_count, worker.BEAT_GRID_ATTEMPTS)


if __name__ == "__main__":
    unittest.main()
