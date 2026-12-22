"""Read benchmark-day evidence: attempts, blind review, scores, and proposals."""

from __future__ import annotations

import hashlib
import json
import statistics
from collections import Counter, defaultdict
from pathlib import Path

SCREEN_TRANSLATE_SUITE = "screen-translate-structured-text-v2"
REVIEW_VERSION = 2
MINIMUM_RETURNED = 8


def read_jsonl(path: Path) -> list[dict]:
    """Rows written so far; a run in progress may end in a partial line."""
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    return rows


def fragment_files(day: Path) -> list[Path]:
    """Fragments in merge order: first runs, then recoveries by number."""
    files = [path for path in day.glob("*/attempts.jsonl") if path.parent.name != "complete"]
    return sorted(files, key=lambda path: (recovery_number(path.parent.name), path.parent.name))


def recovery_number(name: str) -> int:
    parts = name.split("-")
    return int(parts[1]) if parts[0] == "recovery" and parts[1].isdigit() else 0


def load_attempts(day: Path) -> list[dict]:
    """The logical run. A failed recovery never hides an earlier success."""
    merged: dict[tuple, dict] = {}
    for path in fragment_files(day):
        for row in read_jsonl(path):
            key = tuple(row[name] for name in ("suite", "model_id", "case_id", "round"))
            if row["status"] == "success" or merged.get(key, {}).get("status") != "success":
                merged[key] = row
    return list(merged.values())


def tries(day: Path) -> Counter:
    """Every call the day made, so recovery cannot hide an unreliable endpoint."""
    return Counter(
        (row["model_id"], row["suite"]) for path in fragment_files(day) for row in read_jsonl(path)
    )


def answer_key(attempt: dict) -> str:
    """Identical answers to one case share a judgment and hide the model."""
    payload = [attempt[name] for name in ("case_id", "response", "reference", "rubric")]
    return hashlib.sha256(json.dumps(payload, ensure_ascii=False).encode()).hexdigest()[:12]


def needs_review(attempt: dict) -> bool:
    return attempt["manual_review_required"] and attempt["status"] == "success"


def read_judgments(day: Path) -> dict[str, tuple[str, str]]:
    """Tab-separated `key, rubric bits, note` lines from judgments-*.tsv."""
    judgments: dict[str, tuple[str, str]] = {}
    for path in sorted(day.glob("judgments-*.tsv")):
        for line in path.read_text(encoding="utf-8-sig").splitlines():
            if not line or line.startswith("#"):
                continue
            key, bits, *note = line.split("\t")
            if key in judgments:
                raise ValueError(f"duplicate judgment {key} in {path.name}")
            if not bits or bits.strip("01"):
                raise ValueError(f"judgment {key} has invalid rubric bits {bits!r}")
            judgments[key] = (bits, note[0] if note else "")
    return judgments


def verdict(bits: str) -> str:
    if "0" not in bits:
        return "pass"
    return "partial" if "1" in bits else "fail"


def write_packets(day: Path, attempts: list[dict], cases: dict[str, dict]) -> dict[str, int]:
    """One blind packet per case holding every answer not judged yet."""
    judged = read_judgments(day)
    pending: dict[str, dict[str, dict]] = defaultdict(dict)
    for attempt in filter(needs_review, attempts):
        key = answer_key(attempt)
        if key not in judged:
            pending[attempt["case_id"]][key] = attempt
    folder = day / "packets"
    folder.mkdir(parents=True, exist_ok=True)
    for stale in folder.glob("*.md"):
        stale.unlink()
    for case_id, answers in pending.items():
        text = packet(case_id, cases.get(case_id, {}), answers)
        (folder / f"{case_id}.md").write_text(text, encoding="utf-8")
    return {case_id: len(answers) for case_id, answers in sorted(pending.items())}


def packet(case_id: str, case: dict, answers: dict[str, dict]) -> str:
    first = next(iter(answers.values()))
    lines = [f"# {case_id}", ""]
    if "regions" in case:
        lines += [f"{i}. {region['source_text']}" for i, region in enumerate(case["regions"])]
    else:
        lines += [case.get("instruction", ""), "", case.get("input", ""), "", "Reference:", first["reference"]]
    lines += ["", "Rubric bits, in order:"]
    lines += [f"{i}. {item}" for i, item in enumerate(first["rubric"], start=1)]
    for key, attempt in sorted(answers.items()):
        lines += ["", f"## {key}", readable_answer(attempt["response"])]
    return "\n".join(lines) + "\n"


def readable_answer(response: str) -> str:
    """Structured screen translations read better as numbered lines."""
    try:
        regions = json.loads(response)["translations"]
        return "\n".join(f"{key}. {regions[key]}" for key in sorted(regions, key=int))
    except (ValueError, KeyError, TypeError):
        return response


