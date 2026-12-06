"""Deep Analysis 2.0 sound-profile worker (wip/deep-analysis-2-plan.md §4.1).

    python sound_profile_worker.py --model-dir <dir> --ffmpeg <ffmpeg> [--threads 4] [--device auto|cpu|cuda]

The server writes one batch of JSON lines to stdin and closes it:
    {"id": "<track id>", "path": "<audio file>", "duration": 241.5}
The worker prints one JSON line first:
    {"ready": true, "model": "panns-cnn14", "modelVersion": 1, "device": "cpu", "threads": 4}
then one line per input line, in input order:
    {"id": "...", "profile": "<base64 of 256 little-endian float16>"}
    {"id": "...", "error": "decode_failed" | "too_short" | "bad_request" | "model_failed"}
A setup problem prints {"fatal": "<key>", "detail": "..."} and exits with code 2.

The profile: three 10 s clips at 25/50/75 % of the track, 32 kHz mono through FFmpeg, PANNs CNN14 embedding
(2048 numbers) averaged over the clips, times the fixed projection in profile_projection_v1.npy (2048 x 256),
stored as float16. A new model, projection or clip rule is a new MODEL_VERSION.
"""
import argparse
import base64
import collections
import hashlib
import json
import os
import subprocess
import sys

# Same as the server's deep-analysis spawn: no BLAS thread pools (they can deadlock on Windows when Rust starts
# Python). PyTorch's own intra-op threads are set with torch.set_num_threads below.
for _var in ('OMP_NUM_THREADS', 'OPENBLAS_NUM_THREADS', 'MKL_NUM_THREADS', 'BLAS_NUM_THREADS'):
    os.environ.setdefault(_var, '1')

import numpy as np  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL_ID = 'panns-cnn14'
MODEL_VERSION = 1
PROFILE_SIZE = 256
PROJECTION_FILE = os.path.join(HERE, 'profile_projection_v1.npy')
# np.random.default_rng(42).standard_normal((2048, 256)) / 16, as float32 (the evaluation's "random 256").
PROJECTION_SHA256 = 'f87585e35f0748d431e30b8d0f0e7cbc098edd1e3a9039c8fbcfb262d46727d2'
SAMPLE_RATE = 32000
CLIP_S = 10.0
CLIP_SAMPLES = int(SAMPLE_RATE * CLIP_S)
MIN_CLIP_SAMPLES = 2 * SAMPLE_RATE
CLIP_POSITIONS = (0.25, 0.5, 0.75)
DECODE_TIMEOUT_S = 120
EXIT_FATAL = 2


def emit(obj):
    sys.stdout.write(json.dumps(obj, separators=(',', ':')) + '\n')
    sys.stdout.flush()


def fatal(key, detail=''):
    emit({'fatal': key, 'detail': detail})
    sys.exit(EXIT_FATAL)


def clip_starts(duration):
    """Where the clips start, in seconds. Short or unknown durations get one clip."""
    if not duration or duration <= 0:
        return [0.0]
    if duration < 3 * CLIP_S:
        return [max(0.0, duration / 2 - CLIP_S / 2)]
    return [max(0.0, duration * p - CLIP_S / 2) for p in CLIP_POSITIONS]


def clip_command(ffmpeg, path, start, seek_in_input=True):
    """FFmpeg for one clip. Seeking in the input is quick; seeking in the output decodes from the start and
    throws the audio before `start` away, for files whose seeking fails (some FLACs without a usable seek table)."""
    seek = ['-ss', f'{start:.2f}', '-t', f'{CLIP_S:.0f}']
    head, tail = (seek, []) if seek_in_input else ([], seek)
    return [ffmpeg, '-nostdin', '-v', 'error', '-threads', '1', *head, '-i', path, *tail,
            '-vn', '-ac', '1', '-ar', str(SAMPLE_RATE), '-f', 'f32le', '-']


def decode_clip(ffmpeg, path, start):
    """One clip as float32 mono samples at 32 kHz; empty when FFmpeg fails."""
    samples = run_clip(clip_command(ffmpeg, path, start))
    if samples.size < MIN_CLIP_SAMPLES and start > 0:
        retry = run_clip(clip_command(ffmpeg, path, start, seek_in_input=False))
        if retry.size > samples.size:
            return retry
    return samples


def run_clip(cmd):
    try:
        done = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              timeout=DECODE_TIMEOUT_S, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    except (OSError, subprocess.SubprocessError):
        return np.zeros(0, dtype=np.float32)
    usable = len(done.stdout) - len(done.stdout) % 4
    return np.frombuffer(done.stdout[:usable], dtype=np.float32)


def decode_track(ffmpeg, item):
    """(clips, error): clips is (n, CLIP_SAMPLES) float32; short clips are padded with silence."""
    clips, any_audio = [], False
    for start in clip_starts(item.get('duration')):
        samples = decode_clip(ffmpeg, item['path'], start)
        any_audio = any_audio or samples.size > 0
        if samples.size >= MIN_CLIP_SAMPLES:
            clips.append(np.pad(samples, (0, max(0, CLIP_SAMPLES - samples.size)))[:CLIP_SAMPLES])
    if clips:
        return np.stack(clips), None
    return None, 'too_short' if any_audio else 'decode_failed'


