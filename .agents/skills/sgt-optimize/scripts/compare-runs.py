"""Compare matched measurements. Keep observed changes separate from acceptance."""
import argparse
import math
import statistics as stats

import artifact_size
from sgt_runs import ROOT, evidence, manifest, read, run_dir, write_new


def summarize(before, after, higher, floor, resolution=0):
    n = len(before)
    if not 3 <= n <= 5000 or n != len(after):
        raise ValueError("Expected 3–5000 matched observations")
    if any(type(x) not in (int, float) or not math.isfinite(x) or x < 0 for x in before + after):
        raise ValueError("Invalid measurement")
    base, candidate = stats.median(before), stats.median(after)
    gains = [(b - a) if higher else (a - b) for a, b in zip(before, after)]
    delta = stats.median(gains)
    mad = stats.median(abs(x - delta) for x in gains)
    wins = sum(x > 0 for x in gains)
    losses = sum(x < 0 for x in gains)
    # A repeatability screen, not a statistical guarantee. Exact ties add
    # no evidence for either direction. Keep raw observations in the report.
    verdict = "inconclusive"
    if n >= 7 and abs(delta) > max(resolution, 2 * mad, base * floor) and max(wins, losses) >= 0.8 * n:
        if wins > losses and (candidate > base if higher else candidate < base):
            verdict = "improved"
        if losses > wins and (candidate < base if higher else candidate > base):
            verdict = "regressed"
    return dict(pairs=n, baseline=base, candidate=candidate,
                changePct=round((candidate - base) / base * 100, 2) if base else None,
                pairedGain=delta, medianAbsoluteDeviation=mad, wins=wins, losses=losses,
                baselineRange=[min(before), max(before)], candidateRange=[min(after), max(after)],
                verdict=verdict)


def index(series):
    rows = {}
    for item in series:
        key = item["case"], item["metric"]
        if key in rows or not all(key) or not item["unit"] or item["better"] not in ("lower", "higher"):
            raise ValueError("Missing or duplicate metric, unit or direction")
        if not item["correctness"] or not isinstance(item["values"], list):
            raise ValueError("Missing result check or measurement list")
        rows[key] = item
    if not rows:
        raise ValueError("No measurements")
    return rows


def compare(a, b, floor=0.05):
    if not 0 <= floor < 1:
        raise ValueError("Effect floor must be a fraction from 0 to below 1")
    for field in ("flow", "machine", "profile"):
        if not a[field] or a[field] != b[field]:
            raise ValueError(f"Different {field}")
    left, right = a["samples"], b["samples"]
    for field in ("protocol", "environment", "pairing"):
        if not left[field] or left[field] != right[field]:
            raise ValueError(f"Different {field}")
    before, after = index(left["series"]), index(right["series"])
    if before.keys() != after.keys():
        raise ValueError("Unmatched cases or metrics")
    rows = []
    for key, old in before.items():
        new = after[key]
        for field in ("unit", "better", "correctness"):
            if old[field] != new[field]:
                raise ValueError(f"Different {field} in {key}")
        resolution = old.get("resolution", 0)
        if resolution != new.get("resolution", 0) or resolution < 0 or not math.isfinite(resolution):
            raise ValueError("Invalid measurement resolution")
        result = summarize(old["values"], new["values"], old["better"] == "higher", floor, resolution)
        for item in (old, new):
            load = item.get("pairHostCpuPct", [])
            if load and (len(load) != result["pairs"] or any(not 0 <= x <= 100 for x in load)):
                raise ValueError("Invalid host CPU readings")
            if load and stats.median(load) >= 95:
                result["verdict"] = "diagnostic only (busy host)"
        rows.append(dict(case=key[0], metric=key[1], unit=old["unit"], better=old["better"], **result))
    return rows


def load(folder):
    data = manifest(folder)
    samples = read(evidence(folder, "samples.json"))
    if samples["run"] != data["run"] or samples["sha256"] != data["sha256"]:
        raise ValueError("Samples do not identify the tested artifact")
    return dict(data, samples=samples)


def size_signal(before, after, contract):
    # Old timing runs have no size metadata. Keep their evidence usable.
    if "artifactBytes" not in before or "artifactBytes" not in after:
        return None, False
    rows = artifact_size.compare(before, after, contract)
    note = ", ".join(f"{r['metric']} {r['delta']:+,} B" for r in rows if r["metric"] == "Artifact" or r["delta"])
    if after["kind"] == "artifact":
        note += ". Check optimized builds for distribution impact"
    over = [r["metric"] for r in rows if r["status"] == "over budget"]
    if over:
        note += ". Over budget for " + ", ".join(over)
    return note + ".", bool(over)


def save_comparison(folder, name, report):
    try:
        write_new(folder / name, report)
    except FileExistsError:
        if read(evidence(folder, name)) != report:
            raise SystemExit(f"{name} contains a different comparison. Use fresh candidate evidence.") from None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=run_dir)
    parser.add_argument("candidate", type=run_dir)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--floor", type=float, default=0.05)
    mode.add_argument("--size", action="store_true", help="Compare exact artifact bytes without timing samples")
    args = parser.parse_args()
    if args.baseline == args.candidate:
        parser.error("Select two distinct runs")
    contract = read(ROOT / "scripts/performance-contract.json")
    if args.size:
        a, b = manifest(args.baseline), manifest(args.candidate)
        rows = artifact_size.compare(a, b, contract)
        save_comparison(args.candidate, "size.json", dict(schema=1, baseline=a, candidate=b, comparisons=rows))
        for row in rows:
            print("{metric} {baseline:,} -> {candidate:,} bytes ({delta:+,})  {status}".format(**row))
        if any(r["status"] == "over budget" for r in rows):
            raise SystemExit(2)
        return
    a, b = load(args.baseline), load(args.candidate)
    rows = compare(a, b, args.floor)
    report = dict(schema=1, baseline=a, candidate=b, effectFloor=args.floor, comparisons=rows)
    note, over_budget = size_signal(a, b, contract)
    if note:
        report["sizeNote"] = note
        print(note)
    save_comparison(args.candidate, "comparison.json", report)
    for row in rows:
        print("{case} {metric} ({unit}) {baseline:g} -> {candidate:g}  {verdict}".format(**row))
    if over_budget or any(r["verdict"] == "regressed" for r in rows):
        raise SystemExit(2)


if __name__ == "__main__":
    main()
