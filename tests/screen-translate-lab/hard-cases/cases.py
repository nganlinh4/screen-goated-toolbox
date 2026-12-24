"""Shared writer for benchmark cases: one source image plus its answer key."""
from __future__ import annotations

import json
import sys
from pathlib import Path

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from lab_paths import artifact_root, inputs_root  # noqa: E402

KEYS = artifact_root() / "ground-truth" / "hard"
FIRST_NUMBER = 16


def number_for(name: str) -> int:
    """Keep a case's number once assigned, so review notes stay attached to it."""
    index = KEYS / "index.json"
    known = json.loads(index.read_text(encoding="utf-8")) if index.is_file() else {}
    if name not in known:
        known[name] = max(known.values(), default=FIRST_NUMBER - 1) + 1
        if known[name] > 99:
            raise RuntimeError("The viewer accepts case numbers up to 99")
        KEYS.mkdir(parents=True, exist_ok=True)
        index.write_text(json.dumps(known, indent=1), encoding="utf-8")
    return known[name]


def write_case(name: str, image: Image.Image, key: dict) -> str:
    """Store the image and key. `regions` need text; glyph boxes make scoring exact."""
    case = f"case-{number_for(name):02d}"
    folder = inputs_root() / case
    folder.mkdir(parents=True, exist_ok=True)
    image.convert("RGB").save(folder / "source.jpg", quality=97, subsampling=0)
    width, height = image.size

    def fit(box):
        left, top, right, bottom = box
        return [max(0, int(left)), max(0, int(top)), min(width, int(right + 0.999)), min(height, int(bottom + 0.999))]

    for region in key.get("regions", []):
        glyphs = region.get("glyphs")
        if glyphs and "box" not in region:
            region["box"] = [f(g[i] for g in glyphs) for i, f in ((1, min), (2, min), (3, max), (4, max))]
        region["box"] = fit(region["box"])
        if glyphs:
            region["glyphs"] = [[g[0], *(round(v, 1) for v in g[1:5])] for g in glyphs]
    for zone in key.get("ignore", []):
        zone["box"] = fit(zone["box"])
    record = {"case": case, "name": name, "image_size": [width, height], **key}
    KEYS.mkdir(parents=True, exist_ok=True)
    (KEYS / f"{case}.json").write_text(json.dumps(record, ensure_ascii=False), encoding="utf-8")
    return case
