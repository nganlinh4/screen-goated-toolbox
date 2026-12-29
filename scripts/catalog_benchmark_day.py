"""Run a local catalog benchmark day.

    build    compile one benchmark binary, optionally from a provisional catalog
    run      run every planned shard in parallel
    recover  rerun only the cells that have no successful answer yet
    status   show coverage, quality, and latency so far
    packets  write blind per-case review packets for unjudged answers
    finish   merge, attach reviews, register, and propose catalog timing

Every command takes the day's evidence folder. See the benchmark README.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import catalog_benchmark_evidence as evidence  # noqa: E402
from catalog_benchmark_shards import SUITE_ORDER, build_shards, csv_values  # noqa: E402
from catalog_model_discovery import read_dotenv  # noqa: E402
from dev_cache_paths import evidence_directory  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "catalog" / "model_catalog.json"
FIXTURES = ROOT / "tests" / "catalog-benchmark"
BINARY = "benchmark-tests.exe"
CREDENTIALS = ("GEMINI_API_KEY", "GROQ_API_KEY", "OPENROUTER_API_KEY", "NVIDIA_API_KEY")
# Each shard is a separate process; more than this strains a desktop's memory.
DEFAULT_JOBS = 12
# The app abandons an attempt after 30 s (MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS), so
# a later answer is one no user could have received.
APP_ATTEMPT_SECONDS = 30


def read_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def day_catalog(day: Path) -> Path:
    """The catalog the day's binary was compiled from."""
    provisional = day / "candidate-catalog.json"
    return provisional if provisional.is_file() else CATALOG


def benchmark_binary(day: Path) -> Path:
    # A checkpoint can outlive a large debug executable. Hash the resolved
    # directory so equal day names in different worktrees never share a build.
    key = hashlib.sha256(os.fsencode(os.path.normcase(day.resolve()))).hexdigest()[:24]
    return evidence_directory(f"catalog-tests-{key}") / BINARY


def publish_binary(day: Path, source: Path) -> None:
    binary = benchmark_binary(day)
    with tempfile.TemporaryDirectory(dir=binary.parent, prefix="copy-") as scratch:
        candidate = Path(scratch) / BINARY
        shutil.copyfile(source, candidate)
        with candidate.open("rb") as handle:
            digest = hashlib.file_digest(handle, "sha256").hexdigest()
        candidate.replace(binary)
    print(f"{binary} sha256:{digest}")


def build(day: Path, cargo_jobs: int | None) -> None:
    environment = os.environ.copy()
    if day_catalog(day) != CATALOG:
        environment["SGT_CATALOG_BENCH_MANIFEST"] = str(day_catalog(day))
    command = ["cargo", "test", "--bin", "screen-goated-toolbox", "--no-run", "--message-format=json"]
    if cargo_jobs:
        command += ["-j", str(cargo_jobs)]
    result = subprocess.run(command, cwd=ROOT, env=environment, stdout=subprocess.PIPE, check=True)
    executables = [
        message["executable"]
        for message in map(json.loads, result.stdout.decode("utf-8").splitlines())
        if message.get("profile", {}).get("test") and message.get("executable")
    ]
    if not executables:
        raise SystemExit("cargo emitted no benchmark test executable")
    publish_binary(day, Path(executables[-1]))


def dotenv_path() -> Path:
    """The ignored `.env`, which a linked git worktree finds in the main checkout."""
    common = subprocess.check_output(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT, text=True
    )
    local = ROOT / ".env"
    return local if local.is_file() else Path(common.strip()).parent / ".env"


def benchmark_environment(extra: dict[str, str]) -> dict[str, str]:
    environment = os.environ.copy()
    environment.pop("SGT_RUNTIME_STATE_ROOT", None)
    dotenv = dotenv_path()
    if dotenv.is_file():
        for name, value in read_dotenv(dotenv).items():
            if name.startswith(CREDENTIALS) and value:
                environment.setdefault(name, value)
    return environment | extra


