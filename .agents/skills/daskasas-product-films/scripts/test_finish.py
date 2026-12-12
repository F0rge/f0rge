"""Regression cases for the decoded 80 × 45 luminance samples."""

from __future__ import annotations

import unittest

from film_timeline import BLACK, COUNT
from finish import check_motion


def frames():
    return [bytes([i if i < BLACK else 0]) * 3600 for i in range(COUNT)]


class MotionTest(unittest.TestCase):
    def test_motion_and_dark_loop(self):
        check_motion(frames())

    def test_slow_profile_arc(self):
        samples = frames()
        for i in range(149, 164):
            low = 50 + (i - 149) // 3
            split = (i - 149) % 3 * 1200
            samples[i] = bytes([low + 1]) * split + bytes([low]) * (3600 - split)
        check_motion(samples)

    def test_single_cut_to_a_still(self):
        samples = frames()
        samples[57:77] = [samples[57]] * 20
        with self.assertRaisesRegex(ValueError, "Static shot at 56"):
            check_motion(samples)

    def test_photo_with_fade(self):
        samples = frames()
        samples[149:164] = [samples[149]] * 15
        with self.assertRaisesRegex(ValueError, "Static shot at 149"):
            check_motion(samples)

    def test_flash_in_loop(self):
        samples = frames()
        samples[-1] = samples[90]
        with self.assertRaisesRegex(ValueError, "dark tail"):
            check_motion(samples)


if __name__ == "__main__":
    unittest.main()