def parse_item(line):
    """A request line as a dict, or None when it isn't one."""
    try:
        item = json.loads(line)
    except ValueError:
        return None
    if not isinstance(item, dict) or not isinstance(item.get('id'), str) or not isinstance(item.get('path'), str):
        return None
    duration = item.get('duration')
    item['duration'] = float(duration) if isinstance(duration, (int, float)) else 0.0
    return item


def load_projection(path=PROJECTION_FILE, expected_sha256=PROJECTION_SHA256):
    with open(path, 'rb') as f:
        raw = f.read()
    if hashlib.sha256(raw).hexdigest() != expected_sha256:
        raise ValueError('profile_projection_v1.npy does not match its checksum')
    projection = np.load(path)
    if projection.shape != (2048, PROFILE_SIZE) or projection.dtype != np.float32:
        raise ValueError(f'unexpected projection shape {projection.shape} {projection.dtype}')
    return projection


def to_profile(embedding, projection):
    """Averaged 2048-number embedding -> base64 of the 256 float16 profile (little-endian)."""
    profile = (np.asarray(embedding, dtype=np.float32) @ projection).astype('<f2')
    return base64.b64encode(profile.tobytes()).decode('ascii')


class Profiler:
    """The network and projection, loaded once per process."""

    def __init__(self, model_dir, device='auto', threads=4):
        import torch
        import panns_cnn14
        import sound_model

        if not sound_model.is_ready(model_dir):
            raise FileNotFoundError(sound_model.model_path(model_dir))
        self.torch = torch
        torch.set_num_threads(max(1, int(threads)))
        if device == 'auto':
            device = 'cuda' if torch.cuda.is_available() else 'cpu'
        self.device = device
        self.threads = torch.get_num_threads()
        self.model = panns_cnn14.Cnn14().load_checkpoint(sound_model.model_path(model_dir)).to(device).eval()
        self.projection = load_projection()

    def embed(self, clips):
        """(n, samples) float32 -> averaged (2048,) embedding."""
        with self.torch.inference_mode():
            x = self.torch.from_numpy(clips).to(self.device)
            return self.model(x)['embedding'].mean(0).float().cpu().numpy()


def run(profiler, ffmpeg, lines, decode_threads=2):
    """Profiles every request line in order. Decoding runs ahead of the model on `decode_threads` threads."""
    from concurrent.futures import ThreadPoolExecutor

    lookahead = max(1, decode_threads) * 2
    pending = collections.deque()

    def finish(entry):
        item, future = entry
        if future is None:
            emit({'id': item, 'error': 'bad_request'})
            return
        try:
            clips, error = future.result()
        except Exception:  # noqa: BLE001 - one bad file must not stop the batch
            clips, error = None, 'decode_failed'
        if error:
            emit({'id': item['id'], 'error': error})
            return
        try:
            emit({'id': item['id'], 'profile': to_profile(profiler.embed(clips), profiler.projection)})
        except Exception as e:  # noqa: BLE001
            print(f'model failed on {item["id"]}: {e}', file=sys.stderr, flush=True)
            emit({'id': item['id'], 'error': 'model_failed'})

    with ThreadPoolExecutor(max_workers=max(1, decode_threads)) as pool:
        for line in lines:
            if not line.strip():
                continue
            item = parse_item(line)
            if item is None:
                try:
                    raw_id = json.loads(line).get('id')
                except (ValueError, AttributeError):
                    raw_id = None
                pending.append((raw_id if isinstance(raw_id, str) else None, None))
            else:
                pending.append((item, pool.submit(decode_track, ffmpeg, item)))
            while len(pending) > lookahead:
                finish(pending.popleft())
        while pending:
            finish(pending.popleft())


def main(argv=None):
    parser = argparse.ArgumentParser(description='BoogieBox sound-profile worker')
    parser.add_argument('--model-dir', required=True)
    parser.add_argument('--ffmpeg', required=True)
    parser.add_argument('--threads', type=int, default=4)
    # 0 = 4 on a GPU (decoding is the whole cost there), 2 on the CPU (the model is).
    parser.add_argument('--decode-threads', type=int, default=0)
    parser.add_argument('--device', choices=('auto', 'cpu', 'cuda'), default='auto')
    args = parser.parse_args(argv)

    sys.path.insert(0, HERE)
    if not os.path.isfile(args.ffmpeg):
        fatal('ffmpeg_missing', args.ffmpeg)
    try:
        profiler = Profiler(args.model_dir, args.device, args.threads)
    except FileNotFoundError as e:
        fatal('model_missing', str(e))
    except ImportError as e:
        fatal('torch_missing', str(e))
    except Exception as e:  # noqa: BLE001 - reported to the server, which logs it
        fatal('model_load_failed', str(e))
    emit({'ready': True, 'model': MODEL_ID, 'modelVersion': MODEL_VERSION, 'device': profiler.device,
          'threads': profiler.threads})
    decode_threads = args.decode_threads or (4 if profiler.device == 'cuda' else 2)
    stdin = (line.decode('utf-8', 'replace') for line in sys.stdin.buffer)
    run(profiler, args.ffmpeg, stdin, decode_threads)
    return 0


if __name__ == '__main__':
    sys.exit(main())
