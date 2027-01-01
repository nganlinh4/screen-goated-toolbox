"""Spoils a clean screen the way cameras, cables and video do, and keeps its answer key true.

Every kind takes an image and its key and returns both. Boxes follow the picture when it is
bent. Letters that the damage wipes out move to `ignore`, because nobody could read them.
"""
from __future__ import annotations

import io

import numpy as np
from PIL import Image, ImageFilter

# Brightness range inside a letter's box below which a person sees no letter.
LEGIBLE = 20


def jpeg(image: Image.Image, quality: int, subsampling: int = 2) -> Image.Image:
    buffer = io.BytesIO()
    image.save(buffer, "JPEG", quality=quality, subsampling=subsampling)
    return Image.open(buffer).convert("RGB")


def homography(source: np.ndarray, target: np.ndarray) -> np.ndarray:
    """The 3x3 matrix that moves four points onto four others."""
    rows, values = [], []
    for (x, y), (u, v) in zip(source, target):
        rows += [[x, y, 1, 0, 0, 0, -u * x, -u * y], [0, 0, 0, x, y, 1, -v * x, -v * y]]
        values += [u, v]
    return np.append(np.linalg.solve(np.array(rows, float), np.array(values, float)), 1).reshape(3, 3)


def moved(box: list[float], matrix: np.ndarray) -> list[float]:
    """The upright box around a moved box. Its centre is the moved centre."""
    left, top, right, bottom = box
    corners = np.array([[left, top, 1], [right, top, 1], [right, bottom, 1], [left, bottom, 1], [(left + right) / 2, (top + bottom) / 2, 1]], float)
    points = corners @ matrix.T
    points = points[:, :2] / points[:, 2:]
    half = np.abs(points[:4] - points[4]).max(0)
    return [*(points[4] - half), *(points[4] + half)]


def move_key(key: dict, matrix: np.ndarray) -> dict:
    regions = []
    for region in key["regions"]:
        glyphs = [[glyph[0], *moved(glyph[1:5], matrix)] for glyph in region["glyphs"]]
        regions.append({name: value for name, value in region.items() if name != "box"} | {"glyphs": glyphs})
    ignore = [zone | {"box": moved(zone["box"], matrix)} for zone in key["ignore"]]
    return key | {"regions": regions, "ignore": ignore}


def brightness(image: Image.Image) -> np.ndarray:
    return np.asarray(image.convert("L"), np.float32)


def drop_unreadable(image: Image.Image, key: dict) -> dict:
    """Moves letters without visible contrast, or outside the picture, to `ignore`."""
    gray, regions, ignore = brightness(image), [], list(key["ignore"])
    height, width = gray.shape
    for region in key["regions"]:
        kept = []
        for glyph in region["glyphs"]:
            left, top, right, bottom = (round(value) for value in glyph[1:5])
            patch = gray[max(0, top) : max(0, bottom), max(0, left) : max(0, right)]
            inside = left >= 0 and top >= 0 and right <= width and bottom <= height
            if inside and patch.size and np.percentile(patch, 96) - np.percentile(patch, 4) >= LEGIBLE:
                kept.append(glyph)
            else:
                ignore.append({"box": glyph[1:5], "reason": "wiped out by the damage"})
        if kept:
            text = region["text"] if len(kept) == len(region["glyphs"]) else "".join(glyph[0] for glyph in kept)
            regions.append(region | {"glyphs": kept, "text": text})
    return key | {"regions": regions, "ignore": ignore}


