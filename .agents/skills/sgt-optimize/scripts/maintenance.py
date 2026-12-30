"""Small, rolling maintenance hints. Never delete tests or change budgets here."""
from collections import defaultdict
from datetime import datetime, timedelta, timezone
import re

from sgt_runs import read, redirected, state_dir, write_new

WINDOW = 8
NOTE_LIMIT = 320
SIGNALS = ("fixed", "caught", "clean", "duplicate", "noisy", "blocked")


def observation(data, probe, signal, seconds):
    if not re.fullmatch("[a-z][a-z0-9-]{0,47}", probe) or signal not in SIGNALS:
        raise ValueError("Use a stable probe name and a known result")
    stamp = datetime.now(timezone.utc)
    elapsed = (stamp - datetime.fromisoformat(data["started"])).total_seconds()
    if seconds is None:
        seconds = max(1, round(elapsed))
    if seconds <= 0:
        raise ValueError("Expected a positive cost in seconds")
    return dict(probe=probe, signal=signal, seconds=seconds, run=data["run"], time=stamp.isoformat())


def append(history, row):
    unique = [item for item in history if item["run"] != row["run"]]
    return (unique + [row])[-WINDOW:]


def due(history, last, today):
    fresh = [datetime.fromisoformat(row["time"]) for row in history
             if not last or row["time"] > last]
    if not fresh:
        return False
    anchor = datetime.fromisoformat(last) if last else min(fresh)
    return len(fresh) >= 5 or today - anchor >= timedelta(days=14)


def suggestions(history, since=None):
    groups = defaultdict(list)
    for row in history:
        groups[row["probe"]].append(row)
    for probe, rows in sorted(groups.items(), key=lambda p: -sum(r["seconds"] for r in p[1])):
        # Filter groups, not rows. Older observations still inform a new trend.
        if since and rows[-1]["time"] <= since:
            continue
        signals = [row["signal"] for row in rows]
        useful = sum(s in ("fixed", "caught") for s in signals)
        cost = sum(row["seconds"] for row in rows)
        if len(rows) >= 2 and all(s == "duplicate" for s in signals[-2:]):
            action = "verify overlap and consolidate"
        elif len(rows) >= 2 and all(s in ("noisy", "blocked") for s in signals[-2:]):
            action = "repair or narrow the probe"
        elif len(rows) >= 3 and cost >= 120 and all(s == "clean" for s in signals[-3:]):
            action = "consider a cheaper smoke plus targeted deep checks"
        else:
            action = "keep"
        yield f"{probe}  {cost}s / {len(rows)} runs  {useful} confirmed  {action}"


def review(ledgers, note=None, automatic=False, *, show_all=False):
    file = state_dir(create=bool(note)) / "review.json"
    if file.exists() and redirected(file):
        raise ValueError("Unexpected review file")
    prior = read(file) if file.exists() else {}
    history = sorted((row for file_path in ledgers if file_path.exists()
                      for row in read(file_path)["history"]), key=lambda row: row["time"])
    last = prior.get("time")
    pending = due(history, last, datetime.now(timezone.utc))
    if automatic:
        if pending:
            print("Maintenance due. Run inventory.py review to inspect recent evidence.")
        return
    print("Maintenance due" if pending else "No scheduled review due")
    if prior:
        print(f"Last decision: {prior['note']}")
    for line in suggestions(history, None if show_all else last):
        print(line)
    if note is not None:
        if not note.strip() or len(note) > NOTE_LIMIT:
            raise ValueError(f"Record a decision in 1–{NOTE_LIMIT} characters")
        temp = file.with_suffix(".tmp")
        write_new(temp, dict(time=datetime.now(timezone.utc).isoformat(), note=note.strip()))
        temp.replace(file)
