"""Bounded read-only sampling of one known Windows process tree. Requires psutil."""
import argparse
import time

from sgt_runs import digest, manifest, now, run_dir, write_new


def sample(ps, root, previous):
    # A PID alone cannot identify a process after restart.
    current = {}
    totals = dict(rss=0, private=0, handles=0, threads=0, cpuSeconds=0, readBytes=0, writeBytes=0)
    skipped = 0
    for process in [root, *root.children(recursive=True)]:
        try:
            with process.oneshot():
                key = (process.pid, process.create_time())
                times = process.cpu_times()
                mem = process.memory_info()
                io = process.io_counters()
                threads = process.num_threads()
                handles = process.num_handles()
            if not process.is_running():
                skipped += 1
                continue
        except (ps.NoSuchProcess, ps.AccessDenied):
            skipped += 1
            continue
        current[key] = (times.user + times.system, io.read_bytes, io.write_bytes)
        totals["rss"] += mem.rss
        totals["private"] += mem.private
        if process is root:
            # Windows tracks these between samples. Child peaks may be at
            # unrelated times, so they cannot be added to a tree total.
            totals["rootPeakCommit"] = mem.peak_pagefile
            totals["rootPeakWorkingSet"] = mem.peak_wset
        totals["threads"] += threads
        totals["handles"] += handles
        if key in previous:
            for field, new, old in zip(("cpuSeconds", "readBytes", "writeBytes"), current[key], previous[key]):
                totals[field] += max(0, new - old)
    totals.update(processes=len(current), skipped=skipped, new=len(current.keys() - previous.keys()),
                  gone=len(previous.keys() - current.keys()))
    return totals, current


def collect(ps, root, duration, interval, reserve):
    start = time.perf_counter()
    rows, previous = [], {}
    ps.cpu_percent()
    reason = "duration"
    try:
        while time.perf_counter() - start < duration:
            if not root.is_running():
                reason = "exited"
                break
            free = ps.virtual_memory().available
            if free < reserve:
                reason = "memory-reserve"
                break
            started = time.perf_counter()
            point, previous = sample(ps, root, previous)
            if (root.pid, root.create_time()) not in previous:
                reason = "lost-root"
                break
            t = time.perf_counter() - start
            point.update(t=round(t, 5), availableBytes=free, hostCpuPct=ps.cpu_percent() if rows else None,
                         observerMs=round((time.perf_counter() - started) * 1000, 2))
            point["cores"] = round(point["cpuSeconds"] / (t - rows[-1]["t"]), 4) if rows else None
            rows.append(point)
            time.sleep(max(0, min(duration - t, interval - (time.perf_counter() - started))))
    except ps.NoSuchProcess:
        reason = "exited"
    except KeyboardInterrupt:
        reason = "interrupted"
    return rows, reason


def quality(rows, interval):
    issues = []
    if len(rows) < 2:
        issues.append("Too few observations")
    if any(row["observerMs"] >= interval * 1000 for row in rows):
        issues.append("Sampler exceeded its interval. Reduce load or increase the interval.")
    if any(row["skipped"] for row in rows):
        issues.append("Process tree was only partially observed")
    busy = [r["hostCpuPct"] for r in rows if r["hostCpuPct"] is not None]
    if len(busy) >= 3 and sum(pct >= 95 for pct in busy) * 2 >= len(busy):
        issues.append("Host CPU saturated. Recheck competing work before attributing cost.")
    return issues


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("run", type=run_dir)
    cli.add_argument("--pid", type=int, required=True)
    cli.add_argument("--seconds", type=int, default=30)
    cli.add_argument("--interval", type=float, default=0.5)
    cli.add_argument("--reserve-mib", type=int, default=2048)
    args = cli.parse_args()
    if not (1 <= args.seconds <= 3600 and 0.1 <= args.interval <= 10 and args.reserve_mib > 0):
        cli.error("Use 1–3600 seconds, a 0.1–10 second interval and a positive reserve")
    import psutil
    data = manifest(args.run)
    root = psutil.Process(args.pid)
    if digest(root.exe()) != data["sha256"]:
        cli.error("PID does not match the executable registered for this run")
    file = args.run / "resources.json"
    if file.exists():
        cli.error("Use a fresh run for a new trace")
    started = now()
    rows, reason = collect(psutil, root, args.seconds, args.interval, args.reserve_mib * 1024**2)
    peaks = {key: max(row[key] for row in rows) for key in
             ("private", "rss", "threads", "handles", "processes", "observerMs")} if rows else {}
    issues = quality(rows, args.interval)
    write_new(file, dict(run=data["run"], started=started, reason=reason, interval=args.interval,
                         peaks=peaks, rows=rows, issues=issues))
    print(f"{reason}, {len(rows)} samples. Peaks {peaks}")
    if issues:
        print("Diagnostic only:", *issues)
    if issues or reason != "duration":
        raise SystemExit(2)


if __name__ == "__main__":
    main()
