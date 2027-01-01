"""python prepare.py: downloads the icon packs and lists the fonts of this PC by script."""

import base64
import hashlib
import io
import json
import tarfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import KEPT, LAB, LEARN, folder
from fontTools.ttLib import TTCollection, TTFont

NEEDED = {
    "latin": "AaQg08%",
    "viet": "ảộưđ",
    "ja": "あ検索ア",
    "zh": "设置检",
    "ko": "가확인",
    "other": "ЖдΩ",
}
SYMBOLS = ("symbol", "icon", "emoji", "wingding", "webding", "marlett", "mdl2", "holo", "barcode", "extra")


def download(family: str, version: str, integrity: str) -> None:
    if folder(family).is_dir():
        return
    archive = f"{family.rsplit('/', 1)[-1]}-{version}.tgz"
    with urllib.request.urlopen(f"https://registry.npmjs.org/{family}/-/{archive}", timeout=120) as answer:
        data = answer.read()
    if integrity != "sha512-" + base64.b64encode(hashlib.sha512(data).digest()).decode():
        raise SystemExit(f"{family} {version} is not the pinned archive")
    with tarfile.open(fileobj=io.BytesIO(data)) as files:
        files.extractall(folder(family), filter="data")


def fonts() -> dict[str, list[str]]:
    found = {script: set() for script in NEEDED}
    for path in Path("C:/Windows/Fonts").glob("*.[tTo][tT][fFcC]"):
        try:
            faces = (
                TTCollection(path, lazy=True).fonts
                if path.suffix.lower() == ".ttc"
                else [TTFont(path, lazy=True)]
            )
            named = [(face["name"].getBestFamilyName(), face.getBestCmap()) for face in faces]
        except Exception as error:  # Windows also keeps fonts here that fontTools cannot read.
            print(f"{path.name} left out: {error}")
            continue
        for name, characters in named:
            if name and characters and not any(word in name.lower() for word in SYMBOLS):
                for script, needed in NEEDED.items():
                    if all(ord(one) in characters for one in needed):
                        found[script].add(name)
    return {script: sorted(names) for script, names in found.items()}


if __name__ == "__main__":
    with ThreadPoolExecutor(6) as pool:
        for done in [pool.submit(download, family, *pin) for family, pin in (LEARN | KEPT).items()]:
            done.result()
    listed = fonts()
    (LAB / "fonts.json").write_text(json.dumps(listed, ensure_ascii=False, indent=1), encoding="utf-8")
    print(len(LEARN | KEPT), "icon packs,", {script: len(names) for script, names in listed.items()}, "fonts")
