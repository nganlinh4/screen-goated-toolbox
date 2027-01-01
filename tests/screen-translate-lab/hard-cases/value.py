"""Show which screens earn their place: what each one reveals that the others do not.

    python value.py RESULT        a name given to score.py --save

Screens are taken greedily, always the one that adds most different mistakes next. A
screen at the bottom that adds nothing, for several readers, can go.
"""
from __future__ import annotations

import difflib
import json
import sys

from cases import KEYS


def confusions(shown: str, read: str) -> set[tuple[str, str]]:
    """The pieces of text that were swapped for others, lost, or added."""
    steps = difflib.SequenceMatcher(None, shown, read, autojunk=False).get_opcodes()
    return {(shown[a:b][:3], read[c:d][:3]) for kind, a, b, c, d in steps if kind != "equal"}


def main() -> None:
    records = json.loads((KEYS / "results" / f"{sys.argv[1]}.json").read_text(encoding="utf-8"))
    left = {name: set().union(*(confusions(*mistake) for mistake in record["mistakes"])) for name, record in records.items()}
    known: set[tuple[str, str]] = set()
    total = len(set().union(*left.values()))
    print(f"{total} different mistakes")
    while left:
        name = max(left, key=lambda name: len(left[name] - known))
        found = left.pop(name)
        new, known = len(found - known), known | found
        labels = sorted(label for label, (_, missed, wrong) in records[name]["by_hard"].items() if missed or wrong)
        print(f"  {name:28} {len(found):4} mistakes, {new:4} new, {len(known) / max(1, total):6.1%} so far  {', '.join(labels)}")


if __name__ == "__main__":
    main()