def run_test(day: Path, test: str, log: Path, extra: dict[str, str]) -> int:
    binary = benchmark_binary(day)
    if not binary.is_file() or binary.is_symlink():
        raise SystemExit(f"No cached test binary. Run catalog_benchmark_day.py build \"{day}\" first.")
    command = [str(binary), f"catalog_benchmark::{test}", "--exact", "--ignored", "--nocapture"]
    with log.open("wb") as output:
        return subprocess.call(
            command, cwd=ROOT, env=benchmark_environment(extra), stdout=output, stderr=subprocess.STDOUT
        )


def run_shards(day: Path, args: argparse.Namespace, prefix: str, resume: list[Path]) -> None:
    catalog = read_json(day_catalog(day))
    shards = build_shards(catalog, csv_values(args.models), csv_values(args.suites))
    if args.providers:
        shards = [shard for shard in shards if shard["provider"] in csv_values(args.providers)]
    taken = [shard["id"] for shard in shards if (day / f"{prefix}{shard['id']}").exists()]
    if taken:
        raise SystemExit(f"already run today, use recover instead: {taken}")

    def run_one(shard: dict) -> int:
        name = prefix + shard["id"]
        status = run_test(
            day,
            "catalog_benchmark_live",
            day / f"{name}.log",
            {
                "CATALOG_BENCH_LIVE": "1",
                "CATALOG_BENCH_FRAGMENT": "1",
                "CATALOG_BENCH_PROVIDERS": shard["provider"],
                "CATALOG_BENCH_MODELS": shard["models"],
                "CATALOG_BENCH_SUITES": shard["suites"],
                "CATALOG_BENCH_SHARD_INDEX": str(shard["index"] + 7 * evidence.recovery_number(name)),
                "CATALOG_BENCH_OUTPUT": str(day / name),
                "CATALOG_BENCH_REQUEST_TIMEOUT_SECS": str(args.timeout),
                "CATALOG_BENCH_RESUME_INPUTS": ";".join(map(str, resume)),
            },
        )
        print(f"{name}: exit {status}", flush=True)
        return status

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        if any(pool.map(run_one, shards)):
            raise SystemExit("at least one shard failed to finish; see its .log")


def recover(day: Path, args: argparse.Namespace) -> None:
    done = evidence.fragment_files(day)
    if not done:
        raise SystemExit("nothing to recover: run the day first")
    number = 1 + max(evidence.recovery_number(path.parent.name) for path in done)
    run_shards(day, args, f"recovery-{number}-", done)


def print_board(board: list[dict]) -> None:
    for row in board:
        quality = "-" if row["quality"] is None else f"{row['quality']:.3f}"
        print(
            f"{row['model_id'][:52]:52} {row['suite'][:16]:16} {row['returned']:2}/{row['attempts']:<2} "
            f"tries={row['tries']:<2} "
            f"q={quality:5} n={row['scored']:<2} strict={row['strict']:<2} "
            f"{row['median_ms'] or '-':>6} ms (n={row['timed']}) {row['errors'] or ''}"
        )


def print_case_health(attempts: list[dict], day: Path) -> None:
    judged = evidence.read_judgments(day)
    for suite in ("text", "ocr"):
        for case in evidence.case_health(attempts, judged, suite):
            print(
                f"{case['case_id']:34} models={case['models']:<3} mean={case['mean']:.3f} "
                f"spread={case['spread']:.3f} discrimination={case['discrimination']}"
            )


def packets(day: Path) -> None:
    manifest = read_json(FIXTURES / "manifest.json")
    cases = {
        case["id"]: case for name in ("text_cases", "localization_cases") for case in manifest[name]
    }
    counts = evidence.write_packets(day, evidence.load_attempts(day), cases)
    for case_id, count in counts.items():
        print(f"{case_id}: {count}")
    print(f"{sum(counts.values())} unjudged unique answers in {day / 'packets'}")


