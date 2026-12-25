"""Renders assets/splash/exit.mp3, the sound of the startup splash parting.

It answers the opening: the same soft bells, now quick and spreading to both sides, over
a chord that resolves as the scene opens (A major suits the F# minor night and the
D major day openings). The wind that parts the scene is only a breath underneath. Times
are seconds since the exit began and follow the picture in src/gui/splash.

    python scripts/render_splash_exit_sound.py [out.mp3]     needs numpy, scipy, ffmpeg
"""

import subprocess
import sys
from pathlib import Path

import numpy as np
from scipy.signal import butter, fftconvolve, sosfilt

RATE = 44_100
LENGTH = 1.9
PEAK = 0.84
TAKE_OFF, VEIL_OPENS, HALF_OPEN, ALL_CLEAR = 0.05, 0.08, 0.41, 0.66

T = np.arange(int(RATE * LENGTH)) / RATE
NOISE = np.random.default_rng(20)


def note(name):
    semitone = "C C# D D# E F F# G G# A A# B".split().index(name[:-1])
    return 440.0 * 2 ** ((semitone - 9) / 12 + int(name[-1]) - 4)


def envelope(start, attack, decay):
    """Rises smoothly over `attack` seconds, then falls by a factor of e per `decay`."""
    t = T - start
    rise = np.sin(np.clip(t / attack, 0, 1) * np.pi / 2) ** 2
    return rise * np.exp(-np.clip(t - attack, 0, None) / decay)


def panned(signal, pan):
    """Equal-power placement; `pan` runs from -1 on the left to 1 on the right."""
    angle = (np.asarray(pan) + 1) * np.pi / 4
    return np.stack([signal * np.cos(angle), signal * np.sin(angle)], axis=1)


def bell(name, start, level, pan, decay=0.42):
    f = note(name)
    tone = np.zeros_like(T)
    for harmonic, gain, share in ((1, 1.0, 1.0), (2, 0.24, 0.55), (3, 0.15, 0.32)):
        phase = 2 * np.pi * f * harmonic * (T - start)
        tone += gain * np.sin(phase) * envelope(start, 0.007, decay * share)
    return panned(tone * level, pan)


def voice(name, start, level, pan, attack, decay):
    """One note of the chord: two barely detuned strings of a warm, dark tone."""
    out = np.zeros((len(T), 2))
    for detune, side in ((-1.6, -0.35), (1.6, 0.35)):
        f = note(name) * 2 ** (detune / 1200)
        tone = sum(
            gain * np.sin(2 * np.pi * f * h * T + h) * envelope(start, attack, decay / h**0.6)
            for h, gain in ((1, 1.0), (2, 0.22), (3, 0.07))
        )
        out += panned(tone * level * 0.6, np.clip(pan + side, -1, 1))
    return out


def air():
    """Wind through the gap: it brightens and widens with the opening, then is gone."""
    opening = np.clip((T - VEIL_OPENS) / (ALL_CLEAR - VEIL_OPENS), 0, 1)
    swell = np.sin(np.clip(T / HALF_OPEN, 0, 1) * np.pi / 2) ** 2
    fall = np.exp(-np.clip(T - HALF_OPEN, 0, None) / 0.13)
    out = np.zeros((len(T), 2))
    # Neighbouring bands fade into each other; a moving filter without its artefacts.
    centres = np.geomspace(260, 2600, 9)
    where = np.interp(opening, [0, 0.6, 1], [0.0, 6.0, 7.5])
    for i, centre in enumerate(centres):
        band = butter(2, [centre * 0.72, centre * 1.38], "band", fs=RATE, output="sos")
        weight = np.exp(-(((i - where) / 1.5) ** 2)) * (centres[0] / centre) ** 0.30
        middle, side = (sosfilt(band, NOISE.normal(size=len(T))) for _ in range(2))
        middle, side = middle / middle.std(), side / side.std() * (0.15 + 0.6 * opening)
        out += np.stack([middle + side, middle - side], axis=1) * weight[:, None]
    return out * (swell * fall)[:, None]


def push_off():
    """Hooves leaving the rock: a soft, falling thump."""
    pitch = 62 + 70 * np.exp(-np.clip(T - TAKE_OFF, 0, None) / 0.028)
    return panned(np.sin(2 * np.pi * np.cumsum(pitch) / RATE) * envelope(TAKE_OFF, 0.006, 0.055), 0.25)


def room(dry):
    """A short, dark hall that glues the parts together."""
    t = np.arange(int(RATE * 1.1)) / RATE
    dark = butter(1, 2600, "low", fs=RATE, output="sos")
    clear = butter(2, 180, "high", fs=RATE, output="sos")
    out = np.zeros_like(dry)
    for side in range(2):
        tail = sosfilt(clear, sosfilt(dark, NOISE.normal(size=len(t)))) * np.exp(-t / 0.24)
        tail[: int(RATE * 0.012)] = 0
        out[:, side] = fftconvolve(dry[:, side], tail / np.sqrt((tail**2).sum()))[: len(T)]
    return out


def render():
    chord = (
        voice("A2", 0.02, 0.62, 0.0, 0.10, 0.62)
        + voice("E3", 0.03, 0.50, -0.2, 0.14, 0.60)
        + voice("A3", 0.05, 0.46, 0.2, 0.18, 0.58)
        # The fourth leans on the third and lets go as the goat is taken by the wind.
        + voice("D4", 0.02, 0.30, -0.3, 0.05, 0.10)
        + voice("C#4", 0.18, 0.60, -0.3, 0.12, 0.55)
        + voice("E4", 0.10, 0.36, 0.3, 0.22, 0.52)
        + voice("B4", 0.26, 0.16, 0.0, 0.16, 0.45)
    )
    climb = (
        bell("A5", 0.030, 0.30, 0.00)
        + bell("C#6", 0.110, 0.28, -0.25)
        + bell("E6", 0.185, 0.27, 0.35)
        + bell("A6", 0.260, 0.24, -0.55, 0.50)
        + bell("B6", 0.345, 0.13, 0.70, 0.45)
        + bell("E7", 0.440, 0.08, -0.80, 0.40)
    )
    dry = chord * 0.52 + climb * 0.62 + push_off() * 0.34 + air() * 0.030
    mix = dry + room(climb * 0.62 + chord * 0.30) * 0.26
    fade = np.clip((LENGTH - T) / 0.35, 0, 1) ** 2
    mix *= fade[:, None]
    return mix / abs(mix).max() * PEAK


def main():
    default = Path(__file__).resolve().parents[1] / "assets/splash/exit.mp3"
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    encode = f"ffmpeg -v error -y -f f32le -ar {RATE} -ac 2 -i - -c:a libmp3lame -b:a 160k"
    subprocess.run([*encode.split(), str(out)], input=render().astype("<f4").tobytes(), check=True)


if __name__ == "__main__":
    main()
