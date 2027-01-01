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
# Real pictures, kept because each shows something that no constructed screen does.
REAL_PICTURES = {
    "case-03": "korean-comic",
    "case-04": "vertical-chinese-comic",
    "case-06": "korean-english-search",
    "case-08": "soviet-book-cover",
    "case-11": "old-chinese-poster",
    "case-12": "embroidered-banner",
    "case-13": "japanese-advert",
    "case-14": "dim-comment",
}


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


def real_picture(path: Path, name: str) -> dict:
    """A key reviewed by eye, with boxes of whole lines. Doubtful lines are ignored areas."""
    key = json.loads(path.read_text(encoding="utf-8"))
    doubtful = [region for region in key["regions"] if region.get("status") == "review"]
    regions = [region | {"hard": ["real-picture"] + ["right-to-left-sign"] * (region.get("direction") == "horizontal-rl")} for region in key["regions"] if region not in doubtful]
    ignore = key["ignore"] + [{"box": region["box"], "reason": region["note"]} for region in doubtful]
    return key | {"name": name, "truth": "reviewed", "regions": regions, "ignore": ignore}


def load_keys() -> list[dict]:
    real = [real_picture(KEYS.parent / f"{case}.json", name) for case, name in REAL_PICTURES.items()]
    return real + [json.loads(path.read_text(encoding="utf-8")) for path in sorted(KEYS.glob("case-*.json"))]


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
