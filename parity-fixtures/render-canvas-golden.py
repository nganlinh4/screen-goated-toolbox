"""Regenerates a render fixture's golden.json by drawing its preview.html in
headless Edge or Chrome.

The Screen Recorder preview runs in WebView2, so a Chromium Canvas 2D is the
reference the GPU export must match. Each render-* fixture's preview.html
draws its scene and prints {"userAgent", "golden"} into <pre id="out">; the
golden carries its own description, geometry and cases.

Usage: python parity-fixtures/render-canvas-golden.py <fixture-dir> [browser.exe]
"""

from __future__ import annotations

import html
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from dev_cache_paths import unit_test_parent

CANDIDATES = (
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
)


def find_browser(explicit: str | None) -> str:
    for candidate in ([explicit] if explicit else []) + list(CANDIDATES):
        if candidate and Path(candidate).is_file():
            return candidate
    raise SystemExit("no Edge or Chrome found; pass the browser path")


def render(browser: str, page: Path) -> dict:
    with tempfile.TemporaryDirectory(dir=unit_test_parent()) as profile:
        dom = subprocess.run(
            [
                browser,
                "--headless=new",
                "--disable-gpu",
                "--no-first-run",
                f"--user-data-dir={profile}",
                "--dump-dom",
                page.as_uri(),
            ],
            capture_output=True,
            text=True,
            timeout=120,
            check=True,
        ).stdout
    match = re.search(r'<pre id="out">(.*?)</pre>', dom, re.S)
    if not match:
        raise SystemExit(f"{page} produced no output")
    return json.loads(html.unescape(match.group(1)))


def main() -> None:
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    fixture = Path(sys.argv[1]).resolve()
    browser = find_browser(sys.argv[2] if len(sys.argv) > 2 else None)
    result = render(browser, fixture / "preview.html")
    body = result["golden"]
    golden = {
        "version": 1,
        "description": body.pop("description"),
        "browser": result["userAgent"],
        **body,
    }
    (fixture / "golden.json").write_text(
        json.dumps(golden, indent=1) + "\n", encoding="utf-8", newline="\n"
    )
    print(f"wrote {len(golden['cases'])} cases to {fixture.name} with {browser}")


if __name__ == "__main__":
    main()
