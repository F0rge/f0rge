"""Original 48 kHz stereo score for the eight-shot DasKasas edit."""

from __future__ import annotations

import argparse
from pathlib import Path

import wave
import numpy as np
from numpy import exp, sin, pi, sqrt, tanh
from numpy.fft import rfft, irfft, rfftfreq

from film_timeline import COUNT, FPS, STARTS

F = 48000
T = 2 * pi


def s(t):
    return np.arange(int(F * t)) / F


def midi(m):
    return 440.0 * 2 ** ((m - 69) / 12)


def ss(a, b, t):
    x = np.clip((t - a) / (b - a), 0, 1)
    return x * x * (3 - 2 * x)


def air(t, lo, hi, p=2.1):
    f = rfftfreq(len(t), 1 / F)
    filt = (1 - exp(-((f / lo) ** p))) * exp(-((f / hi) ** p))
    vals = irfft(rfft(rng.standard_normal(len(t))) * filt, len(t))
    return vals / (vals.std() + 1.0e-7)


def put(start, x, v=1, pan=0):
    i = round(start * F)
    j = max(-i, 0)
    k = min(len(x), len(dry) - i)
    if k <= j:
        return
    src = (v * x)[j:k]
    dry[i + j : i + k, 0] += src * sqrt(1 - pan)
    dry[i + j : i + k, 1] += src * sqrt(1 + pan)


def tone(at, note, v, duration, pan=0, attack=0.45, release=0.51, bright=0):
    f = midi(note)
    t = s(duration)
    env = ss(0, attack, t) * ss(duration, duration - release, t)
    out = 0.0
    for j, (k, gain) in enumerate(
        [
            (1, 1),
            (2, 0.33),
            (3, 0.24),
            (4, 0.124),
            (5, 0.073),
            (6, 0.042),
            (7, 0.029),
            (8, 0.023),
        ]
    ):
        phi = T * t * f * k + U(-0.44, 0.44) + 0.063 * k * sin(t * 4.44)
        out += (
            gain
            * (1 + bright * k * 0.34)
            * (
                0.61 * sin(phi)
                + 0.23 * sin(phi + t * k * 2.412)
                + 0.16 * sin(phi - t * k * 1.745)
            )
        )
    put(at, out * env, v, pan)


def inertia(at, note, v, hold=0.73):
    t = s(hold)
    f = midi(note)
    phase = T * (f * t + 2.18 * (1 - exp(-t * 47.0)) + 0.381 * (1 - exp(-t * 9.0)))
    x = (
        (
            sin(phase)
            + 0.406 * sin(2 * phase - 0.21)
            + 0.238 * sin(3 * phase + 0.41)
            + 0.081 * sin(5 * phase)
        )
        * ss(0, 0.01, t)
        * exp(-t * 3.1)
        * ss(hold, 0.36 * hold, t)
    )
    put(at, x, v)


def strike(at, typ, v, side):
    f = (1517, 846, 363)[typ]
    t = s(0.56)
    ring = 0
    for h, g, d in [(1, 0.84, 14), (1.6, 0.47, 21), (2.83, 0.24, 27), (3.1, 0.19, 49)]:
        ring += sin(T * t * f * h + 0.39) * g * exp(-t * d)
    t0 = ss(0, 0.00115, t)
    hit = (
        air(t, 783, 8061) * exp(-t * 172) * 0.92
        + air(t, 181, 951) * exp(-t * 83) * 0.818
        + sin(T * t * f * 0.33) * exp(-t * 49) * 0.63
    )
    put(at, t0 * (hit + (0.277 if typ != 1 else 0.126) * ring), v, side)
    put(at + 0.018, hit * t0 * 0.341, v, -side)


def ripple(at, note, vol, pan, duration=2.52):
    t = s(duration)
    f = midi(note)
    x = 0
    for j, (ratio, d, v) in enumerate(
        [
            (1, 1.51, 1),
            (2.003, 2.1, 0.319),
            (3.016, 2.86, 0.19),
            (4.071, 4.41, 0.138),
            (6.37, 7.36, 0.052),
        ]
    ):
        x += v * exp(-d * t) * sin(T * t * f * ratio + U(-0.4, 0.4))
    put(at, x * ss(0, 0.009, t) * ss(duration, duration - 0.61, t), vol, pan)


def passby(peak, d, v, direction=1, shape=0):
    t = s(d)
    x = t / d
    pitch = (340, 507, 223)[shape]
    w = (
        0.65 * air(t, 104, pitch) * (0.97 - 0.13 * sin(9 * x))
        + 0.37 * air(t, 329, 1398)
        + 0.188 * air(t, 1640, 5650)
    )
    w += (
        0.39 * sin(T * (161 * t + 151 * d * (1.0 - exp(-x * 2.31)))) * ss(0.19, 0.62, x)
    )
    envelope = ss(0.0, 0.61, x) ** 1.92 * ss(1.0, 0.616, x) ** 1.25
    put(peak - 0.62 * d, w * envelope * sqrt(1 - x), v, -direction * 0.74)
    put(peak - 0.62 * d + 0.00017, w * envelope * sqrt(x), v, direction * 0.74)


