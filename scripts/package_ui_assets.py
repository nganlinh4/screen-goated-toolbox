#!/usr/bin/env python3
"""Create deterministic, content-addressed UI/font/result-rendering asset packs."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import zipfile
from datetime import datetime, timezone
from pathlib import Path

if __package__:
    from .dev_cache_paths import managed_cache_root, require_repo_or_managed_cache
else:
    from dev_cache_paths import managed_cache_root, require_repo_or_managed_cache

REPOSITORY = "nganlinh4/screen-goated-toolbox"
PRODUCTION_TAG = "sgt-runtime-bundles"
FIXED_TIMESTAMP = (1980, 1, 1, 0, 0, 0)
RELEASE_PREFIX = f"https://github.com/{REPOSITORY}/releases/download/{PRODUCTION_TAG}/"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build_zip(output: Path, asset_prefix: str, entries: list[tuple[str, bytes]]) -> dict:
    if not entries or any(not data for _, data in entries):
        raise ValueError(f"Missing or empty UI asset input for {asset_prefix}")
    seen = set()
    for rel, _ in entries:
        if (
            any(ch in rel for ch in ("\\", ":", "\0"))
            or any(part in ("", ".", "..") for part in rel.split("/"))
            or rel.casefold() in seen
        ):
            raise ValueError(f"Invalid or repeated UI asset path: {rel}")
        seen.add(rel.casefold())
    ordered = sorted(entries, key=lambda item: item[0])
    tmp = output / f".{asset_prefix}.zip.tmp"
    tmp.unlink(missing_ok=True)
    with zipfile.ZipFile(
        tmp, mode="w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
    ) as archive:
        for rel, data in ordered:
            info = zipfile.ZipInfo(rel, FIXED_TIMESTAMP)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, data)
    archive_bytes = tmp.read_bytes()
    archive_hash = sha256(archive_bytes)
    asset = f"{asset_prefix}-{archive_hash[:16]}.zip"
    target = output / asset
    if target.exists() and target.read_bytes() != archive_bytes:
        raise RuntimeError(f"refusing to replace existing immutable asset {target}")
    if not target.exists():
        target.write_bytes(archive_bytes)
    tmp.unlink()
    files = [
        {"path": rel, "sizeBytes": len(data), "sha256": sha256(data)}
        for rel, data in ordered
    ]
    return {
        "asset": asset,
        "downloadUrl": RELEASE_PREFIX + asset,
        "sizeBytes": len(archive_bytes),
        "sha256": archive_hash,
        "unpackedSizeBytes": sum(item["sizeBytes"] for item in files),
        "files": files,
    }


def collect_dir_entries(root: Path, prefix: str = "") -> list[tuple[str, bytes]]:
    entries: list[tuple[str, bytes]] = []
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"Unexpected link in UI assets: {path}")
        if not path.is_file():
            continue
        rel = path.relative_to(root).as_posix()
        entries.append((f"{prefix}{rel}", path.read_bytes()))
    return entries


def build_fonts_packs(repo: Path, output: Path) -> dict:
    win = build_zip(
        output,
        "sgt-fonts-windows-v1",
        [
            ("GoogleSansFlex-Shell.ttf", (repo / "assets/GoogleSansFlex-Shell.ttf").read_bytes()),
            ("GoogleSansFlex-Web.woff2", (repo / "assets/GoogleSansFlex-Web.woff2").read_bytes()),
        ],
    )
    android = build_zip(
        output,
        "sgt-fonts-android-v1",
        [
            ("google_sans_flex.ttf", (repo / "assets/GoogleSansFlex-Android.ttf").read_bytes()),
            ("GoogleSansFlex.woff", (repo / "assets/GoogleSansFlex-UI.woff").read_bytes()),
        ],
    )
    return {
        "schemaVersion": 1,
        "version": "1",
        "windows": {"id": "product-fonts-windows", **win},
        "android": {"id": "product-fonts-android", **android},
    }


def build_result_assets_pack(repo: Path, output: Path) -> dict:
    vendor = repo / "src/overlay/result/scene_compositor/vendor"
    katex_dir = vendor / "katex"
    katex_license = (katex_dir / "KATEX-LICENSE.txt").read_text("utf-8")
    katex_js = (katex_dir / "katex-0.19.2.min.js").read_text("utf-8")
    katex_css_raw = (katex_dir / "katex-0.19.2.min.css").read_text("utf-8")
    katex_css = re.sub(
        r'src:url\(fonts/([^)]+\.woff2)\) format\("woff2"\)(?:,url\([^)]+\) format\("[^"]+"\))*',
        r"src:url('katex-fonts/\1') format('woff2')",
        katex_css_raw,
    )
    grid_licenses = "\n".join(
        [
            (vendor / "GRIDJS-LICENSE.txt").read_text("utf-8"),
            (vendor / "PREACT-LICENSE.txt").read_text("utf-8"),
        ]
    )
    grid_js = (vendor / "gridjs-6.2.0.min.js").read_text("utf-8")
    grid_css = (vendor / "gridjs-6.2.0.min.css").read_bytes()

    entries: list[tuple[str, bytes]] = [
        ("katex/katex.min.js", f"/*\n{katex_license}\n*/\n{katex_js}".encode("utf-8")),
        ("katex/katex.min.css", katex_css.encode("utf-8")),
        ("gridjs/gridjs.min.js", f"/*\n{grid_licenses}\n*/\n{grid_js}".encode("utf-8")),
        ("gridjs/gridjs.min.css", grid_css),
    ]
    for font_file in sorted((katex_dir / "fonts").glob("*.woff2")):
        entries.append((f"katex/fonts/{font_file.name}", font_file.read_bytes()))

    pack = build_zip(output, "sgt-result-assets-v1", entries)
    return {
        "schemaVersion": 1,
        "version": "1",
        "resultAssets": {"id": "result-rendering-assets", **pack},
    }


def build_android_web_assets_packs(repo: Path, output: Path) -> dict:
    pdj = build_zip(
        output,
        "sgt-android-prompt-dj-v1",
        collect_dir_entries(repo / "mobile/web-assets/promptdj"),
    )
    viewer = build_zip(
        output,
        "sgt-android-model-viewer-v1",
        collect_dir_entries(repo / "3d-generator-ui/viewer-dist/creation_model_viewer"),
    )
    return {
        "schemaVersion": 1,
        "version": "1",
        "promptDj": {"id": "android-prompt-dj-web", **pdj},
        "creationModelViewer": {"id": "android-model-viewer-web", **viewer},
    }


BUILDERS = {
    "fonts": build_fonts_packs,
    "result-assets": build_result_assets_pack,
    "android-web-assets": build_android_web_assets_packs,
}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir")
    parser.add_argument("--component", choices=BUILDERS)
    parser.add_argument("--require-delivery", action="store_true")
    args = parser.parse_args()

    repo = Path(__file__).resolve().parents[1]
    if args.output_dir:
        output = require_repo_or_managed_cache(repo, repo / args.output_dir, "ui-assets output")
    else:
        stamp = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S-%f")
        output = require_repo_or_managed_cache(
            repo, managed_cache_root() / "packages" / "jobs" / "ui-assets" / stamp, "ui-assets output"
        )
    output.mkdir(parents=True, exist_ok=True)

    # component_release.py owns remote writes, staged read-back and promotion.
    for name, build in BUILDERS.items():
        if args.component and name != args.component:
            continue
        doc = build(repo, output)
        rel = f"component-delivery/{name}-v1.json"
        destination = output / f"{name}.packages.json"
        destination.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
        if args.require_delivery and json.loads((repo / rel).read_text("utf-8")) != doc:
            raise ValueError(f"Rebuilt bytes differ from {rel}")
        print(destination)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        raise SystemExit(1)
