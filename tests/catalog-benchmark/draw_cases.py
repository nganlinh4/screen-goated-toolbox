"""Draw the benchmark images that we made ourselves, with exact answers.

    python draw_cases.py [case-id ...]

Each page in `scenes/` is one image. The tools of the hard screens render it, so the text,
the boxes of text lines and the box to click come from the page and not from a reader.
Prints what belongs in manifest.json. Needs Windows, Playwright and a network connection.
"""
from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path

from playwright.async_api import async_playwright

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "screen-translate-lab/hard-cases"))

from build import SHOW_ONLY, options_of, render

TARGET_BOX = """() => {
  const target = document.querySelector('[data-target]');
  if (!target) return null;
  const box = target.getBoundingClientRect();
  return [box.left, box.top, box.width, box.height].map(Math.round);
}"""


def line_box(region: dict) -> list[int]:
    """Left, top, width and height around the letters of one line."""
    left, top = (min(glyph[side] for glyph in region["glyphs"]) for side in (1, 2))
    right, bottom = (max(glyph[side] for glyph in region["glyphs"]) for side in (3, 4))
    return [round(left), round(top), round(right - left), round(bottom - top)]


async def draw(browser, address: str, page) -> dict:
    options = await options_of(page, address)
    name = options.pop("case")
    width, height = map(int, options["size"].split("x"))
    await page.set_viewport_size({"width": width, "height": height})
    await page.evaluate(SHOW_ONLY, {"name": name, "natives": {}})
    target = await page.evaluate(TARGET_BOX)
    image, key = await render(browser, address, name, options, {})
    path = HERE / "images" / options["image"]
    image.save(path, **({"quality": 90} if path.suffix == ".jpg" else {"optimize": True}))
    answer = {"id": name, "image": f"images/{options['image']}"}
    if target:
        return answer | {"box_px": target}
    if "localization" in options["tags"]:
        return answer | {"regions": [{"source_text": region["text"], "box_px": line_box(region)} for region in key["regions"]]}
    return answer | {"reference": "\n".join(region["text"] for region in key["regions"])}


async def main(wanted: list[str]) -> None:
    async with async_playwright() as playwright:
        browser = await playwright.chromium.launch()
        page = await browser.new_page()
        for path in sorted((HERE / "scenes").glob("*.html")):
            if wanted and (await options_of(page, path.as_uri()))["case"] not in wanted:
                continue
            print(json.dumps(await draw(browser, path.as_uri(), page), ensure_ascii=False, indent=1))


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1:]))
