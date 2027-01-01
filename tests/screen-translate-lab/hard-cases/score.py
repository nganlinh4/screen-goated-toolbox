"""Score an OCR worker on the hard screens.

    python score.py [--worker EXE] [--models DIR] [--runtime DIR] [--repeat N] [--save NAME] [case ...]

missed    characters that no region covers, or whose region was never read
wrong     characters read incorrectly, among those that were read
invented  characters reported where the screen shows no text
"""
from __future__ import annotations

import argparse
import json
import statistics
import unicodedata
from collections import Counter
from pathlib import Path

from cases import KEYS
from lab_paths import inputs_root
from worker import Capture, Worker

SAME = str.maketrans({"“": '"', "”": '"', "„": '"', "‘": "'", "’": "'", "′": "'", "″": '"', "—": "-", "–": "-", "−": "-", "―": "-", "·": "・", "•": "・", "～": "~", "〜": "~"})
SCRIPTS = ("LATIN", "CJK", "HIRAGANA", "KATAKANA", "HANGUL", "CYRILLIC", "ARABIC", "THAI", "DEVANAGARI", "TAMIL", "TELUGU")
WITHOUT_READER = ("HEBREW", "BENGALI", "GEORGIAN", "KHMER")


def plain(text: str) -> str:
    """Drop differences a translator never sees: width, quote style, spacing."""
    text = unicodedata.normalize("NFC", unicodedata.normalize("NFKC", text.translate(SAME)).translate(SAME))
    return "".join(c for c in text if not c.isspace() and unicodedata.category(c) != "Cf")


def group(character: str) -> str:
    if ord(character[0]) > 0x7F and len(unicodedata.normalize("NFD", character)) > 1 and unicodedata.name(character[0], "").startswith("LATIN"):
        return "ACCENTED LATIN"
    name = unicodedata.name(character[0], "")
    return next((s for s in SCRIPTS + WITHOUT_READER if name.startswith(s)), "DIGIT" if character[0].isdigit() else "OTHER")


def wrong_at(truth: str, read: str, spare: int) -> tuple[list[int], int]:
    """Align both texts. Returns the wrong truth positions and the surplus characters."""
    rows = [list(range(len(read) + 1))]
    for i, expected in enumerate(truth, 1):
        row, above = [i], rows[-1]
        for j, actual in enumerate(read, 1):
            row.append(min(row[-1] + 1, above[j] + 1, above[j - 1] + (expected != actual)))
        rows.append(row)
    i, j, wrong, surplus = len(truth), len(read), [], 0
    while i or j:
        if i and j and rows[i][j] == rows[i - 1][j - 1] + (truth[i - 1] != read[j - 1]):
            i, j = i - 1, j - 1
            if truth[i] != read[j]:
                wrong.append(i)
        elif i and rows[i][j] == rows[i - 1][j] + 1:
            i -= 1
            wrong.append(i)
        else:
            j -= 1
            surplus += 1
    return wrong, max(0, surplus - spare)


def inside(quad: list, x: float, y: float) -> bool:
    turns = [(bx - ax) * (y - ay) - (by - ay) * (x - ax) for (ax, ay), (bx, by) in zip(quad, quad[1:] + quad[:1])]
    return all(t >= 0 for t in turns) or all(t <= 0 for t in turns)


def distance(quad: list, x: float, y: float) -> float:
    """Distance to the region's long centre line, so the closest line of text wins."""
    (ax, ay), (bx, by), (cx, cy), (dx, dy) = quad
    if (bx - ax) ** 2 + (by - ay) ** 2 >= (cx - bx) ** 2 + (cy - by) ** 2:
        p, q = ((ax + dx) / 2, (ay + dy) / 2), ((bx + cx) / 2, (by + cy) / 2)
    else:
        p, q = ((ax + bx) / 2, (ay + by) / 2), ((cx + dx) / 2, (cy + dy) / 2)
    length = max(1e-6, ((q[0] - p[0]) ** 2 + (q[1] - p[1]) ** 2) ** 0.5)
    return abs((q[0] - p[0]) * (p[1] - y) - (p[0] - x) * (q[1] - p[1])) / length


