#!/usr/bin/env python3
"""Convert canonical Windows brand PNGs into compact lossless-alpha Android WebP drawables."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

from PIL import Image


REPO_ROOT = Path(__file__).resolve().parents[2]
DRAWABLE_DIR = REPO_ROOT / "mobile/androidApp/src/main/res/drawable-nodpi"
MANIFEST_PATH = REPO_ROOT / "mobile/scripts/brand_drawables_manifest.json"

PAIRS = (
    ("dark", "assets/app-icon-small.png", "sgt_brand_dark.webp", "sgt_brand_dark_splash.webp"),
    ("light", "assets/app-icon-small-light.png", "sgt_brand_light.webp", "sgt_brand_light_splash.webp"),
)
SPLASH_CANVAS_SIZE = 1024
SPLASH_ICON_BOX = (423, 422, 601, 602)


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def clean_alpha(image: Image.Image) -> Image.Image:
    rgba = image.convert("RGBA")
    pixels = rgba.load()
    width, height = rgba.size
    for y in range(height):
        for x in range(width):
            if pixels[x, y][3] == 0:
                pixels[x, y] = (0, 0, 0, 0)
    return rgba


def save_webp(image: Image.Image, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    image.save(target, format="WEBP", lossless=False, quality=95, alpha_quality=100, method=6)


def main() -> None:
    entries: dict[str, dict[str, object]] = {}
    for key, source_rel, icon_name, splash_name in PAIRS:
        source_path = REPO_ROOT / source_rel
        icon_img = clean_alpha(Image.open(source_path))
        icon_out = DRAWABLE_DIR / icon_name
        save_webp(icon_img, icon_out)

        splash_src = DRAWABLE_DIR / splash_name.replace(".webp", ".png")
        if splash_src.is_file():
            splash_img = clean_alpha(Image.open(splash_src))
        else:
            x0, y0, x1, y1 = SPLASH_ICON_BOX
            resized = icon_img.resize((x1 - x0, y1 - y0), Image.Resampling.LANCZOS)
            splash_img = Image.new("RGBA", (SPLASH_CANVAS_SIZE, SPLASH_CANVAS_SIZE), (0, 0, 0, 0))
            splash_img.paste(resized, (x0, y0))
        splash_out = DRAWABLE_DIR / splash_name
        save_webp(splash_img, splash_out)

        entries[key] = {
            "source": source_rel,
            "sourceSha256": sha256_file(source_path),
            "icon": f"mobile/androidApp/src/main/res/drawable-nodpi/{icon_name}",
            "iconSha256": sha256_file(icon_out),
            "iconWidth": icon_img.width,
            "iconHeight": icon_img.height,
            "splash": f"mobile/androidApp/src/main/res/drawable-nodpi/{splash_name}",
            "splashSha256": sha256_file(splash_out),
            "splashWidth": splash_img.width,
            "splashHeight": splash_img.height,
        }

    MANIFEST_PATH.write_text(
        json.dumps({"schemaVersion": 1, "entries": entries}, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"Wrote {MANIFEST_PATH.relative_to(REPO_ROOT)}")


if __name__ == "__main__":
    main()
