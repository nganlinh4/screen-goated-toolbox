"""One retention policy for build-time, scheduled and manual maintenance."""

from __future__ import annotations

import re
import time
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

from .storage import DAY, GIB, Entry


PROFILE = re.compile(r"(?:debug|release(?:-[\w-]+)?)")
TRIPLE = re.compile(r"[\w.]+(?:-[\w.]+){2,}")
INCREMENTAL = re.compile(r"([\w-]+)-[a-z0-9]{12,16}")
LINKED = re.compile(r"(.+)-[0-9a-f]{16}\.exe", re.I)
OUTPUTS = {"build", "deps", ".fingerprint", "examples", "incremental"}


@dataclass(frozen=True)
class Limits:
    high: int = 40 * GIB
    low: int = 30 * GIB
    reserve: int = 20 * GIB
    age_days: int = 14
    cargo_days: int = 7

    def goal(self, total: int, free: int) -> int:
        pressure = total > self.high or free < self.reserve
        return min(self.low, max(0, total + free - self.reserve)) if pressure else total


@dataclass(frozen=True)
class Activity:
    cargo: bool = False
    runtime: bool = False
    commands: str = ""

    def uses(self, path: Path) -> bool:
        return path.as_posix().casefold() in self.commands


@dataclass(frozen=True)
class Candidate:
    entry: Entry
    reason: str
    # Zero means unconditional housekeeping. Positive values apply under pressure.
    priority: int
    profile: Path | None = None
    cargo: bool = False

    def order(self):
        return self.priority, self.entry.newest, self.entry.path


def profiles(lane: Entry):
    for folder in lane.dirs():
        if PROFILE.fullmatch(folder.path.name):
            yield folder
        elif TRIPLE.fullmatch(folder.path.name):
            yield from (p for p in folder.dirs() if PROFILE.fullmatch(p.path.name))


def grouped(entries, pattern: re.Pattern):
    groups = defaultdict(list)
    for entry in entries:
        match = pattern.fullmatch(entry.path.name)
        if match:
            groups[match[1]].append(entry)
    for group in groups.values():
        yield sorted(group, key=lambda e: (e.newest, e.path), reverse=True)


