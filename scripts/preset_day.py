"""Run the built-in presets on hard inputs with the real models.

    prepare  make the images, QR codes and recordings that the cases need
    run      send the cases through the app's own preset code
    report   check the results and write one page with everything on it

Every command takes a folder for the day. See tests/preset-day/README.md.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import preset_day_report as report  # noqa: E402
from dev_cache_paths import package_job_parent  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests" / "preset-day"
EDGE = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Microsoft/Edge/Application/msedge.exe"
# More would run into the free limits of the providers.
WORKERS = 5
SPEECH_CHARACTERS = 190


def load_cases() -> dict:
    return json.loads((FIXTURES / "cases.json").read_text(encoding="utf-8"))


def screenshot(page: str, image: Path, width: int, height: int, wait_ms: int = 500) -> str:
    """Shows a page in a browser window of its own and returns the browser's log."""
    log = image.with_suffix(".log")
    with tempfile.TemporaryDirectory(
        dir=package_job_parent(), prefix="preset-", ignore_cleanup_errors=True,
    ) as profile:
        command = [
            str(EDGE), "--headless=new", "--disable-gpu", "--hide-scrollbars", "--mute-audio",
            "--no-first-run", f"--user-data-dir={profile}", "--enable-logging=stderr",
            f"--window-size={width},{height}", f"--virtual-time-budget={wait_ms}", f"--screenshot={image}", page,
        ]
        # Helper processes would keep a pipe open after the browser is done.
        with log.open("wb") as output:
            subprocess.run(command, stdout=output, stderr=output, timeout=40, check=False)
    return log.read_text(encoding="utf-8", errors="replace")


def render_page(name: str, size: list[int], target: Path) -> None:
    screenshot((FIXTURES / "pages" / f"{name}.html").as_uri(), target, *size)


def draw_qr_code(content: str, target: Path) -> None:
    import qrcode

    qrcode.make(content).save(target)


def speak(language: str, text: str, target: Path) -> None:
    """Reads made-up sentences with the voice the app offers for free, over a little noise."""
    parts: list[str] = []
    for sentence in text.replace(", ", ",\n").replace(". ", ".\n").split("\n"):
        if parts and len(parts[-1]) + len(sentence) < SPEECH_CHARACTERS:
            parts[-1] += f" {sentence}"
        else:
            parts.append(sentence)
    voice = b""
    for part in parts:
        query = urllib.parse.urlencode({"ie": "UTF-8", "q": part, "tl": language, "client": "tw-ob"})
        request = urllib.request.Request(
            f"https://translate.google.com/translate_tts?{query}", headers={"User-Agent": "Mozilla/5.0"}
        )
        with urllib.request.urlopen(request, timeout=30) as response:
            voice += response.read()
    mix = "[0]apad=pad_dur=0.6[v];anoisesrc=color=pink:amplitude=0.02:r=16000[n];[v][n]amix=duration=first:normalize=0"
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", "-i", "-", "-filter_complex", mix, "-ar", "16000", "-ac", "1", str(target)],
        input=voice, check=True,
    )


def input_path(day: Path, case: dict) -> tuple[str, Path] | None:
    """What a case starts with, unless it is text."""
    inputs = day / "inputs"
    if "page" in case:
        return "image", inputs / f"{case['page']}.png"
    if "qr" in case:
        return "image", inputs / f"qr-{case['qr']}.png"
    if "image" in case:
        return "image", (FIXTURES / case["image"]).resolve()
    if "speech" in case:
        return "audio", inputs / f"{case['speech']}.wav"
    return None


def prepare(day: Path) -> None:
    cases = load_cases()
    inputs = day / "inputs"
    inputs.mkdir(parents=True, exist_ok=True)
    jobs = [(render_page, name, size, inputs / f"{name}.png") for name, size in cases["pages"].items()]
    jobs += [(draw_qr_code, content, inputs / f"qr-{name}.png") for name, content in cases["qr_codes"].items()]
    jobs += [(speak, *speech, inputs / f"{name}.wav") for name, speech in cases["speech"].items()]
    with ThreadPoolExecutor(6) as pool:
        for job in [pool.submit(*job) for job in jobs]:
            job.result()
    missing = {str(found[1]) for case in cases["cases"] if (found := input_path(day, case)) and not found[1].is_file()}
    if missing:
        raise SystemExit(f"Missing inputs: {sorted(missing)}")


