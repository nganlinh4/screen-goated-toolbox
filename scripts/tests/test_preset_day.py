import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import preset_day  # noqa: E402
import preset_day_report as report  # noqa: E402


class PresetDayTests(unittest.TestCase):
    def test_every_case_names_a_preset_and_an_input_that_exist(self):
        cases = preset_day.load_cases()
        presets = {
            preset["id"]: preset
            for preset in json.loads((ROOT / "catalog/presets.json").read_text(encoding="utf-8"))["presets"]
        }
        self.assertEqual(len({case["id"] for case in cases["cases"]}), len(cases["cases"]))
        for case in cases["cases"]:
            preset = presets[case["preset"]]
            steps = len(preset["steps"])
            self.assertLessEqual({int(step) for step in case["rules"]}, set(range(steps)), case["id"])
            self.assertEqual("request" in case, preset.get("ask_first", False), case["id"])
            inputs = [key for key in ("page", "qr", "image", "speech", "text") if key in case]
            self.assertEqual(len(inputs), 1, case["id"])
            if "page" in case:
                self.assertIn(case["page"], cases["pages"])
                self.assertTrue((preset_day.FIXTURES / "pages" / f"{case['page']}.html").is_file())
            if "image" in case:
                self.assertTrue((preset_day.FIXTURES / case["image"]).is_file(), case["image"])
            self.assertIn(case.get("qr", "wifi"), cases["qr_codes"])
            self.assertIn(case.get("speech", "vi-late"), cases["speech"])

    def test_the_language_of_an_answer_is_told_by_its_letters(self):
        for text, language in [
            ("Tiệm bánh của cô bán hết hàng lúc 6 giờ sáng.", "vi"),
            ("빵집은 오전 6시면 다 팔린다. (Lan Phạm)", "ko"),
            ("The bakery sells out by six, says Lan Phạm.", "en"),
        ]:
            for other in ("vi", "ko", "en"):
                share = report.language_share(text, other)
                (self.assertGreaterEqual if other == language else self.assertLess)(share, 0.4, (text, other))

    def test_an_answer_with_words_around_it_or_missing_facts_is_reported(self):
        self.assertEqual(report.check_text({"keeps": ["5|five"], "avoids": ["six"]}, "It takes five days."), [])
        problems = report.check_text(
            {"keeps": ["$29"], "avoids": ["Canberra"], "max_words": 3}, "Here is the answer: Canberra it is"
        )
        self.assertEqual(len(problems), 4, problems)
        self.assertEqual(report.check_text({}, "```markdown\n# A\n```"), ["wrapped in a code fence"])
        self.assertEqual(
            report.check_text({}, "Okay, quick one, everybody.", source="Okay, quick one, everybody."), []
        )
        self.assertEqual(
            report.check_text({}, "Okay, here is the summary.", source="The payment page timed out."),
            ["starts with “Okay”"],
        )

    def test_footnote_and_inline_links_are_recognized(self):
        self.assertEqual(
            report.LINK.findall("Fact [¹]\n\n---\n\n[¹ example.com][¹]\n\n[¹]: https://example.com/a"),
            ["https://example.com/a"],
        )
        self.assertEqual(
            report.LINK.findall("See [docs](https://example.com/docs)."),
            ["https://example.com/docs"],
        )

    def test_a_table_needs_the_same_cells_in_every_row(self):
        table = "| a | b |\n|---|---|\n| M8 \\| zinc | 2 |"
        self.assertEqual(report.check_table(table), [])
        self.assertTrue(report.check_table(table.replace("\\|", "|")))
        self.assertTrue(report.check_table("no table here"))

    def test_case_steps_require_answer_and_all_rule_bearing_steps(self):
        import tempfile
        from scripts.dev_cache_paths import unit_test_parent

        case = {"id": "qr-wifi", "rules": {"1": {"language": "vi", "keeps": ["b0m;nal,7788"]}}}
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as tmp:
            day = Path(tmp)
            # Adapter-only response fails.
            problems = report.check_case_steps(
                case,
                {"steps": [{"step": 0, "kind": "input_adapter", "output": ""}]},
                day,
                lambda *a, **kw: "",
            )
            self.assertIn("no answer step", problems)
            self.assertIn("step 1: missing required step", problems)

            # Misnumbered step (answer at 2 while rule is on 1) fails.
            problems = report.check_case_steps(
                case,
                {
                    "steps": [
                        {"step": 0, "kind": "input_adapter", "output": ""},
                        {"step": 2, "kind": "text", "output": "Mật khẩu là b0m;nal,7788."},
                    ]
                },
                day,
                lambda *a, **kw: "",
            )
            self.assertIn("step 1: missing required step", problems)

            # Valid adapter step 0 + matching answer step 1 passes.
            problems = report.check_case_steps(
                case,
                {
                    "steps": [
                        {"step": 0, "kind": "input_adapter", "output": ""},
                        {"step": 1, "kind": "text", "output": "Mạng ẩn có mật khẩu là b0m;nal,7788."},
                    ]
                },
                day,
                lambda *a, **kw: "",
            )
            self.assertEqual(problems, [])


if __name__ == "__main__":
    unittest.main()