class Policy:
    def __init__(self, limits: Limits, activity: Activity, protect: str, now=None):
        self.limits = limits
        self.activity = activity
        self.protect = protect
        self.now = time.time() if now is None else now
        self.cutoff = self.now - limits.age_days * DAY
        self.cargo_cutoff = self.now - limits.cargo_days * DAY
        self.candidates: list[Candidate] = []
        self.sweep: list[Entry] = []

    def add(self, entry, reason, priority=0, profile=None, cargo=False):
        if entry.blocked or self.activity.uses(entry.path):
            return
        self.candidates.append(Candidate(entry, reason, priority, profile, cargo or bool(profile)))

    def aged_children(self, parent, *, logs_only=False):
        if not parent:
            return
        for item in parent.children.values():
            if logs_only and (item.directory or item.path.suffix.casefold() != ".log"):
                continue
            if item.newest < self.cutoff:
                self.add(item, "expired scratch")

    def managed(self, root: Entry):
        # Only known disposable areas are eligible. Staging contracts, promotion
        # records, manual checkpoints and unrecognized cache areas are retained.
        self.aged_children(root, logs_only=True)
        for name in ("logs", "evidence"):
            bucket = root.child(name)
            if not bucket:
                continue
            if name == "logs":
                self.aged_children(bucket, logs_only=True)
            for item in bucket.children.values():
                if item.path.name.casefold() in ("dev-run-logs", "validation"):
                    self.aged_children(item, logs_only=True)
                elif name == "evidence" and item.newest < self.cutoff:
                    self.add(item, "expired diagnostics")
        for name in ("r", "t"):
            self.aged_children(root.child("performance", name))
        ownership = root.child("performance", "ownership", "windows-target")
        if ownership:
            self.lane(ownership, "ownership")
        for name in ("runtime", "runtime-state"):
            bucket = root.child(name)
            if not bucket or self.activity.runtime:
                continue
            for item in bucket.dirs():
                if item.path.name.casefold() == "staging" or item.newest >= self.cutoff:
                    continue
                if item.child("local-app-data") or item.path.name.startswith("check-native-"):
                    self.add(item, "expired isolated test state")
        packages = root.child("packages")
        if packages:
            for item in packages.dirs():
                name = item.path.name.casefold()
                if name == "jobs":
                    for component in item.dirs():
                        self.aged_children(component)
                elif name not in {"release", "promoted", "promotion", "staging"}:
                    if item.newest < self.cutoff and any(
                        child.path.name.endswith((".zip", ".packages.json"))
                        for child in item.children.values()
                    ):
                        self.add(item, "expired package candidate")
        cargo = root.child("cargo")
        if cargo:
            for lane in cargo.dirs():
                name = lane.path.name.casefold()
                if name in {"dev", "package"}:
                    self.lane(lane, name)
                elif lane.newest < self.cutoff and not any(
                    p.child(".cargo-lock") for p in profiles(lane)
                ):
                    self.add(lane, "expired custom Cargo lane", cargo=True)
                else:
                    self.lane(lane, "custom")
        for item in root.dirs():
            if item.path.name.startswith(("release-test", "target-")) and item.child("debug"):
                if item.newest < self.cutoff and not item.child("debug", ".cargo-lock"):
                    self.add(item, "expired legacy build", cargo=True)
                else:
                    self.lane(item, "custom")

    def lane(self, lane: Entry, name: str):
        if (not lane.blocked and name != self.protect and name in {"dev", "package", "ownership"}
                and not self.activity.uses(lane.path)):
            self.sweep.append(lane)
        for profile in profiles(lane):
            self.profile(profile, name)

    def profile(self, profile: Entry, lane: str):
        path = profile.path
        active = self.activity.uses(path)
        legacy = lane == "checkout"
        if legacy and not profile.child(".cargo-lock"):
            return
        # A previous checkout-local build becomes redundant after consolidation.
        # Only compiler-owned subdirectories go, never the top-level executable,
        # published output, validation evidence, lock files or an entire target.
        cold = profile.newest < self.cutoff and lane != self.protect and not active
        if legacy or cold:
            for item in profile.dirs():
                if item.path.name not in OUTPUTS:
                    continue
                if active and item.path.name != "incremental":
                    continue
                priority = 1 if item.path.name == "incremental" else 2
                if path.name != "debug":
                    priority = 6
                self.add(item, "inactive build" if cold else "old checkout build",
                         0 if cold else priority, path)
            return

        incremental = profile.child("incremental")
        if incremental:
            for group in grouped(incremental.dirs(), INCREMENTAL):
                for index, item in enumerate(group):
                    stale = index >= 2 and item.newest < self.cargo_cutoff
                    priority = 0 if stale else 3 if index >= 2 else 5
                    reason = "superseded incremental" if index >= 2 else "incremental state"
                    self.add(item, reason, priority, path)

        deps = profile.child("deps")
        linked_candidates = len(self.candidates)
        if deps:
            for group in grouped(deps.children.values(), LINKED):
                for exe in group[2:]:
                    if exe.directory or self.activity.uses(exe.path):
                        continue
                    self.add(exe, "superseded executable", profile=path)
                    pdb = deps.child(exe.path.with_suffix(".pdb").name)
                    if pdb and not pdb.directory:
                        self.add(pdb, "superseded program database", profile=path)
            for item in deps.children.values():
                if not item.directory and item.path.name.endswith(".rcgu.o") and item.newest < self.now - DAY:
                    self.add(item, "abandoned object", profile=path)
        # Last resort when incremental files alone cannot restore headroom.
        # Avoid overlapping a directory with any individual files above.
        if lane != self.protect and not active and profile.child(".cargo-lock"):
            whole_deps = len(self.candidates) == linked_candidates
            for name in ("examples", "build", "deps"):
                item = profile.child(name)
                if item and (name != "deps" or whole_deps):
                    self.add(item, "cold compiler output", 7, path)

    def eligible(self):
        for candidate in sorted(self.candidates, key=Candidate.order):
            if self.activity.cargo and candidate.cargo:
                continue
            yield candidate
