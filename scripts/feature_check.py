"""Run pre-release quick unit/contract checks and optional --live acceptance tests.

Quick mode (default) runs targeted unit/contract filters across SGT's seven
shipped features in the host binary, the sgt-recorder-worker binary, and the
Node DOM/KaTeX security suite. Pass --live to also run existing #[ignore]
hardware, GPU, Media Foundation, audio, delivery, and real-model tests with
inputs prepared; any live check whose prerequisites are missing is reported as
SKIPPED and never counted as passed. See tests/feature-check/README.md.
"""

from __future__ import annotations

import argparse
import html
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import feature_check_live as live  # noqa: E402

CATALOG = ROOT / "tests" / "feature-check" / "checks.json"
TIERS = ("normal", "hard", "failure")
RUST_SUMMARY = re.compile(r"test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored")


def load_catalog(path: Path = CATALOG) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def build_test_binary(cwd: Path = ROOT, manifest_path: Path | None = None, bin_name: str | None = "screen-goated-toolbox") -> str:
    command = ["cargo", "test", "--no-run", "--message-format=json"]
    if manifest_path is not None:
        command += ["--manifest-path", str(manifest_path)]
    elif bin_name:
        command += ["--bin", bin_name]
    built = subprocess.run(command, cwd=cwd, stdout=subprocess.PIPE, check=True).stdout
    artifacts = [json.loads(line) for line in built.splitlines() if line.startswith(b"{")]
    return next(found["executable"] for found in artifacts if found.get("executable"))


def parse_rust_summary(output: str) -> tuple[str, int, int, int] | None:
    matches = RUST_SUMMARY.findall(output)
    if not matches:
        return None
    status, passed, failed, ignored = matches[-1]
    return status, int(passed), int(failed), int(ignored)


def run_rust_filter(
    binary: str,
    flt: str,
    cwd: Path = ROOT,
    *,
    ignored: bool = False,
    exact: bool = False,
    extra_env: dict[str, str] | None = None,
    kind: str = "rust",
) -> dict:
    started = time.monotonic()
    args = [binary, flt, "--color=never"]
    if ignored:
        args.append("--ignored")
    if exact:
        args.append("--exact")
    env = {**os.environ, **(extra_env or {})}
    proc = subprocess.run(
        args,
        cwd=cwd,
        env=env,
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
        "kind": kind,
        "target": flt,
        "status": "pass" if ok else "fail",
        "ok": ok,
        "skipped": False,
        "passed": passed,
        "failed": failed if failed else (0 if ok else 1),
        "seconds": seconds,
        "reason": reason,
    }


def run_command_check(command: list[str], cwd: Path = ROOT, extra_env: dict[str, str] | None = None) -> dict:
    started = time.monotonic()
    env = {**os.environ, **(extra_env or {})}
    proc = subprocess.run(
        command,
        cwd=cwd,
        env=env,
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
        "status": "pass" if ok else "fail",
        "ok": ok,
        "skipped": False,
        "passed": 1 if ok else 0,
        "failed": 0 if ok else 1,
        "seconds": seconds,
        "reason": reason,
    }


def _skipped_check(kind: str, target: str, reason: str) -> dict:
    return {
        "kind": kind,
        "target": target,
        "status": "skipped",
        "ok": False,
        "skipped": True,
        "passed": 0,
        "failed": 0,
        "seconds": 0.0,
        "reason": reason,
    }


def _aggregate_case(feature_id: str, tier: str, summary: str, checks: list[dict], seconds: float) -> dict:
    passed = sum(item["passed"] for item in checks)
    failed = sum(item["failed"] for item in checks)
    skipped_count = sum(1 for item in checks if item.get("skipped"))
    any_failed = any(item["status"] == "fail" for item in checks) or not checks
    all_skipped = bool(checks) and skipped_count == len(checks)
    if any_failed:
        status = "fail"
    elif skipped_count > 0:
        status = "skipped"
    else:
        status = "pass"
    return {
        "feature": feature_id,
        "tier": tier,
        "summary": summary,
        "status": status,
        "ok": status == "pass",
        "skipped": status == "skipped",
        "all_skipped": all_skipped,
        "passed": passed,
        "failed": failed,
        "skipped_checks": skipped_count,
        "seconds": seconds,
        "checks": checks,
    }


def run_case(
    feature_id: str,
    tier: str,
    spec: dict,
    host_binary: str,
    worker_binary: str | None = None,
    cwd: Path = ROOT,
) -> dict:
    started = time.monotonic()
    checks = [run_rust_filter(host_binary, flt, cwd, kind="rust") for flt in spec.get("rust_filters", [])]
    for flt in spec.get("worker_rust_filters", []):
        if worker_binary:
            checks.append(run_rust_filter(worker_binary, flt, cwd, kind="worker_rust"))
        else:
            checks.append(_skipped_check("worker_rust", flt, "skipped: recorder-worker binary not built"))
    checks += [run_command_check(cmd, cwd) for cmd in spec.get("commands", [])]
    seconds = round(time.monotonic() - started, 2)
    return _aggregate_case(feature_id, tier, spec["summary"], checks, seconds)


