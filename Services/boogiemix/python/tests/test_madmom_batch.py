"""madmom_batch runs a madmom BLSTM ensemble side by side and gets madmom's own answer.

Run with the BoogieMix Python: python -m unittest tests.test_madmom_batch
Needs madmom (skipped without it).
"""
import importlib.util
import os
import sys
import unittest

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

HAVE_MADMOM = importlib.util.find_spec("madmom") is not None

if HAVE_MADMOM:
    import beatgrid_runner  # noqa: E402

    beatgrid_runner._apply_compat_shims()
    import madmom_batch  # noqa: E402
    from madmom.audio.signal import Signal  # noqa: E402
    from madmom.features import beats as mb  # noqa: E402
    from madmom.features import downbeats as md  # noqa: E402
    from madmom.features.key import CNNKeyRecognitionProcessor  # noqa: E402


def click_track(seconds=12.0, bpm=120.0, sr=44100):
    """Clicks on the beat, louder on every fourth, over a little noise."""
    rng = np.random.default_rng(7)
    y = 0.01 * rng.standard_normal(int(seconds * sr))
    click = np.exp(-np.arange(400) / 60.0) * np.sin(np.arange(400) * 0.6)
    for i, start in enumerate(np.arange(0.5, seconds - 0.1, 60.0 / bpm)):
        at = int(start * sr)
        y[at:at + 400] += click * (1.0 if i % 4 == 0 else 0.5)
    return Signal((y / np.abs(y).max() * 0.8 * 32767).astype(np.int16), sample_rate=sr)


@unittest.skipUnless(HAVE_MADMOM, "madmom is not installed")
class Batched(unittest.TestCase):
    def test_ensemble_outputs_match_madmom_network_by_network(self):
        processor = md.RNNDownBeatProcessor()
        networks = madmom_batch.find_ensemble(processor).processors[0].processors
        rng = np.random.default_rng(1)
        data = rng.standard_normal((150, networks[0].layers[0].fwd_layer.cell.weights.shape[0])).astype(np.float32)
        expected = [net(data) for net in networks]
        got = madmom_batch.ensemble_outputs(networks, data)
        self.assertEqual(len(got), len(expected))
        for a, b in zip(got, expected):
            np.testing.assert_allclose(a, b, atol=1e-4)

    def test_downbeats_and_beats_come_out_the_same(self):
        signal = click_track()
        for make in (md.RNNDownBeatProcessor, mb.RNNBeatProcessor):
            expected = make()(signal)
            fast = make()
            self.assertTrue(madmom_batch.batch_ensemble(fast))
            np.testing.assert_allclose(fast(signal), expected, atol=1e-4)
        tracker = md.DBNDownBeatTrackingProcessor(beats_per_bar=[4], fps=100)
        tracker.map = beatgrid_runner._single_hmm_map
        fast = md.RNNDownBeatProcessor()
        madmom_batch.batch_ensemble(fast)
        np.testing.assert_array_equal(tracker(fast(signal)), tracker(md.RNNDownBeatProcessor()(signal)))

    def test_what_it_cannot_batch_is_left_alone(self):
        key = CNNKeyRecognitionProcessor()
        before = key.processors[:]
        self.assertFalse(madmom_batch.batch_ensemble(key))  # convolutional, not BLSTM
        self.assertEqual(key.processors, before)
        self.assertFalse(madmom_batch.batch_ensemble(object()))
        self.assertFalse(madmom_batch.networks_batchable([]))

    def test_networks_of_different_shapes_are_not_batched(self):
        processor = md.RNNDownBeatProcessor()
        networks = list(madmom_batch.find_ensemble(processor).processors[0].processors)
        short = type(networks[0]).__new__(type(networks[0]))
        short.layers = networks[0].layers[:2] + networks[0].layers[-1:]
        self.assertFalse(madmom_batch.networks_batchable(networks[:1] + [short]))


if __name__ == "__main__":
    unittest.main()
