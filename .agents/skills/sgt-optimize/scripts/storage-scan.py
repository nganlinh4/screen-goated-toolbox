"""Pair the existing read-only native Storage benchmark on disposable folders."""
import argparse
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile

from sgt_runs import digest, manifest, run_dir, write_new
from scripts.dev_cache_paths import unit_test_parent

try:
    import psutil
except ImportError:
    psutil = None


def scan(exe, root):
    test = "storage_usage::tests::measure_storage_folder"
    env = dict(os.environ, SGT_STORAGE_MEASURE_ROOT=str(root))
    result = subprocess.run([exe, "--exact", test, "--ignored", "--nocapture"], env=env,
                            capture_output=True, text=True, timeout=60, check=True)
    prefix = "Storage measurement "
    matches = [line[len(prefix):] for line in result.stdout.splitlines() if line.startswith(prefix)]
    if len(matches) != 1 or "1 passed" not in result.stdout:
        raise ValueError("Missing benchmark result")
    record = json.loads(matches[0])
    ms = record.pop("elapsedMs")
    if record["incomplete"] or not record["totalBytes"]:
        raise ValueError("Incomplete or empty fixture")
    return ms, record


def fixtures(base):
    cases = {
        "mixed": [
            ("webview_data/common/EBWebView/Default/Cache/Cache_Data", 3600),
            ("webview_data/common/EBWebView/Default/IndexedDB/https-local/1", 1200),
            ("webview_data/unknown/EBWebView/Default/Cache", 600),
            ("history_media", 200), ("components/optional/current/deps/auxiliary", 900),
            ("screen-record-waveforms", 100), ("logs", 100), ("recordings/recording-project/media", 300),
        ],
        "small": [("history_media", 40), ("components", 18), ("logs", 2), ("recordings", 1)],
        "folders": [(f"components/package-{i}/nested", 1) for i in range(140)],
    }
    for name, parts in cases.items():
        for subtree, count in parts:
            folder = base / name / subtree
            folder.mkdir(parents=True)
            for i in range(count):
                file = f"{i:064x}.bin" if subtree == "screen-record-waveforms" else f"data-{i:05}"
                (folder / file).write_bytes(b"a" * (11 + i % 37))
        yield name, base / name


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", nargs=2, required=True, metavar=("RUN", "TEST_EXE"))
    parser.add_argument("--after", nargs=2, required=True, metavar=("RUN", "TEST_EXE"))
    parser.add_argument("--pairs", type=int, default=12)
    args = parser.parse_args()
    if not 3 <= args.pairs <= 60:
        parser.error("Use 3–60 pairs")
    inputs = [args.before, args.after]
    runs = [run_dir(item[0]) for item in inputs]
    tests = [Path(item[1]).resolve(strict=True) for item in inputs]
    if runs[0] == runs[1]:
        parser.error("Use two distinct runs")
    pairing = secrets.token_hex(8)
    documents = []
    for run, exe in zip(runs, tests):
        data = manifest(run)
        if (data["flow"] != "storage-scan" or data["sha256"] != digest(exe)
                or (run / "samples.json").exists()):
            parser.error("Expected fresh storage runs with matching test executable hashes")
        documents.append(dict(run=run.name, sha256=data["sha256"], protocol="storage-scan-v1",
                              pairing=pairing, environment="warm synthetic application data", series=[]))
    with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
        for name, root in fixtures(Path(temp)):
            results = [[], []]
            load = []
            expected = None
            # Warm both builds once. Alternate the leading build on subsequent pairs.
            for i in range(args.pairs + 1):
                for slot in ((0, 1) if i % 2 else (1, 0)):
                    ms, outputs = scan(tests[slot], root)
                    if expected is not None and outputs != expected:
                        raise ValueError(f"Storage counts changed in {name} pair {i}")
                    expected = outputs
                    if i:
                        results[slot].append(ms)
                if psutil:
                    pct = psutil.cpu_percent()
                    if i:
                        load.append(pct)
            for doc, values in zip(documents, results):
                doc["series"].append(dict(case=name, metric="scan", unit="ms", better="lower",
                                          resolution=1, correctness=expected, values=values,
                                          pairHostCpuPct=load))
            print(name, results)
    for run, exe, doc in zip(runs, tests, documents):
        if digest(exe) != doc["sha256"]:
            raise ValueError("Executable changed during measurement")
        write_new(run / "samples.json", doc)


if __name__ == "__main__":
    main()