def run_live_case(
    feature_id: str,
    live_spec: dict,
    host_binary: str,
    worker_binary: str | None,
    live_dir: Path,
    cwd: Path = ROOT,
) -> dict:
    started = time.monotonic()
    checks: list[dict] = []
    for item in live_spec.get("checks", []):
        kind = item["kind"]
        target = item.get("target") or " ".join(item.get("command", [])) or ",".join(item.get("cases", []))
        extra_env: dict[str, str] = {}
        skip_reason = ""
        for req in item.get("requires", []):
            avail, reason, env_add = live.check_requirement(req, cwd)
            if not avail:
                skip_reason = reason
                break
            extra_env.update(env_add)
        if not skip_reason and "prepare" in item:
            ok_prep, reason, env_add = live.prepare_live_input(item["prepare"], live_dir, cwd)
            if not ok_prep:
                skip_reason = reason
            else:
                extra_env.update(env_add)
        if skip_reason:
            checks.append(_skipped_check(kind, target, skip_reason))
            continue

        if kind == "host_ignored":
            exact = not target.endswith("::")
            checks.append(run_rust_filter(host_binary, target, cwd, ignored=True, exact=exact, extra_env=extra_env, kind=kind))
        elif kind == "worker_ignored":
            if not worker_binary:
                checks.append(_skipped_check(kind, target, "skipped: recorder-worker binary not built"))
            else:
                exact = not target.endswith("::")
                checks.append(run_rust_filter(worker_binary, target, cwd, ignored=True, exact=exact, extra_env=extra_env, kind=kind))
        elif kind == "command":
            checks.append(run_command_check(item["command"], cwd, extra_env=extra_env))
        elif kind == "preset_smoke":
            checks.append(live.run_preset_smoke(item["cases"], host_binary, live_dir, cwd))
        else:
            checks.append(_skipped_check(kind, target, f"skipped: unknown live check kind {kind}"))
    seconds = round(time.monotonic() - started, 2)
    return _aggregate_case(feature_id, "live", live_spec["summary"], checks, seconds)


def _case_status(item: dict) -> str:
    if "status" in item:
        return item["status"]
    if item.get("skipped"):
        return "skipped"
    return "pass" if item.get("ok") else "fail"


STYLE = """
body{font:15px/1.5 system-ui,sans-serif;max-width:1200px;margin:24px auto;padding:0 16px;color:#1d2330;background:#fafbfc}
table{width:100%;border-collapse:collapse;background:#fff;border:1px solid #dde2ea;border-radius:10px;overflow:hidden;margin:16px 0}
th,td{padding:10px 12px;border-top:1px solid #dde2ea;text-align:left;vertical-align:top}
th{background:#f3f5f8;border-top:none;font-weight:600}
.ok{color:#146c2e;font-weight:600}.bad{color:#b3261e;font-weight:600}.skip{color:#8a5a00;font-weight:600}.muted{color:#5c667a;font-size:13px}
pre{white-space:pre-wrap;overflow-wrap:anywhere;background:#f3f5f8;padding:8px;border-radius:6px;font:13px/1.4 monospace;margin:6px 0 0}
@media(prefers-color-scheme:dark){body{background:#14171c;color:#e3e7ee}table{background:#1c2027;border-color:#333a45}
th,td{border-color:#333a45}th{background:#232833}.ok{color:#81c995}.bad{color:#ffb4ab}.skip{color:#f5c26b}.muted{color:#9aa4b5}pre{background:#14171c}}
"""


