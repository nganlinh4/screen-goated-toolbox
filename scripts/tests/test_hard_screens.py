"""The reader benchmark must blame the reader only for what the picture really shows."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve()
sys.path.insert(0, str(HERE.parents[2] / "tests/screen-translate-lab/hard-cases"))

import numpy as np  # noqa: E402
from PIL import Image, ImageDraw  # noqa: E402

from damage import KINDS, spoil  # noqa: E402
from score import in_reading_order, score  # noqa: E402
from worker import Capture  # noqa: E402


def quad(left: float, top: float, right: float, bottom: float) -> list:
    return [[left, top], [right, top], [right, bottom], [left, bottom]]


def key(*regions: dict, ignore: tuple = ()) -> dict:
    return {"truth": "constructed", "regions": list(regions), "ignore": list(ignore)}


def line(text: str, top: float = 0, **extra) -> dict:
    return {"text": text, "glyphs": [[c, i * 10, top, i * 10 + 10, top + 20] for i, c in enumerate(text)], **extra}


def read(*texts: tuple[str, list]) -> Capture:
    return Capture(regions=[{"id": i, "quad": q} for i, (_, q) in enumerate(texts)], readings={i: t for i, (t, _) in enumerate(texts)})


class Damage(unittest.TestCase):
    def test_boxes_follow_the_letters_through_every_kind_of_damage(self):
        boxes = [[x, y, x + 24, y + 24] for x in range(80, 700, 90) for y in range(60, 400, 70)]
        picture = Image.new("RGB", (800, 450), "white")
        for left, top, right, bottom in boxes:
            ImageDraw.Draw(picture).rectangle([left + 5, top + 5, right - 5, bottom - 5], fill="black")
        truth = key({"text": "x" * len(boxes), "glyphs": [["x", *box] for box in boxes]})
        for kind in KINDS:
            for seed in range(3):
                image, moved = spoil(kind, picture, truth, seed)
                light = np.asarray(image.convert("L"), float)
                glyphs = [glyph for region in moved["regions"] for glyph in region["glyphs"]]
                self.assertGreater(len(glyphs), len(boxes) * 0.6, kind)
                for _, left, top, right, bottom in glyphs:
                    middle = light[round((top + bottom) / 2), round((left + right) / 2)]
                    beside = light[round((top + bottom) / 2), max(0, round(left - (right - left) * 0.6))]
                    self.assertGreater(beside - middle, 10, f"{kind} {seed}")

    def test_letters_that_nobody_can_see_are_not_counted(self):
        blank = Image.new("RGB", (400, 200), "white")
        _, spoiled = spoil("faded", blank, key(line("gone", top=40)), 1)
        self.assertEqual(spoiled["regions"], [])
        self.assertEqual(len(spoiled["ignore"]), 4)


class Score(unittest.TestCase):
    def test_counts_by_what_makes_a_line_hard(self):
        truth = key(line("abcd", hard=["tiny"]), line("efgh", top=50, hard=["tiny", "faint"]))
        result = score(truth, read(("abXd", quad(0, 0, 40, 20))))
        self.assertEqual(result["by_hard"], {"tiny": [8, 4, 1], "faint": [4, 4, 0]})
        self.assertEqual((result["characters"], result["missed"], result["wrong"]), (8, 4, 1))

    def test_a_script_without_a_reader_is_a_guess_and_not_a_mistake(self):
        result = score(key(line("שלום")), read(("nlw", quad(0, 0, 40, 20))))
        self.assertEqual((result["characters"], result["wrong"], result["guessed"]), (0, 0, 3))

    def test_kinds_of_digits_and_letter_variants_do_not_matter_but_their_order_does(self):
        for shown, seen, wrong in (("قیمت ۱۲", "قيمت 12", 0), ("١٠", "٠١", 2)):
            result = score(key(line(shown)), read((seen, quad(0, 0, 100, 20))))
            self.assertEqual(result["wrong"], wrong, shown)

    def test_text_on_an_empty_place_is_invented(self):
        result = score(key(ignore=({"box": [0, 0, 50, 50]},)), read(("ab", quad(0, 0, 20, 20)), ("cde", quad(200, 200, 240, 220))))
        self.assertEqual(result["invented"], 3)

    def test_pieces_of_a_line_join_the_way_people_read(self):
        pieces = {1: quad(100, 3, 150, 23), 2: quad(0, 0, 90, 20), 3: quad(0, 40, 90, 60)}
        self.assertEqual(in_reading_order("horizontal-lr", pieces), [2, 1, 3])
        columns = {1: quad(0, 0, 20, 90), 2: quad(40, 0, 60, 40), 3: quad(41, 50, 61, 90)}
        self.assertEqual(in_reading_order("vertical-rl", columns), [2, 3, 1])


if __name__ == "__main__":
    unittest.main()