def photo(image: Image.Image, key: dict, random: np.random.Generator, tilt: float = 0.07) -> tuple[Image.Image, dict]:
    """A hand-held photo of a screen: tilted, with moire, glare, soft focus and grain."""
    width, height = image.size
    corners = np.array([[0, 0], [width, 0], [width, height], [0, height]], float)
    margin = np.array([width, height]) * 0.03
    inward = np.array([[1, 1], [-1, 1], [-1, -1], [1, -1]])
    target = corners + inward * (margin + random.random((4, 2)) * np.array([width, height]) * tilt)
    matrix = homography(corners, target)
    back = np.linalg.inv(matrix)
    desk = Image.new("RGB", image.size, tuple(int(value) for value in random.integers(40, 120, 3)))
    bent = image.transform(image.size, Image.Transform.PERSPECTIVE, tuple((back / back[2, 2]).ravel()[:8]), Image.Resampling.BICUBIC)
    mask = Image.new("L", image.size, 255).transform(image.size, Image.Transform.PERSPECTIVE, tuple((back / back[2, 2]).ravel()[:8]))
    bent = Image.composite(bent, desk, mask).filter(ImageFilter.GaussianBlur(random.uniform(0.4, 0.9)))
    light = np.asarray(bent, np.float32)
    y, x = np.mgrid[0:height, 0:width].astype(np.float32)
    # The screen's pixels against the camera's.
    angle, step = random.uniform(0.1, 0.5), random.uniform(5, 11)
    wave = np.sin((x * np.cos(angle) + y * np.sin(angle)) * 2 * np.pi / step + 3 * np.sin(y / random.uniform(90, 200)))
    light = light * (1 + random.uniform(0.03, 0.07) * wave)[..., None]
    for _ in range(2):
        cx, cy, reach = random.uniform(0, width), random.uniform(0, height), random.uniform(0.1, 0.22) * width
        light += (random.uniform(70, 170) * np.exp(-(((x - cx) / reach) ** 2 + ((y - cy) / (reach * 0.6)) ** 2)))[..., None]
    edge = ((x / width - 0.5) ** 2 + (y / height - 0.5) ** 2) * random.uniform(0.3, 0.8)
    light = light * (1 - edge)[..., None] * random.uniform([0.92, 0.94, 0.82], [1.06, 1.02, 1.0])
    light += random.normal(0, random.uniform(3, 7), (height, width, 1))
    return jpeg(Image.fromarray(np.clip(light, 0, 255).astype(np.uint8)), 82), move_key(key, matrix)


def remote(image: Image.Image, key: dict, random: np.random.Generator) -> tuple[Image.Image, dict]:
    """A remote desktop on a bad line: sent smaller, colors sent coarser, then stretched."""
    scale = random.uniform(0.62, 0.8)
    small = image.resize((round(image.width * scale), round(image.height * scale)), Image.Resampling.BILINEAR)
    return jpeg(small, int(random.integers(34, 55))).resize(image.size, Image.Resampling.BILINEAR), key


def video(image: Image.Image, key: dict, random: np.random.Generator) -> tuple[Image.Image, dict]:
    """A compressed video frame while the picture moves a little."""
    light = np.asarray(image, np.float32)
    steps = int(random.integers(2, 4))
    smeared = sum(np.roll(light, shift, axis=1) for shift in range(steps)) / steps
    shift = np.array([[1, 0, (steps - 1) / 2], [0, 1, 0], [0, 0, 1]], float)
    return jpeg(Image.fromarray(smeared.astype(np.uint8)), int(random.integers(22, 38))), move_key(key, shift)


def faded(image: Image.Image, key: dict, random: np.random.Generator) -> tuple[Image.Image, dict]:
    """A washed-out picture: night filters, bright sunlight, HDR shown wrongly."""
    low, high = random.uniform(60, 120), random.uniform(170, 235)
    light = low + np.asarray(image, np.float32) / 255 * (high - low)
    return Image.fromarray((light * random.uniform([0.95, 0.85, 0.65], [1, 1, 1])).astype(np.uint8)), key


KINDS = {"photo": photo, "remote": remote, "video": video, "faded": faded}


def spoil(kind: str, image: Image.Image, key: dict, seed: int) -> tuple[Image.Image, dict]:
    image, key = KINDS[kind](image.convert("RGB"), key, np.random.default_rng(seed))
    return image, drop_unreadable(image, key)