def score(key: dict, result: Capture) -> dict:
    quads = {region["id"]: [tuple(p) for p in region["quad"]] for region in result.regions}
    owned: dict[int, list] = {region_id: [] for region_id in quads}

    def owner(x: float, y: float) -> int | None:
        hits = [region_id for region_id, quad in quads.items() if inside(quad, x, y)]
        return min(hits, key=lambda region_id: distance(quads[region_id], x, y), default=None)

    total, missed, wrong, unsupported = Counter(), Counter(), Counter(), Counter()
    for order, region in enumerate(key["regions"]):
        for character, left, top, right, bottom in region["glyphs"]:
            text = plain(character)
            if not text:
                continue
            script = group(character)
            if script in WITHOUT_READER:
                unsupported["shown"] += len(text)
            else:
                total[script] += len(text)
            region_id = owner((left + right) / 2, (top + bottom) / 2)
            if region_id is None or not result.readings.get(region_id):
                (unsupported if script in WITHOUT_READER else missed)[script] += len(text)
            else:
                owned[region_id].append((order, text, script))
    spare = Counter()
    for zone in key["ignore"]:
        left, top, right, bottom = zone["box"]
        region_id = owner((left + right) / 2, (top + bottom) / 2)
        if region_id is not None:
            spare[region_id] += 1
    surplus = invented = 0
    mistakes = []
    zones = [zone["box"] for zone in key["ignore"]]
    for region_id, quad in quads.items():
        read = plain(result.readings.get(region_id, ""))
        parts = owned[region_id]
        if not parts:
            x, y = sum(p[0] for p in quad) / 4, sum(p[1] for p in quad) / 4
            if key["truth"] == "constructed" and not any(z[0] <= x <= z[2] and z[1] <= y <= z[3] for z in zones):
                invented += len(read)
            continue
        truth = "".join(text for _, text, _ in parts)
        scripts = [script for _, text, script in parts for _ in text]
        if any(script in WITHOUT_READER for script in scripts):
            continue
        positions, extra = wrong_at(truth, read, spare[region_id])
        surplus += extra
        for position in positions:
            wrong[scripts[position]] += 1
        if positions:
            mistakes.append([truth, read])
    return {
        "characters": sum(total.values()), "missed": sum(missed.values()), "wrong": sum(wrong.values()),
        "surplus": surplus, "invented": invented, "regions": len(quads),
        "by_script": {s: [total[s], missed[s], wrong[s]] for s in sorted(total)}, "mistakes": mistakes,
    }


def line(name: str, record: dict) -> str:
    read = max(1, record["characters"] - record["missed"])
    return (
        f"{name:26} {record['characters']:6} chars  missed {record['missed'] / max(1, record['characters']):6.1%}  "
        f"wrong {record['wrong'] / read:6.1%}  invented {record['invented']:4}  {record['total_ms']:6.0f} ms"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("cases", nargs="*")
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--save")
    options = parser.parse_args()
    keys = [json.loads(path.read_text(encoding="utf-8")) for path in sorted(KEYS.glob("case-*.json"))]
    keys = [key for key in keys if not options.cases or key["name"] in options.cases]
    records = {}
    with Worker(options.worker, options.models, options.runtime) as worker:
        print(f"ready in {worker.ready_ms:.0f} ms")
        for key in keys:
            image = (inputs_root() / key["case"] / "source.jpg").read_bytes()
            results = [worker.capture(image) for _ in range(options.repeat)]
            record = score(key, results[-1]) if not results[-1].error else {
                "characters": sum(len(plain(g[0])) for r in key["regions"] for g in r["glyphs"]),
                "wrong": 0, "surplus": 0, "invented": 0, "regions": 0, "by_script": {}, "mistakes": [],
            }
            if results[-1].error:
                record |= {"missed": record["characters"], "error": results[-1].error}
            record["total_ms"] = statistics.median(result.total_ms for result in results)
            record["first_ms"] = statistics.median(result.first_ms or 0 for result in results)
            records[key["name"]] = record
            print(line(key["name"], record), record.get("error", ""), flush=True)
    whole = {field: sum(r[field] for r in records.values()) for field in ("characters", "missed", "wrong", "invented", "total_ms")}
    print(line("all", whole))
    scripts: dict[str, list] = {}
    for record in records.values():
        for script, counts in record["by_script"].items():
            scripts[script] = [a + b for a, b in zip(scripts.get(script, [0, 0, 0]), counts)]
    for script, (count, missed, wrong) in sorted(scripts.items(), key=lambda item: -item[1][0]):
        print(f"  {script:16} {count:6}  missed {missed / count:6.1%}  wrong {wrong / max(1, count - missed):6.1%}")
    if options.save:
        folder = KEYS / "results"
        folder.mkdir(exist_ok=True)
        (folder / f"{options.save}.json").write_text(json.dumps(records, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
