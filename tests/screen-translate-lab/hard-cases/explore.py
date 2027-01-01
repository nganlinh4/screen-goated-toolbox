"""Look for new mistakes on screens that nobody designed.

    python explore.py [--first SEED] [--count N]     read new random screens, worst mistakes last
    python explore.py --keep SEED                    make a screen a permanent case, then run build.py

The same seed always draws the same screen on the same PC. Without --first, each day
starts at other seeds. Images and keys go to `random/` beside the scores; a run replaces
the one before it.
"""
from __future__ import annotations

import argparse
import asyncio
import json
import time
from pathlib import Path

from playwright.async_api import async_playwright

from build import options_of, random_address, render
from cases import KEYS
from score import line, score, table
from worker import Worker

SEEDS = Path(__file__).with_name("random-seeds.json")
FOLDER = KEYS / "random"
AT_ONCE = 4


def keep(seed: int) -> None:
    seeds = json.loads(SEEDS.read_text(encoding="utf-8"))
    SEEDS.write_text(json.dumps(sorted({*seeds, seed})) + "\n", encoding="utf-8", newline="\n")
    print(f"random-{seed} is a permanent case now. Run: python build.py random-{seed}")


async def draw(seeds: list[int]) -> dict[int, dict]:
    """Render the screens, save them, and return their answer keys."""
    FOLDER.mkdir(parents=True, exist_ok=True)
    for old in FOLDER.glob("random-*"):
        old.unlink()
    gate, keys = asyncio.Semaphore(AT_ONCE), {}

    async def one(browser, seed: int) -> None:
        async with gate:
            page = await browser.new_page()
            options = await options_of(page, random_address(seed))
            await page.close()
            name = options.pop("case")
            image, key = await render(browser, random_address(seed), name, options, {})
        image.save(FOLDER / f"{name}.jpg", quality=97, subsampling=0)
        (FOLDER / f"{name}.json").write_text(json.dumps(key, ensure_ascii=False), encoding="utf-8")
        keys[seed] = key | {"name": f"{name} {options.get('damage', 'clean').split(':')[0]}"}

    async with async_playwright() as playwright:
        browser = await playwright.chromium.launch()
        await asyncio.gather(*(one(browser, seed) for seed in seeds))
    return keys


def lost_share(mistake: list[str]) -> float:
    shown, read = mistake
    return 1 - len(set(shown) & set(read)) / max(1, len(set(shown)))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--first", type=int, default=int(time.time() // 86400) * 100)
    parser.add_argument("--count", type=int, default=12)
    parser.add_argument("--keep", type=int)
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--models", type=Path)
    parser.add_argument("--runtime", type=Path)
    options = parser.parse_args()
    if options.keep is not None:
        return keep(options.keep)
    keys = asyncio.run(draw(list(range(options.first, options.first + options.count))))
    records = []
    with Worker(options.worker, options.models, options.runtime) as worker:
        for _, key in sorted(keys.items()):
            result = worker.capture((FOLDER / f"{key['name'].split()[0]}.jpg").read_bytes())
            if result.error:
                raise SystemExit(f"{key['name']}: {result.error}")
            records.append(score(key, result) | {"total_ms": result.total_ms, "name": key["name"]})
            print(line(key["name"], records[-1]), flush=True)
    print(line("all", {field: sum(r[field] for r in records) for field in ("characters", "missed", "wrong", "invented", "total_ms")}))
    table(records, "by_script")
    print("What makes a line hard:")
    table(records, "by_hard")
    print("Lines that were read worst:")
    worst = [(lost_share(mistake), record["name"], *mistake) for record in records for mistake in record["mistakes"]]
    for share, name, shown, read in sorted(worst)[-25:]:
        print(f"  {name}: {shown[:70]}  =>  {read[:70]}")


if __name__ == "__main__":
    main()