def finish(day: Path, reviewer: str) -> None:
    attempts = evidence.load_attempts(day)
    # Validates every judgment before anything is merged or registered.
    evidence.build_reviews(day, attempts, reviewer)
    logical = day / "logical-attempts.jsonl"
    logical.write_text(
        "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in attempts), encoding="utf-8"
    )
    complete = day / "complete"
    if run_test(
        day,
        "catalog_benchmark_merge_reports",
        day / "merge.log",
        {"CATALOG_BENCH_MERGE_INPUTS": str(logical), "CATALOG_BENCH_OUTPUT": str(complete)},
    ):
        raise SystemExit("merge failed; see merge.log")
    merged = evidence.read_jsonl(complete / "attempts.jsonl")
    reviews = evidence.build_reviews(day, merged, reviewer)
    (complete / "reviews.json").write_text(
        json.dumps(reviews, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    if run_test(
        day,
        "catalog_benchmark_register_history_run",
        day / "register.log",
        {"CATALOG_BENCH_REGISTER_OUTPUT": str(complete), "CATALOG_BENCH_HISTORY_ROOT": str(day.parent)},
    ):
        raise SystemExit("registration failed; see register.log")

    policy = read_json(FIXTURES / "history-policy.json")
    board = evidence.scoreboard(day, merged, policy)
    print_board(board)
    print_case_health(merged, day)
    source = f"benchmark-{day.name.removeprefix('day-')}-protocol{policy['benchmark_protocol_version']}"
    proposals = evidence.timing_proposals(board, read_json(CATALOG), policy, source)
    (day / "scoreboard.json").write_text(json.dumps(board, indent=1) + "\n", encoding="utf-8")
    (day / "timing-proposals.json").write_text(json.dumps(proposals, indent=1) + "\n", encoding="utf-8")
    for row in proposals:
        action = "apply" if row["apply"] else "keep "
        print(f"{action} {row['model_id']}: {row['before']} -> {row['after']} ms ({row['ratio']}x)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("build", "run", "recover", "status", "packets", "finish"))
    parser.add_argument("day", type=Path, help="dated evidence folder under SGT-Development/checkpoints/catalog-benchmark")
    parser.add_argument("--models", default="", help="run/recover: comma-separated IDs; omit for every enabled model")
    parser.add_argument("--providers", default="", help="run/recover: comma-separated providers")
    parser.add_argument("--suites", default=",".join(SUITE_ORDER), help="run/recover: comma-separated suites")
    parser.add_argument("--jobs", type=int, default=DEFAULT_JOBS, help="run/recover: parallel shards")
    parser.add_argument("--timeout", type=int, default=APP_ATTEMPT_SECONDS, help="run/recover: seconds per model call")
    parser.add_argument("--cargo-jobs", type=int, help="build: limit compiler parallelism")
    parser.add_argument("--reviewer", help="finish: who judged the answers; say so when it was an agent")
    args = parser.parse_args()
    day = args.day.resolve()
    if args.command in {"run", "recover", "finish"}:
        binary = benchmark_binary(day)
        if binary.is_file() and not binary.is_symlink():
            os.utime(binary)
    if args.command == "build":
        day.mkdir(parents=True, exist_ok=True)
        build(day, args.cargo_jobs)
    elif args.command == "run":
        run_shards(day, args, "", [])
    elif args.command == "recover":
        recover(day, args)
    elif args.command == "status":
        attempts = evidence.load_attempts(day)
        print_board(evidence.scoreboard(day, attempts, read_json(FIXTURES / "history-policy.json")))
        print_case_health(attempts, day)
    elif args.command == "packets":
        packets(day)
    else:
        if not args.reviewer:
            parser.error("finish needs --reviewer")
        finish(day, args.reviewer)


if __name__ == "__main__":
    main()