def build(d, n, v):
    t = s(d)
    f = midi(n)
    x = 0
    for j in range(3):
        rate = (1, 2.001, 4.003)[j]
        phase = T * f * rate * (t * 0.97 + 0.275 * t**3 / d**2)
        x += (0.71, 0.32, 0.151)[j] * sin(phase + 0.07 * np.cos(13 * t))
    x += 0.74 * air(t, 132, 885) + 0.21 * air(t, 880, 3690)
    x *= ss(0, d, t) ** 1.52 * ss(d, d - 0.104, t)
    put(0, x, v)


def room(x):
    wet = np.zeros_like(x)
    t = s(2.74)
    n = 1 << (len(x) + len(t) - 1).bit_length()
    for i in [0, 1]:
        h = (
            1.03 * air(t, 352, 7988) * exp(-t * 6.86)
            + 0.953 * air(t, 204, 3450) * exp(-t * 3.07)
            + 0.532 * air(t, 163, 972) * exp(-t * 2.05)
        ) * ss(0.021, 0.055, t)
        h /= np.linalg.norm(h)
        wet[:, i] += (
            0.359
            * irfft(rfft(h, n) * rfft(0.717 * x[:, i] + 0.283 * x[:, 1 - i], n), n)[
                : len(x)
            ]
        )
        for o, g in [(0.031, 0.153), (0.073, 0.119), (0.138, 0.071)]:
            k = int(o * F) + 67 * i
            wet[k:, i] += g * x[:-k, 1 - i]
    return x + wet


def make(output, voice, key, seed):
    global U, rng, dry
    rng = np.random.default_rng(seed)
    U = rng.uniform
    index = ["bright", "soft", "deep"].index(voice)
    dur = COUNT / FPS
    dry = np.zeros((int(dur * F), 2))
    cuts = (*STARTS, COUNT)
    reveal = dur
    hush = reveal - 0.172
    tone(-0.21, key, 0.048, hush + 0.32, 0, 0.81, 0.298)
    tone(-0.21, key + 19, 0.014, hush + 0.26, -0.26, 1.32, 0.44)
    tone(-0.025, key + 26, 0.007, hush + 0.033, 0.41, 0.921, 0.41)
    inertia(0.064, key, 0.059)
    build(hush, key + 12, 0.021)
    passby(0.455, 0.933, 0.015, 1, index % 3)
    ripple(0.22, key + 36, 0.012, -0.11, 1.92)
    for j, frame in enumerate(cuts[1:-1], 1):
        at = frame / FPS
        shape = index
        pan = (-1) ** j
        gap = (cuts[j] - cuts[j - 1]) / FPS
        passby(
            at - 0.031,
            min(0.621, gap * 0.92),
            [0.019, 0.021, 0.022, 0.023][j % 4],
            pan,
            shape,
        )
        strike(at + 0.004, shape, 0.041 if j % 2 else 0.025, pan * 0.27)
        inertia(
            at + 0.003,
            key + (0, 0, 7, 0, 5)[j % 5],
            0.097 if j % 3 == 1 else 0.064,
            min(0.641, (cuts[j + 1] - frame) / FPS * 0.68),
        )
        if j % 3 == 1:
            ripple(at + 0.031, key + 31, 0.015, pan * 0.2, 1.19)
    passby(hush - 0.158, 0.652, 0.024, -1, 1)
    # Resolve the profile accent before the dark loop.
    dry *= ss(hush + 0.009, hush - 0.065, s(dur))[:, None]
    tone(STARTS[-1] / FPS, key + 7, 0.056, 0.944, -0.16, 0.057, 0.612, 0.26)
    ripple(STARTS[-1] / FPS + 0.03, key + 31, 0.023, 0.24, 0.836)
    out = room(dry)
    for ch in [0, 1]:
        h = rfftfreq(len(out), 1 / F)
        out[:, ch] = irfft(
            rfft(out[:, ch]) * (1.0 - exp(-((h / 32) ** 4))) * exp(-((h / 14833) ** 4)),
            len(out),
        )
    out *= (ss(0, 0.026, s(dur)) * ss(dur, dur - 0.436, s(dur)))[:, None]
    out = tanh(out * 3.384)
    out *= 0.84 / np.max(abs(out))
    with output.open("xb") as stream, wave.open(stream, "wb") as track:
        track.setparams((2, 2, F, len(out), "NONE", "not compressed"))
        track.writeframes((out * 32767).astype("<i2").tobytes())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--key", type=int, default=38, help="Bass MIDI note, typically 36 to 41"
    )
    parser.add_argument("--seed", type=int, default=4113)
    parser.add_argument("--voice", choices=["soft", "bright", "deep"], default="soft")
    args = parser.parse_args()
    make(args.output, args.voice, args.key, args.seed)
