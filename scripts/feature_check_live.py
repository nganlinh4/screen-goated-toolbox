"""Live hardware/provider check preparation and execution for scripts/feature_check.py.

Prepares inputs for SGT's existing #[ignore] live tests (public speech WAV,
loopback WAV target, preset-day invoice screenshot + plan) and explicitly marks
any check whose prerequisites are unavailable as SKIPPED — never as passed.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import preset_day as pday  # noqa: E402
import preset_day_report as pday_report  # noqa: E402


def _read_dotenv(root: Path = ROOT) -> dict[str, str]:
    env_file = root / ".env"
    if not env_file.is_file():
        return {}
    found: dict[str, str] = {}
    for line in env_file.read_text(encoding="utf-8", errors="replace").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        found[k.strip()] = v.strip().strip('"').strip("'")
    return found


def _read_saved_config() -> dict:
    appdata = os.environ.get("APPDATA")
    if not appdata:
        return {}
    cfg = Path(appdata) / "screen-goated-toolbox" / "config.json"
    if not cfg.is_file():
        return {}
    try:
        return json.loads(cfg.read_text(encoding="utf-8", errors="replace"))
    except Exception:
        return {}


def resolve_secret(env_name: str, config_field: str, root: Path = ROOT) -> str:
    val = os.environ.get(env_name, "").strip()
    if val:
        return val
    dotenv = _read_dotenv(root)
    val = dotenv.get(env_name, "").strip()
    if val:
        return val
    cfg = _read_saved_config()
    return str(cfg.get(config_field, "") or "").strip()


def has_interactive_desktop() -> bool:
    if sys.platform != "win32":
        return False
    return os.environ.get("SESSIONNAME", "").lower() != "services"


def find_ffmpeg() -> str | None:
    candidates: list[Path] = []
    local_app = os.environ.get("LOCALAPPDATA")
    if local_app:
        root = Path(local_app) / "screen-goated-toolbox"
        if root.is_dir():
            candidates.extend(sorted(root.rglob("ffmpeg.exe")))
    found = shutil.which("ffmpeg")
    if found:
        candidates.append(Path(found))
    for candidate in candidates:
        try:
            resolved = candidate.resolve(strict=True)
        except OSError:
            continue
        if resolved.is_file() and resolved.name.lower() == "ffmpeg.exe":
            return str(resolved)
    return None


def check_requirement(req: str, root: Path = ROOT) -> tuple[bool, str, dict[str, str]]:
    """Return (available, skip_reason, extra_env_for_subprocess)."""
    if req == "interactive_desktop":
        if has_interactive_desktop():
            return True, "", {}
        return False, "skipped: no interactive Windows desktop session", {}
    if req == "ffmpeg":
        ffmpeg = find_ffmpeg()
        if ffmpeg:
            return True, "", {"SGT_FFMPEG_PATH": ffmpeg}
        return False, "skipped: ffmpeg.exe not found on PATH or in SGT local app data", {}
    if req == "gemini_key":
        key = resolve_secret("GEMINI_API_KEY", "gemini_api_key", root)
        if key:
            return True, "", {"GEMINI_API_KEY": key}
        return False, "skipped: GEMINI_API_KEY not configured", {}
    if req == "any_provider_key":
        gemini = resolve_secret("GEMINI_API_KEY", "gemini_api_key", root)
        groq = resolve_secret("GROQ_API_KEY", "api_key", root)
        if gemini or groq:
            return True, "", {}
        return False, "skipped: no Gemini or Groq API credentials configured", {}
    if req.startswith("env_file:"):
        var = req.split(":", 1)[1]
        raw = os.environ.get(var, "").strip()
        if raw and Path(raw).is_file():
            return True, "", {}
        return False, f"skipped: {var} is not set to an existing file", {}
    return False, f"skipped: unknown prerequisite {req}", {}


def prepare_live_input(kind: str, live_dir: Path, root: Path = ROOT) -> tuple[bool, str, dict[str, str]]:
    live_dir.mkdir(parents=True, exist_ok=True)
    if kind == "loopback_wav":
        target = live_dir / "loopback-sidecar.wav"
        target.unlink(missing_ok=True)
        return True, "", {"SGT_LIVE_AUDIO_OUTPUT": str(target), "SGT_LIVE_AUDIO_SECONDS": "2"}
    if kind == "public_speech_wav":
        target = live_dir / "public-speech.wav"
        if not target.is_file():
            reusable = sorted((root / "target" / "preset-day").glob("*/inputs/en-lecture.wav"))
            if reusable:
                shutil.copy2(reusable[-1], target)
            elif find_ffmpeg():
                try:
                    pday.speak("en", pday.load_cases()["speech"]["en-lecture"][1], target)
                except Exception as exc:
                    return False, f"skipped: could not synthesize public speech WAV ({exc})", {}
            else:
                return False, "skipped: no cached en-lecture.wav and ffmpeg unavailable to prepare SGT_PUBLIC_SPEECH_WAV", {}
        return True, "", {"SGT_PUBLIC_SPEECH_WAV": str(target)}
    return False, f"skipped: unknown live input preparer {kind}", {}


def run_preset_smoke(
    case_ids: list[str],
    host_binary: str,
    live_dir: Path,
    root: Path = ROOT,
) -> dict:
    started = time.monotonic()
    cases_doc = pday.load_cases()
    chosen = [c for c in cases_doc["cases"] if c["id"] in case_ids]
    if len(chosen) != len(case_ids):
        missing = sorted(set(case_ids) - {c["id"] for c in chosen})
        return {
            "kind": "preset_smoke",
            "target": f"preset_day({', '.join(case_ids)})",
            "status": "fail",
            "ok": False,
            "skipped": False,
            "passed": 0,
            "failed": 1,
            "seconds": round(time.monotonic() - started, 2),
            "reason": f"unknown preset-day cases: {missing}",
        }

    inputs_dir = live_dir / "preset-inputs"
    inputs_dir.mkdir(parents=True, exist_ok=True)
    planned = []
    for case in chosen:
        entry = {k: case[k] for k in ("id", "preset", "request", "language") if k in case}
        if "page" in case:
            page = case["page"]
            img = inputs_dir / f"{page}.png"
            if not img.is_file():
                cached = sorted((root / "target" / "preset-day").glob(f"*/inputs/{page}.png"))
                if cached:
                    shutil.copy2(cached[-1], img)
                elif pday.EDGE.is_file():
                    pday.render_page(page, cases_doc["pages"][page], img)
                else:
                    return {
                        "kind": "preset_smoke",
                        "target": f"preset_day({', '.join(case_ids)})",
                        "status": "skipped",
                        "ok": False,
                        "skipped": True,
                        "passed": 0,
                        "failed": 0,
                        "seconds": round(time.monotonic() - started, 2),
                        "reason": f"skipped: could not prepare {page}.png (Edge missing and no cached image)",
                    }
            entry["image"] = str(img)
        else:
            entry["text"] = cases_doc["texts"].get(case["text"], case["text"])
        planned.append(entry)

    results_path = live_dir / "preset-smoke-results.jsonl"
    results_path.unlink(missing_ok=True)
    plan_path = live_dir / "preset-smoke-plan.json"
    plan_path.write_text(
        json.dumps({"results": str(results_path), "workers": 3, "replace_models": {}, "cases": planned}),
        encoding="utf-8",
    )
    proc = subprocess.run(
        [host_binary, "preset_day::live::preset_day", "--exact", "--ignored", "--nocapture"],
        cwd=root,
        env={**os.environ, "PRESET_DAY_PLAN": str(plan_path)},
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    seconds = round(time.monotonic() - started, 2)
    rows = []
    if results_path.is_file():
        rows = [json.loads(line) for line in results_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    results_map = {r["case"]: r for r in rows if "case" in r}
    failures: list[str] = []
    passed_count = 0
    for case in chosen:
        cid = case["id"]
        result = results_map.get(cid)
        if result is None:
            failures.append(f"{cid}: missing result")
            continue
        if "error" in result:
            failures.append(f"{cid}: {result['error']}")
            continue
        steps = result.get("steps") or []
        if not steps:
            failures.append(f"{cid}: no steps returned")
            continue
        case_problems: list[str] = []
        for step in steps:
            if step.get("kind") != "input_adapter" and not (step.get("output") or "").strip():
                case_problems.append(f"step {step.get('step', 0)}: no answer")
                continue
            for problem in pday_report.check_step(case, step, live_dir, pday.screenshot, cases=cases_doc):
                case_problems.append(f"step {step['step']}: {problem}")
        if case_problems:
            failures.append(f"{cid}: {'; '.join(case_problems)}")
        else:
            passed_count += 1

    ok = proc.returncode == 0 and passed_count == len(chosen) and not failures
    reason = ""
    if not ok:
        if failures:
            reason = "\n".join(failures)
        else:
            tail = [line for line in proc.stdout.splitlines() if line.strip()][-12:]
            reason = "\n".join(tail) or f"expected {len(chosen)} passing results, got {passed_count}"
    return {
        "kind": "preset_smoke",
        "target": f"preset_day({', '.join(case_ids)})",
        "status": "pass" if ok else "fail",
        "ok": ok,
        "skipped": False,
        "passed": passed_count,
        "failed": len(chosen) - passed_count if not ok else 0,
        "seconds": seconds,
        "reason": reason,
    }
