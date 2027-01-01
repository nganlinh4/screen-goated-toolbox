"""python patches.py SPLIT: cuts the two views the classifier sees, the shape itself and its surroundings."""

import json
import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from common import LAB
from PIL import Image

SIDE, POINTS, AROUND, LONGEST = 32, 3, 5.0, 2.2


def views(gray, centers, sides):
    """Averages 3x3 bilinear points per output pixel. The worker does the same."""
    h, w = gray.shape
    steps = (np.arange(SIDE * POINTS) + 0.5) / (SIDE * POINTS) - 0.5
    xs = np.clip(centers[:, 0, None] + steps * sides[:, None] - 0.5, 0, w - 1)
    ys = np.clip(centers[:, 1, None] + steps * sides[:, None] - 0.5, 0, h - 1)
    x0, y0 = np.minimum(xs.astype(int), max(w - 2, 0)), np.minimum(ys.astype(int), max(h - 2, 0))
    fx, fy = (xs - x0)[:, None, :], (ys - y0)[:, :, None]
    at = lambda dy, dx: gray[np.minimum(y0 + dy, h - 1)[:, :, None], np.minimum(x0 + dx, w - 1)[:, None, :]]
    top, low = at(0, 0) * (1 - fx) + at(0, 1) * fx, at(1, 0) * (1 - fx) + at(1, 1) * fx
    return (top * (1 - fy) + low * fy).reshape(len(centers), SIDE, POINTS, SIDE, POINTS).mean((2, 4))


def geometry(quads):
    q = np.asarray(quads, float)
    edge = lambda a, b: np.hypot(*(q[:, a] - q[:, b]).T)
    return q.mean(1), np.maximum(edge(0, 1), edge(3, 2)), np.maximum(edge(0, 3), edge(1, 2))


def gray_of(image):
    return np.asarray(image.convert("RGB"), np.float64) @ [0.299, 0.587, 0.114]


def both_views(gray, quads, jitter=None):
    centers, w, h = geometry(quads)
    side = np.maximum(w, h)
    if jitter is not None:
        centers = centers + (jitter.random(centers.shape) - 0.5) * side[:, None] * 0.16
        side = side * (1 + (jitter.random(side.shape) - 0.5) * 0.25)
    return np.stack([views(gray, centers, side), views(gray, centers, side * AROUND)], 1)


def compact(quads):
    _, w, h = geometry(quads)
    return np.maximum(w, h) <= LONGEST * np.maximum(np.minimum(w, h), 1)


def one(job):
    split, name, rows, seed = job
    image = Image.open(LAB / "sheets" / split / f"{name}.img").convert("RGB")
    rng = np.random.default_rng(seed)
    quads = np.array([r["quad"] for r in rows])
    out = [both_views(gray_of(image), quads)]
    if split == "learn":
        out.append(both_views(gray_of(image), quads, rng))
        scale = rng.uniform(0.55, 1.4)
        small = image.resize(
            (round(image.width * scale), round(image.height * scale)), Image.Resampling.BILINEAR
        )
        out.append(both_views(gray_of(small), quads * scale, rng))
    return np.concatenate(out).round().astype(np.uint8), rows * len(out)


if __name__ == "__main__":
    split = sys.argv[1]
    groups = {}
    parts_done = sorted(LAB.glob(f"patches-{split}*.npz"))
    done = set().union(*(set(np.load(p)["sheet"].tolist()) for p in parts_done))
    for row in json.loads((LAB / f"regions-{split}.json").read_text(encoding="utf-8")):
        if row["sheet"] not in done and bool(row["letters"]) != bool(row["icons"]):
            groups.setdefault(row["sheet"], []).append(row)
    jobs = []
    for i, (name, rows) in enumerate(sorted(groups.items())):
        keep = compact([r["quad"] for r in rows])
        rows = [r for r, k in zip(rows, keep) if k]
        if rows:
            jobs.append((split, name, rows, i))
    with ProcessPoolExecutor(6) as pool:
        parts = list(pool.map(one, jobs, chunksize=4))
    data = np.concatenate([p[0] for p in parts])
    rows = [r for p in parts for r in p[1]]
    np.savez(
        LAB / f"patches-{split}-{len(parts_done)}.npz",
        data=data,
        icon=np.array([r["icons"] > 0 for r in rows]),
        letters=np.array([r["letters"] for r in rows]),
        sheet=np.array([r["sheet"] for r in rows]),
        quad=np.array([r["quad"] for r in rows]),
    )
    print(split, data.shape, "icons", sum(r["icons"] > 0 for r in rows))
