"""Score an OCR worker on the hard screens.

    python score.py [--worker EXE] [--models DIR] [--runtime DIR] [--repeat N] [--save NAME] [case ...]

missed    characters that no region covers, or whose region was never read
wrong     characters read incorrectly, among those that were read
invented  characters reported where the screen shows no text
guessed   characters reported for a script that no reader knows

Lines carry labels for what makes them hard, and the last table counts by label. A screen
with more lines than one capture may return is left out of the totals.
"""
from __future__ import annotations

import argparse
import json
import statistics
import unicodedata
from collections import Counter
from collections.abc import Iterable
from pathlib import Path
from typing import NamedTuple

from cases import KEYS, load_keys
from lab_paths import inputs_root
from worker import Capture, Worker

SAME = str.maketrans({"“": '"', "”": '"', "„": '"', "‘": "'", "’": "'", "′": "'", "″": '"', "—": "-", "–": "-", "−": "-", "―": "-", "·": "・", "•": "・", "～": "~", "〜": "~"})
# One letter to a reader of Arabic, Persian or Urdu, several to Unicode.
SAME |= str.maketrans({"ی": "ي", "ى": "ي", "ک": "ك", "ہ": "ه", "ە": "ه"})
SCRIPTS = ("LATIN", "CJK", "HIRAGANA", "KATAKANA", "HANGUL", "CYRILLIC", "ARABIC", "THAI", "DEVANAGARI", "TAMIL", "TELUGU", "GREEK")
WITHOUT_READER = ("HEBREW", "BENGALI", "GEORGIAN", "KHMER", "GUJARATI", "KANNADA", "MALAYALAM", "ETHIOPIC", "GURMUKHI", "SINHALA", "TIBETAN", "LAO", "MYANMAR", "ARMENIAN", "CHEROKEE", "TIFINAGH")


def plain(text: str) -> str:
    """Drop differences a translator never sees: width, quote style, spacing, kind of digits."""
    text = unicodedata.normalize("NFC", unicodedata.normalize("NFKC", text.translate(SAME)).translate(SAME))
    return "".join(str(unicodedata.decimal(c, c)) for c in text if not c.isspace() and unicodedata.category(c) != "Cf")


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


class Letter(NamedTuple):
    character: str
    script: str
    hard: tuple[str, ...]


class Tally:
    """Characters shown, missed and read wrongly, by script and by what makes their line hard."""

    def __init__(self) -> None:
        self.by_script: dict[str, list[int]] = {}
        self.by_hard: dict[str, list[int]] = {}

    def add(self, letter: Letter, column: int) -> None:
        for table, names in ((self.by_script, [letter.script]), (self.by_hard, letter.hard)):
            for name in names:
                table.setdefault(name, [0, 0, 0])[column] += 1

    def total(self, column: int) -> int:
        return sum(counts[column] for counts in self.by_script.values())


def letters(region: dict, graphemes: Iterable[str]) -> list[Letter]:
    return [Letter(c, group(grapheme), tuple(region.get("hard", ()))) for grapheme in graphemes for c in plain(grapheme)]


def in_reading_order(direction: str, quads: dict[int, list]) -> list[int]:
    """Rows from the top, each from the left; or columns from the right, each from the top."""
    def place(region_id: int) -> tuple[float, float, float]:
        xs, ys = zip(*quads[region_id])
        x, y, wide, high = sum(xs) / 4, sum(ys) / 4, max(xs) - min(xs), max(ys) - min(ys)
        return (-x, y, wide) if direction.startswith("vertical") else (y, x, high)

    rows: list[list[int]] = []
    for region_id in sorted(quads, key=lambda i: place(i)[0]):
        across, _, size = place(region_id)
        if rows and across - place(rows[-1][0])[0] < size / 2:
            rows[-1].append(region_id)
        else:
            rows.append([region_id])
    return [region_id for row in rows for region_id in sorted(row, key=lambda i: place(i)[1])]


