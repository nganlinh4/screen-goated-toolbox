"""Checks what a preset day can check by itself, and shows the rest to a judge."""

from __future__ import annotations

import base64
import html
import json
import re
import urllib.error
import urllib.request
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

VIETNAMESE = re.compile(r"[ăâđêôơưàảãáạằẳẵắặầẩẫấậèẻẽéẹềểễếệìỉĩíịòỏõóọồổỗốộờởỡớợùủũúụừửữứựỳỷỹýỵ]", re.IGNORECASE)
HANGUL = re.compile(r"[가-힣]")
LETTER = re.compile(r"[^\W\d_]")
# A sentence about the answer instead of the answer.
PREAMBLE = re.compile(
    r"^\W*(here(’|')?s\b|here (is|are)\b|sure\b|certainly\b|of course\b|okay\b|dưới đây là|đây là (bản|nội dung|kết quả)|chắc chắn"
    r"|다음은|물론|아래는|this image|hình ảnh này|bức ảnh này|이 이미지)",
    re.IGNORECASE,
)
WHOLE_FENCE = re.compile(r"^\s*```")
LINK = re.compile(r"\](?:\(|: )(https?://[^\s)]+)")
Screenshot = Callable[..., str]


def language_share(text: str, language: str) -> float:
    """How much of the text is written in the language, by the letters only it uses."""
    prose = re.sub(r"```.*?```|`[^`]*`|https?://\S+", " ", text, flags=re.DOTALL)
    letters = len(LETTER.findall(prose)) or 1
    if language == "ko":
        return len(HANGUL.findall(prose)) / letters
    marked = len(VIETNAMESE.findall(prose)) / letters
    if language == "vi":
        return min(1.0, marked / 0.18)
    return 1.0 - max(min(1.0, marked / 0.18), len(HANGUL.findall(prose)) / letters)


def echoed_opening(found: re.Match[str], source: str) -> bool:
    """An opening word that is already the start of the input is not an added preamble."""
    if not source:
        return False
    source_found = PREAMBLE.search(source)
    return bool(source_found and source_found.group(0).strip().casefold() == found.group(0).strip().casefold())


def check_text(rules: dict, output: str, source: str = "") -> list[str]:
    problems = []
    if WHOLE_FENCE.search(output):
        problems.append("wrapped in a code fence")
    if (found := PREAMBLE.search(output)) and not echoed_opening(found, source):
        problems.append(f"starts with “{found.group(0).strip()}”")
    if (language := rules.get("language")) and (share := language_share(output, language)) < 0.4:
        problems.append(f"not in {language} ({share:.0%})")
    for wanted in rules.get("keeps", []):
        if not any(option in output for option in wanted.split("|")):
            problems.append(f"lost “{wanted.strip()}”")
    problems += [f"has “{unwanted}”" for unwanted in rules.get("avoids", []) if unwanted in output]
    if (limit := rules.get("max_words")) and (words := len(output.split())) > limit:
        problems.append(f"{words} words, not {limit}")
    if rules.get("table"):
        problems += check_table(output)
    return problems


def check_table(output: str) -> list[str]:
    rows = [line.strip() for line in output.splitlines() if line.strip().startswith("|")]
    if len(rows) < 3:
        return ["no table"]
    widths = {len(re.findall(r"(?<!\\)\|", row)) for row in rows}
    return ["rows with a different number of cells"] if len(widths) > 1 else []


def dead_link(url: str) -> str | None:
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    try:
        with urllib.request.urlopen(request, timeout=12):
            return None
    except urllib.error.HTTPError as error:
        # Sites that turn scripts away still open for a person.
        return url if error.code in (404, 410) else None
    except (OSError, ValueError):
        return url


def check_links(output: str) -> list[str]:
    links = sorted(set(LINK.findall(output)))
    if not links:
        return ["no links"]
    with ThreadPoolExecutor(8) as pool:
        return [f"dead link {url[:80]}" for url in pool.map(dead_link, links) if url]


