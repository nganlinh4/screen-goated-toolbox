import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import feature_check as fc  # noqa: E402


class FeatureCheckTests(unittest.TestCase):
    def test_catalog_covers_all_core_features_with_three_tiers_and_excludes_computer_control(self):
        catalog = fc.load_catalog()
        ids = [feature["id"] for feature in catalog["features"]]
        self.assertEqual(len(ids), len(set(ids)))
        for required in (
            "screen-translate",
            "live-translate",
            "recorder",
            "speech",
            "downloads",
            "mini-apps",
            "presets-and-results",
        ):
            self.assertIn(required, ids)
        self.assertNotIn("computer-control", ids)

        for feature in catalog["features"]:
            self.assertEqual(set(feature["cases"].keys()), set(fc.TIERS), feature["id"])
            for tier, spec in feature["cases"].items():
                self.assertTrue(spec["summary"].strip(), (feature["id"], tier))
                total_targets = len(spec.get("rust_filters", [])) + len(spec.get("commands", []))
                self.assertGreater(total_targets, 0, (feature["id"], tier))
                for flt in spec.get("rust_filters", []):
                    self.assertNotIn("computer_control", flt)

    def test_rust_summary_parser_extracts_counts_and_rejects_zero_match_silently(self):
        parsed = fc.parse_rust_summary("test result: ok. 12 passed; 0 failed; 1 ignored; 0 measured")
        self.assertEqual(parsed, ("ok", 12, 0, 1))
        self.assertIsNone(fc.parse_rust_summary("no summary here"))

    def test_report_writes_html_and_timing_delta(self):
        payload = {
            "cases": [
                {
                    "feature": "speech",
                    "tier": "normal",
                    "summary": "Spoken text and queue",
                    "ok": True,
                    "passed": 10,
                    "failed": 0,
                    "seconds": 0.4,
                    "checks": [{"ok": True, "reason": ""}],
                },
                {
                    "feature": "speech",
                    "tier": "failure",
                    "summary": "Bad key and device loss",
                    "ok": False,
                    "passed": 0,
                    "failed": 1,
                    "seconds": 1.2,
                    "checks": [{"ok": False, "reason": "filter matched 0 tests: missing::test"}],
                },
            ]
        }
        earlier = {"cases": [{"feature": "speech", "tier": "normal", "seconds": 0.2}]}
        with tempfile.TemporaryDirectory() as tmp:
            report = fc.write_report(Path(tmp), payload, earlier)
            content = report.read_text(encoding="utf-8")
            self.assertIn("1/2", content)
            self.assertIn("+0.2s vs prev", content)
            self.assertIn("filter matched 0 tests", content)
            self.assertIn("PASS", content)
            self.assertIn("FAIL", content)


if __name__ == "__main__":
    unittest.main()
