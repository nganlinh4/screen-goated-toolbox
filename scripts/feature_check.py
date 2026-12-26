"""Run pre-release normal/hard/failure checks across SGT's core features.

Builds the test binary once, executes every feature's three tiers, fails if any
filter matches zero tests, and writes a single HTML report beside results.json.
See tests/feature-check/README.md.
"""

from __future__ import annotations

import argparse
import html
import json
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "tests" / "feature-check" / "checks.json"
TIERS = ("normal", "hard", "failure")
RUST_SUMMARY = re.compile(r"test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored")


def load_catalog(path: Path = CATALOG) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def build_test_binary(cwd: Path = ROOT) -> str:
    command = ["cargo", "test", "--bin", "screen-goated-toolbox", "--no-run", "--message-format=json"]
    built = subprocess.run(command, cwd=cwd, stdout=subprocess.PIPE, check=True).stdout
    artifacts = [json.loads(line) for line in built.splitlines() if line.startswith(b"{")]
    return next(found["executable"] for found in artifacts if found.get("executable"))


def parse_rust_summary(output: str) -> tuple[str, int, int, int] | None:
    matches = RUST_SUMMARY.findall(output)
    if not matches:
        return None
    status, passed, failed, ignored = matches[-1]
    return status, int(passed), int(failed), int(ignored)