def check_page(output: str, target: Path, screenshot: Screenshot) -> list[str]:
    page = target.with_suffix(".html")
    page.write_text(re.sub(r"^\s*```\w*\n|\n```\s*$", "", output), encoding="utf-8")
    log = screenshot(page.as_uri(), target, 960, 720, 4000)
    errors = re.findall(r'CONSOLE[^"]*"((?:Uncaught|Failed to load)[^"]*)"', log)
    problems = [f"page error: {error[:90]}" for error in sorted(set(errors))]
    return problems if target.is_file() else [*problems, "the page did not open"]


def step_source(cases: dict | None, case: dict, step: dict) -> str:
    if not cases:
        return ""
    if step["kind"] == "audio" and "speech" in case:
        return cases["speech"][case["speech"]][1]
    if step["step"] == 0 and "text" in case:
        return cases["texts"].get(case["text"], case["text"])
    return ""


def check_step(case: dict, step: dict, day: Path, screenshot: Screenshot, cases: dict | None = None) -> list[str]:
    rules = case.get("rules", {}).get(str(step["step"]), {})
    if step["kind"] == "input_adapter":
        return []
    output = step["output"] or ""
    if not output.strip():
        return ["no answer"]
    if rules.get("html"):
        problems = check_page(output, day / "pages" / f"{case['id']}-{step['step']}.png", screenshot)
        return problems + (["not in " + rules["language"]] if "language" in rules and not speaks(output, rules) else [])
    problems = check_text(rules, output, source=step_source(cases, case, step))
    return problems + (check_links(output) if rules.get("links") else [])


def speaks(page: str, rules: dict) -> bool:
    words = re.sub(r"<(script|style).*?</\1>|<[^>]+>", " ", page, flags=re.DOTALL)
    return language_share(words, rules["language"]) >= 0.4


def check_case_steps(
    case: dict, result: dict, day: Path, screenshot: Screenshot, cases: dict | None = None
) -> list[str]:
    """Validate all returned steps for one case against its rule-bearing steps.

    Requires at least one non-adapter answer step with nonblank content and
    verifies that every step index referenced in `case["rules"]` is present and
    not an `input_adapter`.
    """
    if "error" in result:
        return [result["error"]]
    steps = result.get("steps") or []
    if not steps:
        return ["no steps returned"]

    problems: list[str] = []
    by_index: dict[str, dict] = {}
    answer_steps = 0
    for step in steps:
        idx = str(step.get("step", ""))
        if idx in by_index:
            problems.append(f"step {idx}: duplicate step")
        else:
            by_index[idx] = step
        if step.get("kind") != "input_adapter":
            answer_steps += 1
            problems += [
                f"step {step['step']}: {problem}"
                for problem in check_step(case, step, day, screenshot, cases)
            ]

    if answer_steps == 0:
        problems.append("no answer step")

    for rule_key in sorted(case.get("rules", {}), key=lambda k: int(k)):
        matched = by_index.get(str(rule_key))
        if matched is None:
            problems.append(f"step {rule_key}: missing required step")
        elif matched.get("kind") == "input_adapter":
            problems.append(f"step {rule_key}: expected answer step, got input_adapter")

    return problems


def check(
    cases_list: list[dict], results: dict, day: Path, screenshot: Screenshot, cases: dict | None = None
) -> dict[str, list[str]]:
    (day / "pages").mkdir(exist_ok=True)

    def outcome(case: dict) -> list[str]:
        result = results[case["id"]]
        if "error" in result:
            return [result["error"]]
        problems = check_case_steps(case, result, day, screenshot, cases)
        for step in result.get("steps") or []:
            failed = [attempt for attempt in step.get("attempts", []) if attempt.get("error")]
            problems += [f"step {step['step']}: {a['model']} failed: {a['error'][:90]}" for a in failed]
        return problems

    with ThreadPoolExecutor(4) as pool:
        return dict(zip([case["id"] for case in cases_list], pool.map(outcome, cases_list)))