def score(key: dict, result: Capture) -> dict:
    quads = {region["id"]: [tuple(p) for p in region["quad"]] for region in result.regions}
    readings = {region_id: plain(text) for region_id, text in result.readings.items() if text}
    owned: dict[int, list[Letter]] = {region_id: [] for region_id in quads}
    tally, lines, used = Tally(), [], set()

    def owner(x: float, y: float) -> int | None:
        hits = [region_id for region_id, quad in quads.items() if inside(quad, x, y)]
        return min(hits, key=lambda region_id: distance(quads[region_id], x, y), default=None)

    for region in key["regions"]:
        if "glyphs" not in region:
            # A reviewed photo has boxes of whole lines only.
            left, top, right, bottom = region["box"]
            mine = [i for i, q in quads.items() if left - 4 <= sum(p[0] for p in q) / 4 <= right + 4 and top - 4 <= sum(p[1] for p in q) / 4 <= bottom + 4]
            mine = in_reading_order(region.get("direction", "horizontal-lr"), {i: quads[i] for i in mine})
            used.update(mine)
            lines.append((letters(region, region["text"]), "".join(readings.get(i, "") for i in mine), 0))
            continue
        for character, left, top, right, bottom in region["glyphs"]:
            region_id = owner((left + right) / 2, (top + bottom) / 2)
            for letter in letters(region, [character]):
                if region_id is None:
                    lines.append(([letter], "", 0))
                else:
                    owned[region_id].append(letter)
    spare = Counter()
    for zone in key["ignore"]:
        left, top, right, bottom = zone["box"]
        region_id = owner((left + right) / 2, (top + bottom) / 2)
        if region_id is not None:
            spare[region_id] += 1
    surplus = invented = guessed = 0
    zones = [zone["box"] for zone in key["ignore"]]
    for region_id, quad in quads.items():
        read = readings.get(region_id, "")
        if owned[region_id]:
            lines.append((owned[region_id], read, spare[region_id]))
        elif region_id not in used:
            x, y = sum(p[0] for p in quad) / 4, sum(p[1] for p in quad) / 4
            if key["truth"] == "constructed" and not any(z[0] <= x <= z[2] and z[1] <= y <= z[3] for z in zones):
                invented += len(read)
    mistakes = []
    for shown, read, spares in lines:
        known = [letter for letter in shown if letter.script not in WITHOUT_READER]
        for letter in known:
            tally.add(letter, 0)
        if not read:
            for letter in known:
                tally.add(letter, 1)
            continue
        if not known:
            # Leaving a script alone that nobody here can read is right; a guess is not.
            guessed += len(read)
        if len(known) < len(shown):
            continue
        positions, extra = wrong_at("".join(letter.character for letter in shown), read, spares)
        surplus += extra
        for position in positions:
            tally.add(shown[position], 2)
        if positions:
            mistakes.append(["".join(letter.character for letter in shown), read])
    return {
        "characters": tally.total(0), "missed": tally.total(1), "wrong": tally.total(2),
        "surplus": surplus, "invented": invented, "guessed": guessed, "regions": len(quads),
        "by_script": tally.by_script, "by_hard": tally.by_hard, "mistakes": mistakes,
    }


def line(name: str, record: dict) -> str:
    read = max(1, record["characters"] - record["missed"])
    return (
        f"{name:26} {record['characters']:6} chars  missed {record['missed'] / max(1, record['characters']):6.1%}  "
        f"wrong {record['wrong'] / read:6.1%}  invented {record['invented']:4}  {record['total_ms']:6.0f} ms"
    )


def table(records: list[dict], field: str) -> None:
    rows: dict[str, list[int]] = {}
    for record in records:
        for name, counts in record[field].items():
            rows[name] = [a + b for a, b in zip(rows.get(name, [0, 0, 0]), counts)]
    for name, (count, missed, wrong) in sorted(rows.items(), key=lambda item: -item[1][0]):
        print(f"  {name:20} {count:6}  missed {missed / count:6.1%}  wrong {wrong / max(1, count - missed):6.1%}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("cases", nargs="*")
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--save")
    options = parser.parse_args()
    keys = [key for key in load_keys() if not options.cases or key["name"] in options.cases]
    records = {}
    with Worker(options.worker, options.models, options.runtime) as worker:
        print(f"ready in {worker.ready_ms:.0f} ms")
        for key in keys:
            image = (inputs_root() / key["case"] / "source.jpg").read_bytes()
            results = [worker.capture(image) for _ in range(options.repeat)]
            error = results[-1].error
            record = score(key, Capture() if error else results[-1]) | ({"error": error} if error else {})
            record["total_ms"] = statistics.median(result.total_ms for result in results)
            record["first_ms"] = statistics.median(result.first_ms or 0 for result in results)
            records[key["name"]] = record
            print(line(key["name"], record), error or "", flush=True)
            if "limit" in key:
                shown, missed, wrong = record["by_hard"].get("sentence", [1, 1, 0])
                fine = not error and record["regions"] <= key["limit"] and missed == 0 and wrong <= shown * 0.02
                print(f"  returned {record['regions']} of at most {key['limit']} lines, sentences kept: {'PASS' if fine else 'FAIL'}")
    counted = [records[key["name"]] for key in keys if "limit" not in key]
    print(line("all", {field: sum(r[field] for r in counted) for field in ("characters", "missed", "wrong", "invented", "total_ms")}))
    table(counted, "by_script")
    print("What makes a line hard:")
    table(counted, "by_hard")
    if options.save:
        folder = KEYS / "results"
        folder.mkdir(exist_ok=True)
        (folder / f"{options.save}.json").write_text(json.dumps(records, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
