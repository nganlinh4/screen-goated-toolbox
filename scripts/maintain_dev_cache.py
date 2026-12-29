"""Shared command-line entry point for SGT development maintenance."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path

from cache_maintenance import maintenance
from cache_maintenance.policy import Limits, Policy
from cache_maintenance.storage import GIB, LockBusy, check_path, exclusive_file


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("Status", "Configure", "Prune"))
    parser.add_argument("--cache-root", required=True, type=Path)
    parser.add_argument("--protect", choices=("none", "dev", "package"), default="none")
    parser.add_argument("--max-gib", type=int, default=40)
    parser.add_argument("--target-gib", type=int)
    parser.add_argument("--reserve-gib", type=int, default=20)
    parser.add_argument("--age-days", type=int, default=14)
    parser.add_argument("--cargo-days", type=int, default=7)
    parser.add_argument("--sweep", action="store_true")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--scheduled", action="store_true")
    args = parser.parse_args()
    if args.target_gib is None:
        args.target_gib = args.max_gib * 3 // 4
    if not 1 <= args.target_gib < args.max_gib <= 200 or not 0 <= args.reserve_gib <= 200:
        parser.error("Invalid disk limits")
    if not 1 <= min(args.age_days, args.cargo_days) <= max(args.age_days, args.cargo_days) <= 365:
        parser.error("Invalid retention period")
    limits = Limits(args.max_gib * GIB, args.target_gib * GIB, args.reserve_gib * GIB,
                    args.age_days, args.cargo_days)
    repo = Path(__file__).resolve().parents[1]
    cache = args.cache_root.absolute()
    default = maintenance.cache_location(repo, cache)
    if args.action == "Configure" and not default:
        parser.error("Only the default cache can configure this checkout")
    with ExitStack() as stack:
        if args.apply and args.action != "Status":
            cache.mkdir(parents=True, exist_ok=True)
            check_path(cache, cache)
            try:
                stack.enter_context(exclusive_file(cache / ".maintenance.lock", create=True))
            except LockBusy as error:
                print(f"Another maintenance pass holds the cache lock: {error}")
                return 75 if args.scheduled or args.action == "Configure" else 0
            if default:
                maintenance.configure(repo, cache)
        if args.action == "Configure":
            print(f"Managed Cargo target: {cache / 'cargo' / 'dev'}")
            return 0
        return maintain(repo if default else None, cache, limits, args)


def maintain(repo, cache, limits, args):
    data, managed, local = maintenance.inspect(cache, repo)
    free = shutil.disk_usage(next(p for p in (cache, *cache.parents) if p.exists())).free
    maintenance.report(data, cache, free, limits)
    if args.action == "Status":
        return 0

    active = maintenance.activity()
    policy = Policy(limits, active, args.protect)
    if managed:
        policy.managed(managed)
    for profile in local:
        policy.profile(profile, "checkout")
    goal = limits.goal(data.total, free)
    if goal != data.total:
        print(f"Disk pressure. Pruning toward {goal / GIB:.2f} GiB.")
    if active.cargo:
        print("Build active. Deferred compiler maintenance. Other disposable areas remain eligible.")
    if active.runtime:
        print("SGT running. Preserving runtime state and in-use paths.")
    projected, deferred = maintenance.execute(policy, data, cache, repo, goal, args.apply)
    if args.sweep and repo and not active.cargo and not deferred:
        deferred = maintenance.sweep(policy.sweep, cache, repo, limits.cargo_days, args.apply)
    if args.apply:
        after = projected
        if projected != data.total or args.sweep or deferred:
            after = maintenance.inspect(cache, repo)[0].total
        print(f"After maintenance {after / GIB:.2f} GiB. "
              f"Cache reduction {(data.total - after) / GIB:.2f} GiB. "
              f"Volume free {shutil.disk_usage(cache).free / GIB:.2f} GiB.")
    else:
        after = projected
        print(f"Dry run. Projected {after / GIB:.2f} GiB before optional Cargo sweep. "
              f"Reclaimable {(data.total - after) / GIB:.2f} GiB.")
    if after > goal:
        print("Target not reached. Retained active, protected or unrecognized data.")
    if args.scheduled and (active.cargo or deferred):
        return 75
    if args.scheduled and args.apply and (after > limits.high or shutil.disk_usage(cache).free < limits.reserve):
        print("Storage limits are still exceeded after all eligible cleanup.")
        return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"Maintenance failed: {error}", file=sys.stderr)
        sys.exit(1)