def test_binary() -> str:
    command = ["cargo", "test", "--bin", "screen-goated-toolbox", "--no-run", "--message-format=json"]
    built = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout
    artifacts = [json.loads(line) for line in built.splitlines() if line.startswith(b"{")]
    return next(found["executable"] for found in artifacts if found.get("executable"))


def read_results(path: Path) -> dict[str, dict]:
    if not path.is_file():
        return {}
    lines = path.read_text(encoding="utf-8").splitlines()
    return {result["case"]: result for result in map(json.loads, lines)}


def run(day: Path, only: list[str], replace_models: dict[str, str], workers: int) -> None:
    cases = load_cases()
    chosen = [case for case in cases["cases"] if not only or case["id"] in only or case["preset"] in only]
    if not chosen:
        raise SystemExit("No case has this name")
    planned = []
    for case in chosen:
        entry = {key: case[key] for key in ("id", "preset", "request", "language") if key in case}
        if found := input_path(day, case):
            entry[found[0]] = str(found[1])
        else:
            entry["text"] = cases["texts"].get(case["text"], case["text"])
        planned.append(entry)
    fresh = day / "fresh.jsonl"
    plan = day / "plan.json"
    plan.write_text(
        json.dumps({"results": str(fresh), "workers": workers, "replace_models": replace_models, "cases": planned}),
        encoding="utf-8",
    )
    command = [test_binary(), "preset_day::live::preset_day", "--exact", "--ignored", "--nocapture"]
    log = (day / "run.log").open("w", encoding="utf-8")
    done = subprocess.run(
        command, cwd=ROOT, env={**os.environ, "PRESET_DAY_PLAN": str(plan)}, stdout=log, stderr=log, check=False
    )
    results = {**read_results(day / "results.jsonl"), **read_results(fresh)}
    lines = [json.dumps(result, ensure_ascii=False) for result in results.values()]
    (day / "results.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
    fresh.unlink(missing_ok=True)
    if done.returncode:
        raise SystemExit(f"The run failed, see {day / 'run.log'}")


def make_report(day: Path, against: Path | None) -> None:
    cases = load_cases()
    results = read_results(day / "results.jsonl")
    before = read_results(against / "results.jsonl") if against else {}
    chosen = [case for case in cases["cases"] if case["id"] in results]
    outcomes = report.check(chosen, results, day, screenshot, cases=cases)
    inputs = {case["id"]: input_path(day, case) for case in chosen}
    report.write_page(day, cases, chosen, results, before, outcomes, inputs)
    for case in chosen:
        problems = outcomes[case["id"]]
        steps = results[case["id"]].get("steps", [])
        seconds = " ".join(f"{step['seconds']:.1f}" for step in steps)
        print(f"{'!' if problems else ' '} {case['id']:24} {seconds:22} {'; '.join(problems)}")
    print(f"\n{day / 'report.html'}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("prepare", "run", "report"):
        command = commands.add_parser(name)
        command.add_argument("day", type=Path)
        if name == "run":
            command.add_argument("--only", nargs="+", default=[], help="Cases or presets; other results are kept")
            command.add_argument("--replace", nargs="+", default=[], metavar="MODEL=OTHER")
            command.add_argument("--workers", type=int, default=WORKERS)
        if name == "report":
            command.add_argument("--against", type=Path, help="An earlier day to compare with")
    options = parser.parse_args()
    day = options.day.resolve()
    if options.command == "prepare":
        prepare(day)
    elif options.command == "run":
        run(day, options.only, dict(pair.split("=", 1) for pair in options.replace), options.workers)
    else:
        make_report(day, options.against and options.against.resolve())


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