def run_rust_filter(binary: str, flt: str, cwd: Path = ROOT) -> dict:
    started = time.monotonic()
    proc = subprocess.run(
        [binary, flt, "--color=never"],
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    seconds = round(time.monotonic() - started, 2)
    summary = parse_rust_summary(proc.stdout)
    passed = summary[1] if summary else 0
    failed = summary[2] if summary else 0
    ok = proc.returncode == 0 and passed > 0 and failed == 0
    reason = ""
    if not ok:
        if proc.returncode == 0 and passed == 0:
            reason = f"filter matched 0 tests: {flt}"
        else:
            tail = [line for line in proc.stdout.splitlines() if line.strip()][-12:]
            reason = "\n".join(tail)
    return {
        "kind": "rust",
        "target": flt,
        "ok": ok,
        "passed": passed,
        "failed": failed,
        "seconds": seconds,
        "reason": reason,
    }


def run_command_check(command: list[str], cwd: Path = ROOT) -> dict:
    started = time.monotonic()
    proc = subprocess.run(
        command,
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    seconds = round(time.monotonic() - started, 2)
    ok = proc.returncode == 0
    reason = ""
    if not ok:
        tail = [line for line in proc.stdout.splitlines() if line.strip()][-12:]
        reason = "\n".join(tail)
    return {
        "kind": "command",
        "target": " ".join(command),
        "ok": ok,
        "passed": 1 if ok else 0,
        "failed": 0 if ok else 1,
        "seconds": seconds,
        "reason": reason,
    }


def run_case(feature_id: str, tier: str, spec: dict, binary: str, cwd: Path = ROOT) -> dict:
    started = time.monotonic()
    checks = [run_rust_filter(binary, flt, cwd) for flt in spec.get("rust_filters", [])]
    checks += [run_command_check(cmd, cwd) for cmd in spec.get("commands", [])]
    seconds = round(time.monotonic() - started, 2)
    passed = sum(item["passed"] for item in checks)
    failed = sum(item["failed"] for item in checks)
    ok = bool(checks) and all(item["ok"] for item in checks)
    return {
        "feature": feature_id,
        "tier": tier,
        "summary": spec["summary"],
        "ok": ok,
        "passed": passed,
        "failed": failed,
        "seconds": seconds,
        "checks": checks,
    }


STYLE = """
body{font:15px/1.5 system-ui,sans-serif;max-width:1160px;margin:24px auto;padding:0 16px;color:#1d2330;background:#fafbfc}
table{width:100%;border-collapse:collapse;background:#fff;border:1px solid #dde2ea;border-radius:10px;overflow:hidden;margin:16px 0}
th,td{padding:10px 12px;border-top:1px solid #dde2ea;text-align:left;vertical-align:top}
th{background:#f3f5f8;border-top:none;font-weight:600}
.ok{color:#146c2e;font-weight:600}.bad{color:#b3261e;font-weight:600}.muted{color:#5c667a;font-size:13px}
pre{white-space:pre-wrap;overflow-wrap:anywhere;background:#f3f5f8;padding:8px;border-radius:6px;font:13px/1.4 monospace;margin:6px 0 0}
@media(prefers-color-scheme:dark){body{background:#14171c;color:#e3e7ee}table{background:#1c2027;border-color:#333a45}
th,td{border-color:#333a45}th{background:#232833}.ok{color:#81c995}.bad{color:#ffb4ab}.muted{color:#9aa4b5}pre{background:#14171c}}
"""


def write_report(out_dir: Path, payload: dict, earlier: dict | None = None) -> Path:
    earlier_map = {}
    if earlier:
        for item in earlier.get("cases", []):
            earlier_map[(item["feature"], item["tier"])] = item

    rows = []
    for item in payload["cases"]:
        key = (item["feature"], item["tier"])
        prev = earlier_map.get(key)
        delta = ""
        if prev is not None:
            diff = item["seconds"] - prev["seconds"]
            delta = f" <span class=muted>({diff:+.1f}s vs prev)</span>"
        status_cls = "ok" if item["ok"] else "bad"
        status_txt = "PASS" if item["ok"] else "FAIL"
        failures = [c["reason"] for c in item["checks"] if not c["ok"] and c["reason"]]
        joined_failures = "\n\n".join(failures)
        detail = f"<pre>{html.escape(joined_failures)}</pre>" if failures else ""
        rows.append(
            f"<tr><td><b>{html.escape(item['feature'])}</b></td>"
            f"<td>{html.escape(item['tier'])}</td>"
            f"<td class={status_cls}>{status_txt}</td>"
            f"<td>{item['passed']}</td>"
            f"<td>{item['seconds']:.2f}s{delta}</td>"
            f"<td>{html.escape(item['summary'])}{detail}</td></tr>"
        )

    total_cases = len(payload["cases"])
    passed_cases = sum(1 for item in payload["cases"] if item["ok"])
    total_tests = sum(item["passed"] for item in payload["cases"])
    page = (
        f"<!doctype html><meta charset=utf-8><title>Feature check {html.escape(out_dir.name)}</title>"
        f"<style>{STYLE}</style><h1>Feature check · {html.escape(out_dir.name)}</h1>"
        f"<p><b>{passed_cases}/{total_cases}</b> feature tiers passed ({total_tests} assertions executed).</p>"
        f"<table><thead><tr><th>Feature</th><th>Tier</th><th>Status</th><th>Passed</th><th>Time</th><th>Scope</th></tr></thead>"
        f"<tbody>{''.join(rows)}</tbody></table>"
    )
    report_path = out_dir / "report.html"
    report_path.write_text(page, encoding="utf-8")
    return report_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out_dir", type=Path, help="Output folder for results.json and report.html")
    parser.add_argument("--only", nargs="+", default=[], help="Feature IDs to run")
    parser.add_argument("--tier", choices=TIERS, help="Run only one tier across selected features")
    parser.add_argument("--live", action="store_true", help="Also run optional live-network checks")
    parser.add_argument("--against", type=Path, help="Earlier feature-check output folder for timing diff")
    parser.add_argument("--binary", type=str, help="Prebuilt screen-goated-toolbox test binary path")
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args(argv)

    catalog = load_catalog()
    features = [f for f in catalog["features"] if not args.only or f["id"] in args.only]
    if not features:
        raise SystemExit(f"No feature matches --only {args.only}")

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    binary = args.binary or build_test_binary(ROOT)

    tiers = (args.tier,) if args.tier else TIERS
    jobs: list[tuple[str, str, dict]] = []
    for feature in features:
        for tier in tiers:
            jobs.append((feature["id"], tier, feature["cases"][tier]))
        if args.live and "live_command" in feature:
            jobs.append(
                (
                    feature["id"],
                    "live",
                    {"summary": "Live release contract check", "commands": [feature["live_command"]]},
                )
            )

    with ThreadPoolExecutor(max_workers=max(1, args.workers)) as pool:
        results = list(pool.map(lambda job: run_case(*job, binary=binary, cwd=ROOT), jobs))

    earlier = None
    if args.against:
        prev_json = args.against.resolve() / "results.json"
        if prev_json.is_file():
            earlier = json.loads(prev_json.read_text(encoding="utf-8"))

    payload = {"cases": results}
    (out_dir / "results.json").write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    report_path = write_report(out_dir, payload, earlier)

    for item in results:
        mark = "OK  " if item["ok"] else "FAIL"
        print(f"{mark} {item['feature']:20} {item['tier']:7} {item['passed']:4d} tests  {item['seconds']:5.2f}s  {item['summary']}")
        if not item["ok"]:
            for chk in item["checks"]:
                if not chk["ok"]:
                    print(f"     -> {chk['target']}: {chk['reason'].splitlines()[0] if chk['reason'] else 'failed'}")
    print(f"\n{report_path}")
    return 0 if all(item["ok"] for item in results) else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
