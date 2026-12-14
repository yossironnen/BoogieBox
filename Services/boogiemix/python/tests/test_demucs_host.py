"""The resident Demucs host (demucs_host.py) and the worker's side of it (demucs_via_host).

Run with the BoogieMix Python: python -m unittest tests.test_demucs_host
"""
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import boogiemix_demucs_worker as worker  # noqa: E402
import demucs_host  # noqa: E402

REQUEST = {"input": "a.flac", "out": "o", "model": "mdx_extra_q", "device": "cuda"}


class FakeSeparate:
    """Stands in for demucs.separate: records command lines, loads a 'model' per call."""

    def __init__(self, fail=None):
        self.calls = []
        self.loads = 0
        self.fail = fail

    def get_model_from_args(self, args):
        self.loads += 1
        return object()

    def main(self, args):
        self.calls.append(args)
        if self.fail == "exit":
            print("error: no such file", file=sys.stderr)
            sys.exit(1)
        if self.fail == "raise":
            raise RuntimeError("CUDA out of memory")


class Host(unittest.TestCase):
    def test_requests_become_demucs_command_lines(self):
        self.assertEqual(demucs_host.demucs_args(REQUEST),
                         ["-n", "mdx_extra_q", "--device", "cuda", "--out", "o", "a.flac"])
        for bad in ({**REQUEST, "input": ""}, {**REQUEST, "out": 3}, {**REQUEST, "model": "x; rm"},
                    {**REQUEST, "device": "tpu"}, [REQUEST]):
            with self.assertRaises(ValueError):
                demucs_host.demucs_args(bad)

    def test_a_request_runs_demucs_and_reports_its_errors(self):
        separate = FakeSeparate()
        self.assertEqual(demucs_host.handle(separate, json.dumps(REQUEST)), {"ok": True})
        self.assertEqual(separate.calls[0][-1], "a.flac")
        with mock.patch.object(sys, "stderr", io.StringIO()):
            reply = demucs_host.handle(FakeSeparate(fail="exit"), json.dumps(REQUEST))
        self.assertEqual(reply["ok"], False)
        self.assertIn("no such file", reply["error"])
        reply = demucs_host.handle(FakeSeparate(fail="raise"), json.dumps(REQUEST))
        self.assertIn("CUDA out of memory", reply["error"])
        self.assertEqual(demucs_host.handle(separate, "{nope")["ok"], False)
        self.assertIn("bad request", demucs_host.handle(separate, json.dumps({"input": "a"}))["error"])

    def test_serve_answers_each_line_and_skips_blank_ones(self):
        separate = FakeSeparate()
        replies = io.StringIO()
        demucs_host.serve(separate, [json.dumps(REQUEST).encode() + b"\n", b"\n", json.dumps(REQUEST) + "\n"],
                          replies)
        self.assertEqual([json.loads(l) for l in replies.getvalue().splitlines()], [{"ok": True}, {"ok": True}])
        self.assertEqual(len(separate.calls), 2)

    def test_each_model_loads_once(self):
        separate = FakeSeparate()
        loaded = demucs_host.cache_models(separate)
        args = SimpleNamespace(name="mdx_extra_q", repo=None)
        first = separate.get_model_from_args(args)
        self.assertIs(separate.get_model_from_args(args), first)
        separate.get_model_from_args(SimpleNamespace(name="htdemucs", repo=None))
        self.assertEqual(separate.loads, 2)
        self.assertEqual(len(loaded), 2)

    def test_tail_keeps_the_end_and_writes_through(self):
        stream = io.StringIO()
        tail = demucs_host.Tail(stream, limit=5)
        tail.write("abc")
        tail.write("defgh")
        tail.flush()
        self.assertEqual(tail.text, "defgh")
        self.assertEqual(stream.getvalue(), "abcdefgh")
        self.assertFalse(tail.isatty())
        self.assertEqual(tail.getvalue(), "abcdefgh")  # anything else is the stream's

    def test_children_get_no_stdin(self):
        original = subprocess.Popen.__init__
        try:
            demucs_host.quiet_children()
            done = subprocess.run([sys.executable, "-c", "import sys; sys.stderr.write(repr(sys.stdin.read()))"],
                                  stderr=subprocess.PIPE, text=True, timeout=60)
        finally:
            subprocess.Popen.__init__ = original
        self.assertEqual(done.stderr, "''")


class Worker(unittest.TestCase):
    def test_a_separation_goes_to_the_host(self):
        host = {"in": io.StringIO('{"ok": true}\n'), "out": io.StringIO()}
        self.assertEqual(worker.demucs_via_host(host, "a.flac", "mdx_extra_q", "cuda", "o"), (True, ""))
        self.assertEqual(json.loads(host["out"].getvalue()), {"demucs_request": REQUEST})

    def test_host_failures_are_demucs_failures(self):
        def ask(reply):
            return worker.demucs_via_host({"in": io.StringIO(reply), "out": io.StringIO()}, "a", "m", "cuda", "o")
        self.assertEqual(ask('{"ok": false, "error": "boom"}\n'), (False, "boom"))
        self.assertIn("closed", ask("")[1])
        self.assertIn("bad reply", ask("garbage\n")[1])
        self.assertIn("bad reply", ask("[1]\n")[1])
        closed = io.StringIO()
        closed.close()
        self.assertIn("unreachable", worker.demucs_via_host({"in": io.StringIO(), "out": closed}, "a", "m", "cpu",
                                                            "o")[1])

    def test_run_demucs_uses_the_host_when_there_is_one(self):
        with tempfile.TemporaryDirectory() as temp_root, \
                mock.patch.object(worker, "_DEMUCS_HOST", {"in": None, "out": None}), \
                mock.patch.object(worker, "demucs_via_host", return_value=(True, "")) as ask, \
                mock.patch.object(worker, "run_cmd") as run:
            ok, out_dir, err = worker.run_demucs("a.flac", "mdx_extra_q", True, temp_root)
        self.assertEqual((ok, err), (True, ""))
        self.assertEqual(ask.call_args[0][1:], ("a.flac", "mdx_extra_q", "cuda", out_dir))
        self.assertTrue(out_dir.startswith(temp_root))
        run.assert_not_called()
        with tempfile.TemporaryDirectory() as temp_root, \
                mock.patch.object(worker, "_DEMUCS_HOST", None), \
                mock.patch.object(worker, "run_cmd", return_value=(0, "", "")) as run:
            self.assertTrue(worker.run_demucs("a.flac", "mdx_extra_q", False, temp_root)[0])
        self.assertTrue(run.call_args[0][0][1].endswith("demucs_runner.py"))


if __name__ == "__main__":
    unittest.main()
