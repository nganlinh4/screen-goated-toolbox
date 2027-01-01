"""Where the practice material lives and which drawings count as icons."""

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent), str(HERE.parent / "hard-cases")]

from lab_paths import artifact_root  # noqa: E402

LAB = artifact_root() / "icon-filter"
# npm packages: version and integrity. The classifier never learns from the second group,
# which shows how it does on icons it has not seen.
LEARN = {
    "@material-symbols/svg-400": (
        "0.51.0",
        "sha512-PYDkdBO+hmIkI+2+AKXdQChuF7r+s6YvjfOJG9HaNE8K6e2t6lYb5xjTt+iu8LwJQsc0oOBwKj0n97wgge/Uxg==",
    ),
    "lucide-static": (
        "1.98.0",
        "sha512-YNi1OLXN9j9iYeM/m+FjxvgR/JAij/WTh6VSvyer1ELrvx3bNG+FzeRrqzDLucpE+2k5MLRY5e14YeUK9jtvAg==",
    ),
    "@tabler/icons": (
        "3.65.0",
        "sha512-1ZtQLOzqKc9zOo+dSIjOzeL3WIlm7I9e6o2oMDI/cPcgHDPiO5srk58Oz9VkKeeNX0eQC0/F63RSF3QdgOLyyw==",
    ),
    "bootstrap-icons": (
        "1.13.2",
        "sha512-fAU1Ly3dH7hwRg+CB8EZ0Vl0fF80zgXHeUVJyfUOKzoURr+TbwISbCW5tKUoQLERaWYG2emTCybcPbD96hdD1A==",
    ),
    "remixicon": (
        "4.9.1",
        "sha512-36gLSoujkabnCFZFDyP17VNh9piuBA/rsXUb4auSJWLGsHVXtmxLj/EM5FjaEAGnk8oIAj1Azob/DZ2N+90lAQ==",
    ),
    "ionicons": (
        "8.1.1",
        "sha512-VJjbZjjyzFmI0MAtlUKRprLpD4MbGbwcijk2aduu/a3jhGhlSUC/tQ2wM3p0/SF44/oDFdl0bdZMya3rZxnoyg==",
    ),
    "@carbon/icons": (
        "11.94.0",
        "sha512-hKqrxI8rJszEbf3qWEeZPhJuKxKaFAOfviqBoxux0aO/CrSzGazFapmX9tJ04eXtuGZfoonn+BgwNOgDF/x4mg==",
    ),
    "@primer/octicons": (
        "19.44.0",
        "sha512-QkvD8hhD3/9NW2PazZe1zUAjnsO0HjYriofbShIKwnzZ8s/XOeKn1RsEU9h1zIqxqUx+0rGsVTOBuzxpRgcc9w==",
    ),
    "eva-icons": (
        "1.1.3",
        "sha512-QBSEWNbEx1H0numXP1qgxKVCZHonRaky5ft4pGzQBcO4cy7mEja6TuJ8rc7BqX2pmkvetVQWKDH+DK/8y7GTag==",
    ),
    "heroicons": (
        "2.2.0",
        "sha512-yOwvztmNiBWqR946t+JdgZmyzEmnRMC2nxvHFC90bF1SUttwB6yJKYeme1JeEcBfobdOs827nCyiWBS2z/brog==",
    ),
}
KEPT = {
    "@phosphor-icons/core": (
        "2.1.1",
        "sha512-v4ARvrip4qBCImOE5rmPUylOEK4iiED9ZyKjcvzuezqMaiRASCHKcRIuvvxL/twvLpkfnEODCOJp5dM4eZilxQ==",
    ),
    "@fluentui/svg-icons": (
        "1.1.348",
        "sha512-NbIPFqGAf8FhYumpsuuUw5/vEaFmZZ9mY9WcWw5/c/uOlzpHYObDhoHVibHBZ2ciF2fGOpnU5Sgp2soRLL5kTQ==",
    ),
    "@fortawesome/fontawesome-free": (
        "7.3.1",
        "sha512-wmglKKPDIkgV3aWlZzWECCPoGIkYCulzBwxG9+w7rc5BGapZ6cPMpoPOT8k36J0Ni7PPX6c/rsoMWfS4d1MUMg==",
    ),
}
# Icons that are letters, digits or words themselves are neither icon nor text here.
LETTERS = re.compile(
    r"sort|order|a-z|z-a|az\b|za\b|accessib|case-|education|book-a|bible|scroll-text|cent\b|lira|ruble|shekel|franc|naira|peso|dong|rupiah|baht|tenge|hryvnia|cedi|letter|number|numeric|alpha|abc|123|counter|looks|format|font|text|title|type|bold|italic|underline|strike|heading|paragraph|currency|dollar|euro|pound|yen|won\b|rupee|bitcoin|coin|percent|omega|sigma|lambda|\bpi\b|math|function|variable|regex|at-?sign|mention|hash|number|asterisk|question|exclam|info|help|quote|comma|superscript|subscript|(^|[-_ ])[a-z0-9]{1,2}([-_ .]|$)|\dk|\dg|\dmp|fps|hdr|hd|sd\b|hq|vr|gif|pdf|png|jpg|svg|csv|doc|xls|ppt|css|html|js|sql|zip|txt|mp3|mp4|api|www|http|seo|adb|nfc|lte|gps|rss|\bai\b|ad\b|ads|cc\b|closed-?caption|translate|language|kanji|hiragana|katakana|cjk|spell|case|brand|logo|google|social|sim|parking|hospital|atm|wc|id\b|badge|calendar|clock|zodiac|emoji|flag|signature|barcode|dice|domino|cards?|keyboard|command|option|variant|letter|registered|copyright|trademark|tm\b|plus|minus|add|remove|close|cancel|\bx\b|equal|divide|multiply|greater|less|chevron|caret|arrow|angle|dot|period|point|circle$|square$|line|dash|slash|pipe|vertical|horizontal|menu|more|ellipsis|check",
    re.I,
)
SIZE = re.compile(
    r"([-_](\d{2}|fill|filled|regular|light|bold|thin|duotone|outline|sharp|rounded|solid|line|color|round))+$"
)
FOLDERS = re.compile(r"brand|logo|flags?$", re.I)


def name(path: Path) -> str:
    """The icon's name without its size and weight, which are not part of the drawing."""
    return SIZE.sub("", path.stem)


def folder(family: str) -> Path:
    return LAB / "sets" / re.sub("[@/]", "_", family)


def drawings(family: str) -> list[Path]:
    return [
        p
        for p in folder(family).rglob("*.svg")
        if "sprite" not in p.stem
        and p.stat().st_size < 12000
        and not FOLDERS.search(p.parent.name)
        and not p.stem.endswith("color")
    ]


def icons(family: str) -> list[Path]:
    return sorted(p for p in drawings(family) if not LETTERS.search(name(p)))


def shapes(family: str) -> list[Path]:
    """Simple marks such as arrows, crosses, ticks, dots and rings. Text has look-alikes of these."""
    marks = re.compile(
        r"chevron|caret|arrow|plus|minus|close|check|menu|more|ellipsis|circle$|square$|dots?\b|calendar|clock|info|help|question",
        re.I,
    )
    words = re.compile(r"letter|number|text|font|format|brand|logo|\d", re.I)
    return sorted(p for p in drawings(family) if marks.search(name(p)) and not words.search(name(p)))