def write_report(out_dir: Path, payload: dict, earlier: dict | None = None) -> Path:
    earlier_map = {}
    if earlier:
        for item in earlier.get("cases", []):
            earlier_map[(item["feature"], item["tier"])] = item

    rows = []
    for item in payload["cases"]:
        status = _case_status(item)
        key = (item["feature"], item["tier"])
        prev = earlier_map.get(key)
        time_delta = ""
        status_delta = ""
        if prev is not None:
            diff = item["seconds"] - prev["seconds"]
            time_delta = f" <span class=muted>({diff:+.1f}s vs prev)</span>"
            prev_status = _case_status(prev)
            if prev_status != status:
                status_delta = f" <span class=muted>({prev_status.upper()} → {status.upper()})</span>"
        elif earlier is not None:
            status_delta = " <span class=muted>(NEW)</span>"
        cls_map = {"pass": "ok", "fail": "bad", "skipped": "skip"}
        txt_map = {"pass": "PASS", "fail": "FAIL", "skipped": "SKIPPED"}
        notes = [c["reason"] for c in item["checks"] if c.get("status", "pass" if c.get("ok") else "fail") != "pass" and c.get("reason")]
        detail = f"<pre>{html.escape(chr(10).join(notes))}</pre>" if notes else ""
        rows.append(
            f"<tr><td><b>{html.escape(item['feature'])}</b></td>"
            f"<td>{html.escape(item['tier'])}</td>"
            f"<td class={cls_map[status]}>{txt_map[status]}{status_delta}</td>"
            f"<td>{item['passed']}</td>"
            f"<td>{item['seconds']:.2f}s{time_delta}</td>"
            f"<td>{html.escape(item['summary'])}{detail}</td></tr>"
        )

    total_cases = len(payload["cases"])
    passed_cases = sum(1 for item in payload["cases"] if _case_status(item) == "pass")
    skipped_cases = sum(1 for item in payload["cases"] if _case_status(item) == "skipped")
    failed_cases = sum(1 for item in payload["cases"] if _case_status(item) == "fail")
    total_tests = sum(item["passed"] for item in payload["cases"])
    mode = payload.get("mode", "quick")
    page = (
        f"<!doctype html><meta charset=utf-8><title>Feature check {html.escape(out_dir.name)}</title>"
        f"<style>{STYLE}</style><h1>Feature check ({html.escape(mode)}) · {html.escape(out_dir.name)}</h1>"
        f"<p><b>{passed_cases}/{total_cases}</b> passed, <b>{skipped_cases}</b> skipped, "
        f"<b>{failed_cases}</b> failed ({total_tests} checks executed).</p>"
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
    parser.add_argument("--tier", choices=TIERS, help="Run only one quick tier across selected features")
    parser.add_argument("--live", action="store_true", help="Also run real #[ignore] hardware/provider acceptance tests")
    parser.add_argument("--against", type=Path, help="Earlier feature-check output folder for status and timing diffs")
    parser.add_argument("--binary", type=str, help="Prebuilt screen-goated-toolbox test binary path")
    parser.add_argument("--worker-binary", type=str, help="Prebuilt sgt-recorder-worker test binary path")
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args(argv)

    catalog = load_catalog()
    features = [f for f in catalog["features"] if not args.only or f["id"] in args.only]
    if not features:
        raise SystemExit(f"No feature matches --only {args.only}")

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    host_binary = args.binary or build_test_binary(ROOT)

    tiers = (args.tier,) if args.tier else TIERS
    needs_worker = any(
        bool(f["cases"][t].get("worker_rust_filters"))
        for f in features
        for t in tiers
    ) or (
        args.live
        and any(
            any(c["kind"] == "worker_ignored" for c in f.get("live", {}).get("checks", []))
            for f in features
        )
    )
    worker_binary = args.worker_binary
    if needs_worker and not worker_binary:
        worker_binary = build_test_binary(ROOT, manifest_path=ROOT / "native" / "recorder_worker" / "Cargo.toml", bin_name=None)

    quick_jobs: list[tuple[str, str, dict]] = []
    for feature in features:
        for tier in tiers:
            quick_jobs.append((feature["id"], tier, feature["cases"][tier]))

    with ThreadPoolExecutor(max_workers=max(1, args.workers)) as pool:
        results = list(
            pool.map(
                lambda job: run_case(*job, host_binary=host_binary, worker_binary=worker_binary, cwd=ROOT),
                quick_jobs,
            )
        )

    if args.live:
        live_dir = out_dir / "live-inputs"
        for feature in features:
            if "live" in feature:
                results.append(
                    run_live_case(feature["id"], feature["live"], host_binary, worker_binary, live_dir, ROOT)
                )

    earlier = None
    if args.against:
        prev_json = args.against.resolve() / "results.json"
        if prev_json.is_file():
            earlier = json.loads(prev_json.read_text(encoding="utf-8"))

    payload = {"mode": "quick+live" if args.live else "quick", "cases": results}
    (out_dir / "results.json").write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    report_path = write_report(out_dir, payload, earlier)

    earlier_map = {(c["feature"], c["tier"]): c for c in (earlier or {}).get("cases", [])}
    for item in results:
        status = _case_status(item)
        mark = {"pass": "OK  ", "fail": "FAIL", "skipped": "SKIP"}[status]
        prev = earlier_map.get((item["feature"], item["tier"]))
        change = ""
        if prev is not None and _case_status(prev) != status:
            change = f" [{_case_status(prev).upper()}->{status.upper()}]"
        print(f"{mark} {item['feature']:20} {item['tier']:7} {item['passed']:4d} tests  {item['seconds']:5.2f}s{change}  {item['summary']}")
        if status != "pass":
            for chk in item["checks"]:
                if chk.get("status") != "pass":
                    first = chk["reason"].splitlines()[0] if chk.get("reason") else chk.get("status", "failed")
                    print(f"     -> {chk['target']}: {first}")
    print(f"\n{report_path}")
    return 0 if all(_case_status(item) != "fail" for item in results) else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
