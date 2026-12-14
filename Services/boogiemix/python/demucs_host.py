"""Keeps Demucs and its models loaded between deep analyses.

    python demucs_host.py

The server starts one per deep analysis running on a GPU, reuses it for the next track, and stops it after a few idle
minutes (server-rs .../demucs_host.rs). It writes one request per line on stdin:
    {"input": "<audio file>", "out": "<folder>", "model": "mdx_extra_q", "device": "cuda"}
and reads one reply line per request on stdout:
    {"ok": true}
    {"ok": false, "error": "<the end of Demucs' messages>"}
End of stdin ends the process.

Each request runs Demucs' own command line (`demucs.separate.main`) with the arguments demucs_runner.py gets, so the
stems are the ones a fresh `python -m demucs` run writes. Only loading Python, PyTorch, CUDA and the model is skipped
after the first track: ~5 s of a ~15 s separation for a 4-minute track on an RTX 4090 with mdx_extra_q.
"""
import json
import os
import re
import subprocess
import sys
import traceback

# Same quiet BLAS as every other BoogieMix Python process (the server also sets these).
os.environ.setdefault("KMP_DUPLICATE_LIB_OK", "TRUE")
os.environ.setdefault("OMP_NUM_THREADS", "1")
os.environ.setdefault("MKL_NUM_THREADS", "1")
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

HERE = os.path.dirname(os.path.abspath(__file__))
ERROR_TAIL_CHARS = 2000
MODEL_NAME = re.compile(r"^[A-Za-z0-9_.-]{1,64}$")
DEVICES = ("cuda", "cpu")


class Tail:
    """Writes through to a stream and keeps the last `limit` characters (Demucs reports errors on stderr)."""

    def __init__(self, stream, limit=ERROR_TAIL_CHARS):
        self.stream = stream
        self.limit = limit
        self.text = ""

    def write(self, data):
        self.text = (self.text + data)[-self.limit:]
        try:
            return self.stream.write(data)
        except (OSError, ValueError):
            return len(data)

    def flush(self):
        try:
            self.stream.flush()
        except (OSError, ValueError):
            pass

    def isatty(self):
        return False

    def __getattr__(self, name):
        return getattr(self.stream, name)


def demucs_args(request):
    """Demucs' command-line arguments for one request (the ones demucs_runner.py gets); ValueError when malformed."""
    if not isinstance(request, dict):
        raise ValueError("request is not an object")
    source, out, model, device = (request.get(k) for k in ("input", "out", "model", "device"))
    if not isinstance(source, str) or not source:
        raise ValueError("input missing")
    if not isinstance(out, str) or not out:
        raise ValueError("out missing")
    if not isinstance(model, str) or not MODEL_NAME.match(model):
        raise ValueError("bad model name")
    if device not in DEVICES:
        raise ValueError("bad device")
    return ["-n", model, "--device", device, "--out", out, source]


def quiet_children():
    """Child processes (Demucs decodes through ffmpeg) must not read the request pipe or write into the reply pipe:
    unless a caller says otherwise, they get no stdin and write their output to stderr."""
    original = subprocess.Popen.__init__

    def init(self, *args, **kwargs):
        if kwargs.get("stdin") is None:
            kwargs["stdin"] = subprocess.DEVNULL
        if kwargs.get("stdout") is None:
            kwargs["stdout"] = sys.__stderr__.fileno()
        original(self, *args, **kwargs)

    subprocess.Popen.__init__ = init


def cache_models(separate):
    """Demucs loads its model for every command line; keep each one after the first load."""
    loaded = {}
    load = separate.get_model_from_args

    def get_model_from_args(args):
        key = (args.name, str(args.repo))
        if key not in loaded:
            loaded[key] = load(args)
        return loaded[key]

    separate.get_model_from_args = get_model_from_args
    return loaded


def handle(separate, line):
    """Runs one request line; the reply object."""
    try:
        args = demucs_args(json.loads(line))
    except ValueError as exc:
        return {"ok": False, "error": f"bad request: {exc}"}
    tail = Tail(sys.stderr)
    previous = sys.stderr
    sys.stderr = tail
    try:
        separate.main(args)
        return {"ok": True}
    except SystemExit as exc:
        # Demucs' fatal() prints the reason, then exits.
        if exc.code in (0, None):
            return {"ok": True}
        return {"ok": False, "error": tail.text or f"demucs exited with {exc.code}"}
    except Exception:  # noqa: BLE001 - reported to the worker, which records it like a failed Demucs run
        return {"ok": False, "error": (tail.text + "\n" + traceback.format_exc())[-ERROR_TAIL_CHARS:]}
    finally:
        sys.stderr = previous


def release_gpu_cache():
    try:
        import torch
        if torch.cuda.is_available():
            torch.cuda.empty_cache()
    except Exception:  # noqa: BLE001 - only frees cached memory
        pass


def serve(separate, requests, replies):
    for raw in requests:
        line = raw.decode("utf-8", "replace").strip() if isinstance(raw, bytes) else raw.strip()
        if not line:
            continue
        reply = handle(separate, line)
        release_gpu_cache()
        replies.write(json.dumps(reply) + "\n")
        replies.flush()


def main():
    replies = sys.stdout
    # Demucs prints its progress with print(); only replies may reach the server's pipe.
    sys.stdout = sys.stderr
    quiet_children()
    sys.path.insert(0, HERE)
    import demucs_runner
    demucs_runner.patch_torchaudio_save()
    import demucs.separate as separate
    cache_models(separate)
    print("[demucs-host] ready", file=sys.stderr, flush=True)
    serve(separate, sys.stdin.buffer, replies)
    return 0


if __name__ == "__main__":
    sys.exit(main())