def build_reviews(day: Path, attempts: list[dict], reviewer: str) -> dict:
    judged = read_judgments(day)
    reviews, missing = [], 0
    for attempt in filter(needs_review, attempts):
        judgment = judged.get(answer_key(attempt))
        if judgment is None:
            missing += 1
            continue
        bits, note = judgment
        if len(bits) != len(attempt["rubric"]):
            raise ValueError(f"{answer_key(attempt)} needs {len(attempt['rubric'])} rubric bits")
        context = ("suite", "model_id", "round", "case_id", "response", "reference", "rubric")
        reviews.append(
            {name: attempt[name] for name in context}
            | {"verdict": verdict(bits), "rubric_checks": [bit == "1" for bit in bits], "notes": note}
        )
    if missing:
        raise ValueError(f"{missing} successful answers have no judgment yet")
    return {"version": REVIEW_VERSION, "reviewer": reviewer, "reviews": reviews}


def small_image(attempt: dict, max_edge: int) -> bool:
    details = attempt["details"]
    edge = max(details.get("input_image_width", 0), details.get("input_image_height", 0))
    return 0 < edge <= max_edge


def quality(attempt: dict, judged: dict[str, tuple[str, str]]) -> float | None:
    if not attempt["manual_review_required"]:
        return attempt["score"]
    bits = judged.get(answer_key(attempt), ("", ""))[0]
    return bits.count("1") / len(bits) if bits else None


def scoreboard(day: Path, attempts: list[dict], policy: dict) -> list[dict]:
    judged = read_judgments(day)
    tried = tries(day)
    groups: dict[tuple[str, str], list[dict]] = defaultdict(list)
    for attempt in attempts:
        groups[attempt["model_id"], attempt["suite"]].append(attempt)
    board = []
    for (model_id, suite), rows in sorted(groups.items()):
        good = [row for row in rows if row["status"] == "success"]
        timed = good
        if suite in {"ocr", "coordinate"}:
            timed = [row for row in good if small_image(row, policy["vision_representative_max_edge_px"])]
        scores = [score for row in good if (score := quality(row, judged)) is not None]
        errors = Counter((row["error"] or row["status"]).split("\n")[0][:80] for row in rows if row not in good)
        board.append(
            {
                "model_id": model_id,
                "suite": suite,
                "returned": len(good),
                "attempts": len(rows),
                "tries": tried[model_id, suite] or len(rows),
                "quality": round(statistics.mean(scores), 3) if scores else None,
                "scored": len(scores),
                "strict": sum(bool(row["strict_pass"]) for row in good),
                "timed": len(timed),
                "median_ms": round(statistics.median(row["latency_ms"] for row in timed)) if timed else None,
                "errors": dict(errors),
            }
        )
    return board


def timing_proposals(board: list[dict], catalog: dict, policy: dict, source: str) -> list[dict]:
    """Enabled rows whose median moved further than day-to-day noise explains."""
    rows = {row["id"]: row for row in catalog["models"]}
    proposals = []
    for entry in board:
        row = rows.get(entry["model_id"])
        suite = entry["suite"]
        if not row or not row["enabled"] or suite not in {"text", "ocr"}:
            continue
        needed = policy["minimum_representative_cases_per_vision_suite"] if suite == "ocr" else 1
        if entry["returned"] < MINIMUM_RETURNED or entry["timed"] < needed:
            continue
        if entry["scored"] < entry["returned"]:
            continue
        before, after = row["typical_latency_ms"], entry["median_ms"]
        ratio = max(before, after) / min(before, after)
        proposals.append(
            {
                "model_id": entry["model_id"],
                "before": before,
                "after": after,
                "ratio": round(ratio, 2),
                "apply": ratio >= policy["minimum_timing_change_ratio"],
                "source": f"{source}:{'text' if suite == 'text' else 'ocr-small-1024'}",
            }
        )
    return proposals


def case_health(attempts: list[dict], judged: dict[str, tuple[str, str]], suite: str) -> list[dict]:
    """Does each case still separate models?

    `spread` near zero means a saturated case. Negative `discrimination` means
    better models score worse on it, which points at the reference or scoring.
    """
    by_model: dict[str, dict[str, float]] = defaultdict(dict)
    for attempt in attempts:
        if attempt["suite"] == suite and attempt["status"] == "success":
            score = quality(attempt, judged)
            if score is not None:
                by_model[attempt["model_id"]][attempt["case_id"]] = score
    complete = [scores for scores in by_model.values() if len(scores) >= MINIMUM_RETURNED]
    report = []
    for case_id in sorted({case_id for scores in complete for case_id in scores}):
        pairs = [
            (scores[case_id], statistics.mean(value for other, value in scores.items() if other != case_id))
            for scores in complete
            if case_id in scores
        ]
        values = [value for value, _ in pairs]
        report.append(
            {
                "case_id": case_id,
                "models": len(pairs),
                "mean": round(statistics.mean(values), 3),
                "spread": round(statistics.pstdev(values), 3),
                "discrimination": correlation(pairs),
            }
        )
    return report


def correlation(pairs: list[tuple[float, float]]) -> float | None:
    if len(pairs) < 3:
        return None
    left, right = zip(*pairs)
    if statistics.pstdev(left) == 0 or statistics.pstdev(right) == 0:
        return None
    return round(statistics.correlation(left, right), 2)
