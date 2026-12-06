"""Deep Analysis 2.0 worker and model-download tests. Run from Services/boogiemix/python with the BoogieMix Python:
    python -m unittest discover -s tests
Tests that need PyTorch are skipped when it isn't installed; nothing here needs the 327 MB model."""
import base64
import hashlib
import http.server
import io
import json
import os
import shutil
import sys
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import numpy as np  # noqa: E402

import sound_model  # noqa: E402
import sound_profile_worker as worker  # noqa: E402

try:
    import torch  # noqa: F401
    HAVE_TORCH = True
except ImportError:
    HAVE_TORCH = False


def tone(seconds=10.0, freq=440.0):
    t = np.arange(int(worker.SAMPLE_RATE * seconds), dtype=np.float32) / worker.SAMPLE_RATE
    return (0.3 * np.sin(2 * np.pi * freq * t)).astype(np.float32)


class ClipRules(unittest.TestCase):
    def test_long_tracks_get_three_clips_around_25_50_75_percent(self):
        self.assertEqual(worker.clip_starts(200.0), [45.0, 95.0, 145.0])

    def test_short_and_unknown_durations_get_one_clip(self):
        self.assertEqual(worker.clip_starts(20.0), [5.0])
        self.assertEqual(worker.clip_starts(6.0), [0.0])
        self.assertEqual(worker.clip_starts(0), [0.0])
        self.assertEqual(worker.clip_starts(None), [0.0])

    def test_decode_track_pads_short_clips_and_names_failures(self):
        with mock.patch.object(worker, 'decode_clip', return_value=tone(3.0)):
            clips, error = worker.decode_track('ffmpeg', {'path': 'x', 'duration': 3.0})
        self.assertIsNone(error)
        self.assertEqual(clips.shape, (1, worker.CLIP_SAMPLES))
        self.assertEqual(float(np.abs(clips[0, -1000:]).max()), 0.0)
        with mock.patch.object(worker, 'decode_clip', return_value=tone(1.0)):
            self.assertEqual(worker.decode_track('ffmpeg', {'path': 'x', 'duration': 1.0}), (None, 'too_short'))
        with mock.patch.object(worker, 'decode_clip', return_value=np.zeros(0, dtype=np.float32)):
            self.assertEqual(worker.decode_track('ffmpeg', {'path': 'x', 'duration': 99.0}), (None, 'decode_failed'))


    def test_a_clip_whose_input_seek_fails_is_decoded_from_the_start(self):
        audio = tone(10.0).tobytes()
        calls = []

        def fake_run(cmd, **_):
            calls.append(cmd)
            seek_in_input = cmd.index('-ss') < cmd.index('-i')
            return mock.Mock(stdout=b'' if seek_in_input else audio)

        with mock.patch.object(worker.subprocess, 'run', side_effect=fake_run):
            samples = worker.decode_clip('ffmpeg', 'a.flac', 60.0)
        self.assertEqual(samples.size, worker.CLIP_SAMPLES)
        self.assertEqual(len(calls), 2)
        self.assertGreater(calls[1].index('-ss'), calls[1].index('-i'))
        with mock.patch.object(worker.subprocess, 'run', side_effect=fake_run) as run:
            worker.decode_clip('ffmpeg', 'a.flac', 0.0)
        self.assertEqual(run.call_count, 1)


class Requests(unittest.TestCase):
    def test_parse_item_accepts_requests_and_rejects_the_rest(self):
        item = worker.parse_item('{"id": "a", "path": "p", "duration": 12}')
        self.assertEqual(item, {'id': 'a', 'path': 'p', 'duration': 12.0})
        self.assertEqual(worker.parse_item('{"id": "a", "path": "p"}')['duration'], 0.0)
        for bad in ('nope', '[]', '{"id": 1, "path": "p"}', '{"id": "a"}'):
            self.assertIsNone(worker.parse_item(bad), bad)


