"""Renders assets/splash/exit.mp3, the sound of the startup splash parting.

Two round, soft notes over one quiet low tone, and nothing else: the first answers the
click, the second lands as the wind takes the goat. A and E sit in both openings (F#
minor at night, D major by day), so it follows either without a clash. Times are seconds
since the exit began and follow the picture in src/gui/splash.

    python scripts/render_splash_exit_sound.py [out.mp3]     needs numpy, scipy, ffmpeg
"""

import subprocess
import sys
from pathlib import Path

import numpy as np
from scipy.signal import butter, fftconvolve, sosfilt

RATE = 44_100
LENGTH = 1.6
PEAK = 0.38
CLICK, GOAT_TAKEN = 0.0, 0.24
A2, E3, E4, A4 = 110.0, 164.81, 329.63, 440.0

T = np.arange(int(RATE * LENGTH)) / RATE


def tone(pitch, start, attack, decay, overtone):
    """A sine with a touch of its octave; it swells over `attack` and fades by `decay`."""
    t = np.clip(T - start, 0, None)
    swell = np.sin(np.clip(t / attack, 0, 1) * np.pi / 2) ** 2
    phase = 2 * np.pi * pitch * t
    body = np.sin(phase) * np.exp(-t / decay)
    octave = np.sin(2 * phase) * np.exp(-t / (decay * 0.5))
    return swell * (body + overtone * octave)


def room(dry):
    """A short, dark hall, a little different on each side."""
    noise = np.random.default_rng(20)
    t = np.arange(int(RATE * 0.9)) / RATE
    dark = butter(2, 1400, "low", fs=RATE, output="sos")
    sides = []
    for _ in range(2):
        tail = sosfilt(dark, noise.normal(size=len(t))) * np.exp(-t / 0.2)
        tail *= np.clip(t / 0.03, 0, 1)
        sides.append(fftconvolve(dry, tail / np.sqrt((tail**2).sum()))[: len(T)])
    return np.stack(sides, axis=1)


def render():
    notes = 0.55 * tone(E4, CLICK, 0.028, 0.34, 0.10) + 0.60 * tone(A4, GOAT_TAKEN, 0.035, 0.42, 0.08)
    low = 0.34 * tone(A2, CLICK, 0.12, 0.50, 0.12) + 0.20 * tone(E3, CLICK, 0.16, 0.45, 0.06)
    mix = (notes + low)[:, None] + 0.22 * room(notes)
    mix *= (np.clip((LENGTH - T) / 0.5, 0, 1) ** 2)[:, None]
    return mix / abs(mix).max() * PEAK


def main():
    default = Path(__file__).resolve().parents[1] / "assets/splash/exit.mp3"
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    encode = f"ffmpeg -v error -y -f f32le -ar {RATE} -ac 2 -i - -c:a libmp3lame -b:a 160k"
    subprocess.run([*encode.split(), str(out)], input=render().astype("<f4").tobytes(), check=True)


if __name__ == "__main__":
    main()
