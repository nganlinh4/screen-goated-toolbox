"""Build the hard screens and record where every character really is.

    python build.py [case-name ...]                 render the constructed screens
    python build.py --page NAME URL WIDTHxHEIGHT    capture a public web page once

Needs Windows, Playwright with Chromium, and a network connection for web fonts.
A captured page changes with time, so its first capture stays the reference.
"""
from __future__ import annotations

import asyncio
import io
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image
from playwright.async_api import async_playwright

from cases import number_for, write_case

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts"))
from dev_cache_paths import unit_test_parent

HERE = Path(__file__).resolve().parent
TRUTH = (HERE / "truth.js").read_text(encoding="utf-8")
SHOW_ONLY = """async ({name, natives}) => {
  for (const s of document.querySelectorAll('section'))
    s.style.cssText = s.dataset.case === name ? 'position:absolute;inset:0;overflow:hidden' : 'display:none';
  for (const i of document.querySelectorAll('img[data-native]')) i.src = natives[i.dataset.native];
  await document.fonts.ready;
  await Promise.all([...document.images].map(i => i.decode()));
}"""


def compress(image: Image.Image, quality: int) -> Image.Image:
    buffer = io.BytesIO()
    image.save(buffer, "JPEG", quality=quality)
    return Image.open(buffer).convert("RGB")


def draw_native_dialogs(folder: Path) -> dict[str, tuple[str, dict]]:
    script = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]
    subprocess.run([*script, str(HERE / "native.ps1"), "-Output", str(folder)], check=True)
    return {
        path.stem: (path.with_suffix(".png").as_uri(), json.loads(path.read_text(encoding="utf-8")))
        for path in folder.glob("*.json")
    }


def report(case: str, name: str, image: Image.Image, key: dict) -> str:
    characters = sum(len(region["glyphs"]) for region in key["regions"])
    return f"{case} {name}: {image.width}x{image.height}, {len(key['regions'])} lines, {characters} characters"


async def render(browser, path: Path, name: str, options: dict, natives: dict) -> str:
    width, height = map(int, options["size"].split("x"))
    page = await browser.new_page(viewport={"width": width, "height": height})
    try:
        await page.goto(path.as_uri(), wait_until="networkidle", timeout=60_000)
        images = {key: uri for key, (uri, _) in natives.items()}
        await page.evaluate(SHOW_ONLY, {"name": name, "natives": images})
        await page.wait_for_timeout(500)
        keys = {key: truth for key, (_, truth) in natives.items()}
        key = await page.locator("section").first.evaluate(TRUTH, {"natives": keys})
        image = Image.open(io.BytesIO(await page.screenshot())).convert("RGB")
    finally:
        await page.close()
    key |= {"truth": "constructed", "tags": options["tags"].split(",")}
    if "jpeg" in options:
        image = compress(image, int(options["jpeg"]))
    return report(write_case(name, image, key), name, image, key)


async def capture_page(browser, name: str, url: str, size: str) -> str:
    width, height = map(int, size.split("x"))
    page = await browser.new_page(viewport={"width": width, "height": height})
    try:
        await page.goto(url, wait_until="load", timeout=60_000)
        await page.wait_for_timeout(4000)
        freeze = "*,*::before,*::after{animation-play-state:paused!important;transition:none!important}"
        await page.add_style_tag(content=freeze)
        shot = await page.screenshot(animations="disabled")
        key = await page.locator("body").evaluate(TRUTH, {"live": True})
        # Moving parts would put the key and the picture out of step.
        if shot != await page.screenshot(animations="disabled"):
            print("warning: the page changed while it was read; check its key by eye")
    finally:
        await page.close()
    image = Image.open(io.BytesIO(shot)).convert("RGB")
    key |= {"truth": "page text", "source": url, "tags": ["web", "real"]}
    return report(write_case(name, image, key), name, image, key)


async def main(arguments: list[str]) -> None:
    async with async_playwright() as playwright:
        browser = await playwright.chromium.launch()
        if arguments[:1] == ["--page"]:
            print(await capture_page(browser, *arguments[1:4]))
            return
        probe = await browser.new_page()
        jobs = []
        for path in sorted(HERE.glob("*.html")):
            await probe.goto(path.as_uri(), wait_until="domcontentloaded")
            options = await probe.locator("section").evaluate("s => ({...s.dataset})")
            jobs.append((path, options.pop("case"), options))
        unknown = set(arguments) - {name for _, name, _ in jobs}
        if unknown:
            raise SystemExit(f"Unknown cases: {', '.join(sorted(unknown))}")
        jobs = [job for job in jobs if not arguments or job[1] in arguments]
        for _, name, _ in jobs:
            number_for(name)
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder:
            natives = draw_native_dialogs(Path(folder))
            for line in await asyncio.gather(*(render(browser, *job, natives) for job in jobs)):
                print(line)


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1:]))