def shown_input(cases: dict, case: dict, found: tuple[str, Path] | None) -> str:
    if found and found[0] == "image":
        kind = "jpeg" if found[1].suffix == ".jpg" else "png"
        data = base64.b64encode(found[1].read_bytes()).decode()
        return f'<img src="data:image/{kind};base64,{data}">'
    text = cases["speech"][case["speech"]][1] if found else cases["texts"].get(case["text"], case["text"])
    return f"<pre>{html.escape(text)}</pre>"


def shown_step(case: dict, step: dict, earlier: dict | None, day: Path) -> str:
    models = " → ".join(attempt["model"] + (" ✗" if attempt["error"] else "") for attempt in step["attempts"])
    title = f"Step {step['step']} · {models or step['kind']} · {step['seconds']:.1f} s"
    picture = day / "pages" / f"{case['id']}-{step['step']}.png"
    output = html.escape(step["output"] or "")
    if picture.is_file():
        data = base64.b64encode(picture.read_bytes()).decode()
        output = f'<img src="data:image/png;base64,{data}"><details><summary>Code</summary><pre>{output}</pre></details>'
    else:
        output = f"<pre>{output}</pre>"
    before = html.escape((earlier or {}).get("output") or "")
    changed = before and before != html.escape(step["output"] or "")
    old = f"<details><summary>Before · {earlier['seconds']:.1f} s</summary><pre>{before}</pre></details>" if changed else ""
    return f"<h4>{html.escape(title)}</h4>{output}{old}"


STYLE = """
body{font:15px/1.5 system-ui,sans-serif;max-width:1280px;margin:24px auto;padding:0 16px;color:#1d2330;background:#fafbfc}
section{background:#fff;border:1px solid #dde2ea;border-radius:10px;padding:14px 18px;margin:16px 0}
.pair{display:grid;grid-template-columns:minmax(0,2fr) minmax(0,3fr);gap:20px}
pre{white-space:pre-wrap;overflow-wrap:anywhere;background:#f3f5f8;padding:10px;border-radius:8px;font:14px/1.5 system-ui}
img{max-width:100%;border:1px solid #dde2ea;border-radius:8px}h2{margin:0}h4{margin:12px 0 4px;color:#4b5670}
.bad{color:#b3261e}.verdict{font-weight:600}
@media(prefers-color-scheme:dark){body{background:#14171c;color:#e3e7ee}section{background:#1c2027;border-color:#333a45}
pre{background:#14171c}img{border-color:#333a45}h4{color:#a5b0c4}.bad{color:#ffb4ab}}
"""


def write_page(
    day: Path, cases: dict, chosen: list[dict], results: dict, before: dict, outcomes: dict, inputs: dict
) -> None:
    verdicts_path = day / "verdicts.json"
    verdicts = json.loads(verdicts_path.read_text(encoding="utf-8")) if verdicts_path.is_file() else {}
    parts = [f"<!doctype html><meta charset=utf-8><title>Preset day {html.escape(day.name)}</title><style>{STYLE}</style>"]
    parts.append(f"<h1>Preset day {html.escape(day.name)}</h1>")
    for case in chosen:
        result = results[case["id"]]
        earlier = {step["step"]: step for step in before.get(case["id"], {}).get("steps", [])}
        steps = "".join(shown_step(case, step, earlier.get(step["step"]), day) for step in result.get("steps", []))
        look_for = "".join(f"<li>{html.escape(point)}</li>" for point in case.get("look_for", []))
        problems = "".join(f"<li class=bad>{html.escape(problem)}</li>" for problem in outcomes[case["id"]])
        request = f"<p>The user asks: <b>{html.escape(case['request'])}</b></p>" if "request" in case else ""
        verdict = f"<p class=verdict>{html.escape(verdicts[case['id']])}</p>" if case["id"] in verdicts else ""
        parts.append(
            f"<section><h2>{html.escape(case['id'])}</h2><small>{html.escape(case['preset'])}</small>{verdict}"
            f"<ul>{problems}</ul><div class=pair><div>{shown_input(cases, case, inputs[case['id']])}{request}"
            f"<ul>{look_for}</ul></div><div>{steps}</div></div></section>"
        )
    (day / "report.html").write_text("\n".join(parts), encoding="utf-8")