class Projection(unittest.TestCase):
    def test_shipped_projection_matches_its_checksum_and_shape(self):
        projection = worker.load_projection()
        self.assertEqual(projection.shape, (2048, 256))
        self.assertEqual(projection.dtype, np.float32)

    def test_a_changed_projection_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'p.npy')
            np.save(path, np.zeros((2048, 256), dtype=np.float32))
            with self.assertRaises(ValueError):
                worker.load_projection(path)

    def test_profile_is_256_little_endian_float16_and_deterministic(self):
        projection = worker.load_projection()
        embedding = np.linspace(0, 1, 2048, dtype=np.float32)
        first = worker.to_profile(embedding, projection)
        self.assertEqual(first, worker.to_profile(embedding, projection))
        raw = base64.b64decode(first)
        self.assertEqual(len(raw), 512)
        expected = (embedding @ projection).astype('<f2')
        self.assertTrue(np.array_equal(np.frombuffer(raw, dtype='<f2'), expected))


class FakeProfiler:
    def __init__(self, fail_on=None):
        self.projection = worker.load_projection()
        self.fail_on = fail_on
        self.calls = 0

    def embed(self, clips):
        self.calls += 1
        if self.fail_on is not None and self.calls == self.fail_on:
            raise RuntimeError('boom')
        return np.full(2048, float(clips.shape[0]), dtype=np.float32)


class Batch(unittest.TestCase):
    def run_batch(self, lines, profiler, decoded):
        out = io.StringIO()
        with mock.patch.object(worker, 'decode_track', side_effect=lambda _ff, item: decoded[item['id']]), \
                redirect_stdout(out):
            worker.run(profiler, 'ffmpeg', lines, decode_threads=2)
        return [json.loads(line) for line in out.getvalue().splitlines()]

    def test_one_line_per_request_in_order_with_errors(self):
        clips = np.stack([tone()])
        decoded = {f't{i}': (clips, None) for i in range(7)}
        decoded['t3'] = (None, 'decode_failed')
        lines = [json.dumps({'id': f't{i}', 'path': f'p{i}', 'duration': 100}) for i in range(7)]
        lines.insert(2, 'garbage')
        lines.insert(4, '{"id": "no-path"}')
        lines.append('   ')
        results = self.run_batch(lines, FakeProfiler(fail_on=5), decoded)
        self.assertEqual([r.get('id') for r in results],
                         ['t0', 't1', None, 't2', 'no-path', 't3', 't4', 't5', 't6'])
        self.assertEqual(results[2], {'id': None, 'error': 'bad_request'})
        self.assertEqual(results[4], {'id': 'no-path', 'error': 'bad_request'})
        self.assertEqual(results[5], {'id': 't3', 'error': 'decode_failed'})
        # The fifth embed call (t5) fails; the batch carries on.
        self.assertEqual(results[7], {'id': 't5', 'error': 'model_failed'})
        for r in (results[0], results[1], results[3], results[6], results[8]):
            self.assertEqual(len(base64.b64decode(r['profile'])), 512)


@unittest.skipUnless(HAVE_TORCH, 'PyTorch is not installed')
class Network(unittest.TestCase):
    def test_random_network_gives_2048_embeddings_and_repeats_itself(self):
        import torch
        import panns_cnn14

        torch.manual_seed(0)
        model = panns_cnn14.Cnn14().eval()
        clips = torch.from_numpy(np.stack([tone(), tone(freq=880.0)]))
        with torch.inference_mode():
            a = model(clips)
            b = model(clips)
        self.assertEqual(tuple(a['embedding'].shape), (2, 2048))
        self.assertEqual(tuple(a['clipwise_output'].shape), (2, 527))
        self.assertTrue(torch.equal(a['embedding'], b['embedding']))

    def test_checkpoint_keys_load_strictly(self):
        import torch
        import panns_cnn14

        source = panns_cnn14.Cnn14()
        state = {k: v for k, v in source.state_dict().items() if k not in ('conv_real', 'conv_imag', 'mel')}
        state['spectrogram_extractor.stft.conv_real.weight'] = torch.randn(513, 1, 1024)
        state['spectrogram_extractor.stft.conv_imag.weight'] = torch.randn(513, 1, 1024)
        state['logmel_extractor.melW'] = torch.rand(513, 64)
        state['spec_augmenter.freq_dropper.something'] = torch.zeros(1)
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'ckpt.pth')
            torch.save({'model': state}, path)
            model = panns_cnn14.Cnn14().load_checkpoint(path)
        self.assertTrue(torch.equal(model.mel, state['logmel_extractor.melW']))


