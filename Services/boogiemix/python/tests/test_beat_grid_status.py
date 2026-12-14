"""Why a deep analysis has no beat grid: the beat status boogiemix_demucs_worker.run_madmom and
MadmomPlan report, and how the beat grid and key runs are planned.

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


KEY = {"key": "A", "mode": "minor", "confidence": 0.7, "camelot": "8A", "method": "cnn"}
CRASH = 3221225477


def lines(*items):
    return "".join(json.dumps(item) + "\n" for item in items)


class Unavailable(unittest.TestCase):
    def test_off_and_madmom_missing(self):
        self.assertEqual(worker.madmom_unavailable(False), ("off", ""))
        with mock.patch.object(worker, "MADMOM_AVAILABLE", False):
            self.assertEqual(worker.madmom_unavailable()[0], "madmom_missing")
        with mock.patch.object(worker, "MADMOM_AVAILABLE", True), \
                mock.patch.object(worker.shutil, "which", return_value="C:/ffmpeg/ffmpeg.exe"):
            self.assertIsNone(worker.madmom_unavailable())

    def test_without_ffmpeg_madmom_is_not_run(self):
        with mock.patch.object(worker, "MADMOM_AVAILABLE", True), \
                mock.patch.object(worker.shutil, "which", return_value=None), \
                mock.patch.object(worker, "run_cmd") as run:
            key, (grid, status, detail) = worker.MadmomPlan("a.flac", 200, lanes=3).start().finish()
        self.assertEqual((key, grid, status), (None, None, "ffmpeg_missing"))
        self.assertIn("ffmpeg", detail)
        run.assert_not_called()


class RunMadmom(unittest.TestCase):
    def test_the_key_and_grid_come_from_one_run(self):
        with mock.patch.object(worker, "run_cmd", return_value=(0, lines({"key": KEY}, {"beat_grid": GRID}), "")) as run:
            self.assertEqual(worker.run_madmom("a.flac", 200), {"key": KEY, "beat": (GRID, "ok", "")})
        self.assertEqual(run.call_count, 1)
        cmd = run.call_args[0][0]
        self.assertTrue(cmd[1].endswith("madmom_runner.py"))
        self.assertIn("--key", cmd)
        self.assertIn("--beat", cmd)
        self.assertNotIn("--decode-sec", cmd)

    def test_a_crash_reruns_only_what_is_missing(self):
        runs = mock.Mock(side_effect=[(CRASH, lines({"key": KEY}), "crash"), (0, lines({"beat_grid": GRID}), "")])
        with mock.patch.object(worker, "run_cmd", runs):
            self.assertEqual(worker.run_madmom("a.flac", 200), {"key": KEY, "beat": (GRID, "ok", "")})
        second = runs.call_args_list[1][0][0]
        self.assertNotIn("--key", second)
        self.assertIn("--beat", second)

    def test_a_crash_every_time_is_reported_after_the_last_attempt(self):
        with mock.patch.object(worker, "run_cmd", return_value=(CRASH, "", "crash")) as run:
            result = worker.run_madmom("a.flac", 200)
        self.assertEqual(run.call_count, worker.MADMOM_ATTEMPTS)
        self.assertIsNone(result["key"])
        self.assertEqual(result["beat"][1], "failed")

    def test_a_timeout_is_not_retried(self):
        with mock.patch.object(worker, "run_cmd", return_value=(None, "", "timed out after 1200s")) as run:
            result = worker.run_madmom("a.flac", 200)
        self.assertEqual(run.call_count, 1)
        self.assertEqual(result["beat"][1], "timeout")

    def test_empty_results_keep_their_reason(self):
        out = lines({"key": None}, {"beat_grid": None})
        with mock.patch.object(worker, "run_cmd", return_value=(0, out, NO_FFMPEG)):
            result = worker.run_madmom("a.flac", 200)
        self.assertIsNone(result["key"])
        self.assertEqual(result["beat"][:2], (None, "ffmpeg_missing"))
        with mock.patch.object(worker, "run_cmd", return_value=(0, out, "")):
            self.assertEqual(worker.run_madmom("a.flac", 200)["beat"], (None, "no_beats", ""))

    def test_only_the_parts_asked_for_come_back(self):
        with mock.patch.object(worker, "run_cmd", return_value=(0, lines({"beat_grid": GRID}), "")) as run:
            self.assertEqual(worker.run_madmom("a.flac", 200, key=False), {"beat": (GRID, "ok", "")})
        self.assertNotIn("--key", run.call_args[0][0])
        # A key without a Camelot code is no key.
        with mock.patch.object(worker, "run_cmd", return_value=(0, lines({"key": {"key": "A"}}), "")):
            self.assertEqual(worker.run_madmom("a.flac", 200, beat=False), {"key": None})

    def test_long_tracks_decode_only_their_opening(self):
        def decode_sec(cmd):
            return float(cmd[cmd.index("--decode-sec") + 1]) if "--decode-sec" in cmd else None
        self.assertEqual(decode_sec(worker.madmom_command("a.flac", 3600)), worker.BEAT_GRID_MAX_SEC)
        self.assertEqual(decode_sec(worker.madmom_command("a.flac", 3600, beat=False)), worker.KEY_MAX_SEC)
        self.assertIsNone(decode_sec(worker.madmom_command("a.flac", 300)))
        self.assertIsNone(decode_sec(worker.madmom_command("a.flac", 0)))

    def test_runner_lines_are_parsed_and_noise_ignored(self):
        out = "warning\n" + lines({"key": KEY}) + "{broken\n[1, 2]\n" + lines({"beat_grid": None})
        self.assertEqual(worker.parse_madmom_lines(out), {"key": KEY, "beat_grid": None})
        self.assertEqual(worker.parse_madmom_lines(None), {})


def fake_run_madmom(file_path, duration_sec, key=True, beat=True):
    result = {}
    if key:
        result["key"] = KEY
    if beat:
        result["beat"] = (GRID, "ok", "")
    return result


class Lanes(unittest.TestCase):
    def test_spare_cpus_are_shared_between_running_analyses(self):
        cases = [((1, 2), 1), ((1, 3), 1), ((1, 4), 2), ((1, 5), 3), ((1, 32), 3), ((2, 6), 2), ((4, 8), 1),
                 ((0, 8), 3), ((1, 1), 1)]
        for (jobs, cpus), lanes in cases:
            self.assertEqual(worker.parallel_lanes(jobs, cpus), lanes, (jobs, cpus))

    def test_madmom_runs_beside_the_separation_when_it_can(self):
        with mock.patch.object(worker, "madmom_unavailable", return_value=None), \
                mock.patch.object(worker, "run_madmom", side_effect=fake_run_madmom) as run:
            plan = worker.MadmomPlan("a.flac", 200, lanes=3).start()
            self.assertEqual(plan.finish(), (KEY, (GRID, "ok", "")))
            self.assertEqual(sorted(c.args[2:] for c in run.call_args_list), [(False, True), (True, False)])
            run.reset_mock()
            self.assertEqual(worker.MadmomPlan("a.flac", 200, lanes=2).start().finish(), (KEY, (GRID, "ok", "")))
            self.assertEqual([c.args[2:] for c in run.call_args_list], [(True, True)])
            run.reset_mock()
            plan = worker.MadmomPlan("a.flac", 200, lanes=1).start()
            run.assert_not_called()  # one after another: nothing runs until finish()
            self.assertEqual(plan.finish(), (KEY, (GRID, "ok", "")))
            self.assertEqual(run.call_count, 1)

    def test_a_failed_background_run_does_not_stop_the_analysis(self):
        with mock.patch.object(worker, "madmom_unavailable", return_value=None), \
                mock.patch.object(worker, "run_madmom", side_effect=RuntimeError("boom")):
            key, beat = worker.MadmomPlan("a.flac", 200, lanes=2).start().finish()
        self.assertIsNone(key)
        self.assertEqual(beat[1], "failed")


if __name__ == "__main__":
    unittest.main()
