"""The deep analysis key (boogiemix_demucs_worker.detect_key_neural) names the key it hears.

Before 0.9.177 chroma bins were counted from A while keys were named from C, so every key came out 3 semitones too
high (an A minor chord was reported as C minor).

Run with the BoogieMix Python: python -m unittest tests.test_key_detection
"""
import os
import sys
import unittest
from unittest import mock

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import boogiemix_demucs_worker as worker  # noqa: E402

SR = 11025


def chord(*midi_notes, seconds=8.0):
    """A sustained chord of sine tones with two overtones each."""
    t = np.arange(int(SR * seconds)) / SR
    y = np.zeros_like(t)
    for note in midi_notes:
        f = 440.0 * 2 ** ((note - 69) / 12)
        for overtone, gain in ((1, 1.0), (2, 0.4), (3, 0.2)):
            y += gain * np.sin(2 * np.pi * f * overtone * t)
    return (y / np.abs(y).max()).astype(np.float32)


def detect(y):
    with mock.patch.object(worker, '_load_audio_safe', return_value=(y, SR)):
        return worker.detect_key_neural('x.flac', len(y) / SR)


class PitchClasses(unittest.TestCase):
    def test_bins_are_counted_from_c(self):
        freqs = np.array([261.63, 277.18, 440.0, 466.16, 493.88, 523.25, 55.0])
        self.assertEqual(worker.key_pitch_classes(freqs).tolist(), [0, 1, 9, 10, 11, 0, 9])


class Keys(unittest.TestCase):
    def test_an_a_minor_chord_is_a_minor(self):
        key = detect(chord(57, 60, 64, 69))  # A3 C4 E4 A4
        self.assertEqual((key['key'], key['mode'], key['camelot']), ('A', 'minor', '8A'))
        self.assertEqual(key['method'], 'ks')

    def test_a_c_major_chord_is_c_major(self):
        key = detect(chord(48, 60, 64, 67))  # C3 C4 E4 G4
        self.assertEqual((key['key'], key['mode'], key['camelot']), ('C', 'major', '8B'))

    def test_an_f_sharp_major_chord_is_f_sharp_major(self):
        key = detect(chord(54, 66, 70, 73))  # F#3 F#4 A#4 C#5
        self.assertEqual((key['key'], key['mode'], key['camelot']), ('F#', 'major', '2B'))


class CnnKeys(unittest.TestCase):
    def test_madmom_probabilities_become_a_key(self):
        import key_runner
        probs = [0.0] * 24
        probs[12] = 0.7  # A minor
        self.assertEqual(key_runner.key_from_probabilities(probs), {
            'key': 'A', 'mode': 'minor', 'confidence': 0.7, 'camelot': '8A', 'method': 'cnn'})
        probs = [0.0] * 24
        probs[1] = 0.5  # Bb major
        self.assertEqual(key_runner.key_from_probabilities(probs)['camelot'], '6B')
        probs = [0.0] * 24
        probs[23] = 0.4  # G# minor
        self.assertEqual(key_runner.key_from_probabilities(probs)['camelot'], '1A')
        self.assertIsNone(key_runner.key_from_probabilities([0.5, 0.5]))

    def test_the_runner_output_is_the_key(self):
        cnn = {'key': 'A', 'mode': 'minor', 'confidence': 0.7, 'camelot': '8A', 'method': 'cnn'}
        import json
        with mock.patch.object(worker, 'run_cmd', return_value=(0, json.dumps(cnn), '')):
            self.assertEqual(worker.detect_key_cnn('x.flac', 200.0), cnn)
        with mock.patch.object(worker, 'run_cmd', return_value=(0, 'null', '[keycnn] failed')):
            self.assertIsNone(worker.detect_key_cnn('x.flac', 200.0))
        runs = mock.Mock(side_effect=[(3221225477, '', 'crash'), (0, json.dumps(cnn), '')])
        with mock.patch.object(worker, 'run_cmd', runs):
            self.assertEqual(worker.detect_key_cnn('x.flac', 200.0), cnn)
        with mock.patch.object(worker, 'run_cmd', return_value=(None, '', '')) as timed_out:
            self.assertIsNone(worker.detect_key_cnn('x.flac', 200.0))
            self.assertEqual(timed_out.call_count, 1)

    def test_the_cnn_key_comes_first_and_krumhansl_schmuckler_fills_in(self):
        cnn = {'camelot': '8A', 'method': 'cnn'}
        ks = {'camelot': '5A', 'method': 'ks'}
        with mock.patch.object(worker, 'MADMOM_AVAILABLE', True), \
                mock.patch.object(worker, 'ffmpeg_reachable', return_value=True), \
                mock.patch.object(worker, 'detect_key_neural', return_value=ks), \
                mock.patch.object(worker, 'detect_key_cnn', return_value=cnn) as run_cnn:
            self.assertEqual(worker.detect_key('x.flac', 200.0), cnn)
            run_cnn.return_value = None
            self.assertEqual(worker.detect_key('x.flac', 200.0), ks)
            run_cnn.return_value = cnn
            self.assertEqual(worker.detect_key('x.flac', 200.0, use_madmom=False), ks)
            with mock.patch.object(worker, 'ffmpeg_reachable', return_value=False):
                self.assertEqual(worker.detect_key('x.flac', 200.0), ks)
        with mock.patch.object(worker, 'MADMOM_AVAILABLE', False), \
                mock.patch.object(worker, 'detect_key_neural', return_value=ks):
            self.assertEqual(worker.detect_key('x.flac', 200.0), ks)


if __name__ == '__main__':
    unittest.main()