class RangeHandler(http.server.BaseHTTPRequestHandler):
    payload = b''
    honour_range = True
    cut_after = None  # serve only this many bytes of a full (non-range) response, then drop the connection
    requests = []

    def log_message(self, *args):
        pass

    def do_GET(self):
        cls = type(self)
        cls.requests.append(self.headers.get('Range'))
        data, status = cls.payload, 200
        rng = self.headers.get('Range')
        if rng and cls.honour_range:
            start = int(rng.split('=')[1].rstrip('-'))
            data, status = cls.payload[start:], 206
        if cls.cut_after is not None and status == 200:
            body = data[:cls.cut_after]
            cls.cut_after = None
        else:
            body = data
        self.send_response(status)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(body)


class Download(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.payload = os.urandom(300_000)
        self.sha = hashlib.sha256(self.payload).hexdigest()
        RangeHandler.payload = self.payload
        RangeHandler.honour_range = True
        RangeHandler.cut_after = None
        RangeHandler.requests = []
        self.server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), RangeHandler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f'http://127.0.0.1:{self.server.server_address[1]}/model.pth'
        self.env = mock.patch.dict(os.environ, {'BOOGIEBOX_SOUND_MODEL_URL': ''})
        self.env.start()

    def tearDown(self):
        self.env.stop()
        self.server.shutdown()
        self.server.server_close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def fetch(self, **kw):
        out = io.StringIO()
        with redirect_stdout(out):
            ok = sound_model.download(self.tmp, [self.url], expected_bytes=len(self.payload),
                                      expected_sha256=kw.get('sha', self.sha), timeout=5, delays=(0,),
                                      attempts=kw.get('attempts', 3))
        return ok, out.getvalue()

    def final(self):
        return sound_model.model_path(self.tmp)

    def test_downloads_checks_and_renames(self):
        ok, log = self.fetch()
        self.assertTrue(ok)
        with open(self.final(), 'rb') as f:
            self.assertEqual(f.read(), self.payload)
        self.assertFalse(os.path.exists(self.final() + '.part'))
        self.assertIn('##BB-PROGRESS 100', log)

    def test_resumes_a_partial_file_with_a_range_request(self):
        with open(self.final() + '.part', 'wb') as f:
            f.write(self.payload[:120_000])
        ok, _ = self.fetch()
        self.assertTrue(ok)
        self.assertEqual(RangeHandler.requests, ['bytes=120000-'])
        with open(self.final(), 'rb') as f:
            self.assertEqual(hashlib.sha256(f.read()).hexdigest(), self.sha)

    def test_starts_over_when_the_server_ignores_the_range(self):
        RangeHandler.honour_range = False
        with open(self.final() + '.part', 'wb') as f:
            f.write(b'x' * 1000)
        ok, _ = self.fetch()
        self.assertTrue(ok)
        with open(self.final(), 'rb') as f:
            self.assertEqual(f.read(), self.payload)

    def test_a_dropped_connection_is_resumed(self):
        RangeHandler.cut_after = 50_000
        ok, _ = self.fetch()
        self.assertTrue(ok)
        self.assertEqual(RangeHandler.requests[0], None)
        self.assertTrue(any(r and r.startswith('bytes=') for r in RangeHandler.requests[1:]))

    def test_a_bad_checksum_keeps_nothing(self):
        ok, log = self.fetch(sha='0' * 64, attempts=1)
        self.assertFalse(ok)
        self.assertFalse(os.path.exists(self.final()))
        self.assertFalse(os.path.exists(self.final() + '.part'))
        self.assertIn('checksum', log)

    def test_check_reports_whether_the_model_is_there(self):
        self.assertEqual(sound_model.main(['--dest', self.tmp, '--check']), sound_model.EXIT_MISSING)
        open(self.final(), 'wb').close()
        self.assertFalse(sound_model.is_ready(self.tmp))
        with mock.patch.object(sound_model, 'MODEL_BYTES', 0):
            self.assertTrue(sound_model.is_ready(self.tmp))


if __name__ == '__main__':
    unittest.main()
