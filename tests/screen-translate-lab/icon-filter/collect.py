"""python collect.py SPLIT...: labels every region the installed reader finds on new practice screens."""

import json
import sys
import time

from common import LAB
from worker import Worker


def center(box):
    return (box[0] + box[2]) / 2, (box[1] + box[3]) / 2


def inside(point, box):
    return box[0] <= point[0] <= box[2] and box[1] <= point[1] <= box[3]


def label(quad, truth, scale):
    xs, ys = [p[0] for p in quad], [p[1] for p in quad]
    box = (min(xs), min(ys), max(xs), max(ys))
    letters = "".join(c for c, *b in truth["letters"] if inside(center([v * scale for v in b]), box))
    icons = sum(inside(center([v * scale for v in b]), box) for b in truth["icons"])
    return letters, icons


def boxes(reader, image):
    """Where the text is, without waiting for the reading of it."""
    reader._last_id += 1
    reader._send(reader._last_id, 2, image)
    regions = []
    while True:
        event = reader._read()
        if event["type"] == "Geometry":
            regions = event["regions"]
            reader._send(reader._last_id, 3, b"")
        elif event["type"] != "Reading":
            return regions


def collect(reader, split):
    started, known = time.time(), LAB / f"regions-{split}.json"
    rows = json.loads(known.read_text(encoding="utf-8")) if known.is_file() else []
    done = {row["sheet"] for row in rows}
    for image in sorted((LAB / "sheets" / split).glob("*.img")):
        if image.stem in done:
            continue
        truth = json.loads(image.with_suffix(".json").read_text(encoding="utf-8"))
        for region in boxes(reader, image.read_bytes()):
            letters, icons = label(region["quad"], truth, truth["scale"])
            rows.append({"sheet": image.stem, "quad": region["quad"], "letters": letters, "icons": icons})
    known.write_text(json.dumps(rows, ensure_ascii=False), encoding="utf-8")
    print(split, len(rows), "regions in", round(time.time() - started), "s", flush=True)


if __name__ == "__main__":
    with Worker() as installed:
        for name in sys.argv[1:]:
            collect(installed, name)
