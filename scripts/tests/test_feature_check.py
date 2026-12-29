import sys
import tempfile
from scripts.dev_cache_paths import unit_test_parent
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import feature_check as fc  # noqa: E402
import feature_check_live as fcl  # noqa: E402


class FeatureCheckTests(unittest.TestCase):
    def test_catalog_covers_all_core_features_with_three_tiers_worker_and_live_and_excludes_computer_control(self):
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

        recorder = next(f for f in catalog["features"] if f["id"] == "recorder")
        for tier in fc.TIERS:
            self.assertTrue(recorder["cases"][tier].get("worker_rust_filters"), f"recorder/{tier} needs worker filters")

        for feature in catalog["features"]:
            self.assertEqual(set(feature["cases"].keys()), set(fc.TIERS), feature["id"])
            self.assertIn("live", feature, feature["id"])
            self.assertTrue(feature["live"].get("checks"), feature["id"])
            for tier, spec in feature["cases"].items():
                self.assertTrue(spec["summary"].strip(), (feature["id"], tier))
                total_targets = (
                    len(spec.get("rust_filters", []))
                    + len(spec.get("worker_rust_filters", []))
                    + len(spec.get("commands", []))
                )
                self.assertGreater(total_targets, 0, (feature["id"], tier))
                for flt in spec.get("rust_filters", []) + spec.get("worker_rust_filters", []):
                    self.assertNotIn("computer_control", flt)
            for chk in feature["live"]["checks"]:
                self.assertNotIn("computer_control", chk.get("target", ""))

    def test_rust_summary_parser_extracts_counts(self):
        parsed = fc.parse_rust_summary("test result: ok. 12 passed; 0 failed; 1 ignored; 0 measured")
        self.assertEqual(parsed, ("ok", 12, 0, 1))
        self.assertIsNone(fc.parse_rust_summary("no summary here"))

    def test_run_rust_filter_rejects_zero_matched_tests(self):
        zero_match = mock.Mock(
            returncode=0,
            stdout="running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 50 filtered out\n",
        )
        with mock.patch("feature_check.subprocess.run", return_value=zero_match):
            result = fc.run_rust_filter("fake-test.exe", "missing::module::")
        self.assertFalse(result["ok"])
        self.assertEqual(result["status"], "fail")
        self.assertEqual(result["passed"], 0)
        self.assertEqual(result["failed"], 1)
        self.assertIn("filter matched 0 tests: missing::module::", result["reason"])

    def test_missing_live_prerequisite_reports_skipped_and_never_passed(self):
        live_spec = {
            "summary": "Needs missing fixture",
            "checks": [
                {
                    "kind": "host_ignored",
                    "target": "overlay::three_d_generator::asset_protocol::tests::generated_viewer_fixture_passes_committed_artifact_validation",
                    "requires": ["env_file:SGT_DEFINITELY_UNSET_TEST_VAR"],
                }
            ],
        }
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as tmp:
            result = fc.run_live_case("mini-apps", live_spec, "host.exe", None, Path(tmp), ROOT)
        self.assertEqual(result["status"], "skipped")
        self.assertFalse(result["ok"])
        self.assertTrue(result["skipped"])
        self.assertEqual(result["passed"], 0)
        self.assertEqual(result["failed"], 0)
        self.assertIn("SGT_DEFINITELY_UNSET_TEST_VAR", result["checks"][0]["reason"])

    def test_preset_smoke_validates_required_and_answer_producing_steps(self):
        import json

        failing_cases = [
            (
                "wrong_answer",
                "ask-ai-price-vi",
                [{"step": 0, "kind": "text", "output": "This is in English and drops the figures.", "attempts": []}],
                "lost",
            ),
            (
                "empty_answer",
                "ask-ai-price-vi",
                [{"step": 0, "kind": "text", "output": "   ", "attempts": []}],
                "no answer",
            ),
            (
                "adapter_only",
                "ask-ai-price-vi",
                [{"step": 0, "kind": "input_adapter", "output": "", "attempts": []}],
                "no answer step",
            ),
            (
                "misnumbered_step",
                "ask-ai-price-vi",
                [{"step": 1, "kind": "text", "output": "unrelated", "attempts": []}],
                "step 0: missing required step",
            ),
            (
                "missing_second_step_in_multistep",
                "back-magazine",
                [{"step": 0, "kind": "text", "output": "한국어 번역 결과입니다.", "attempts": []}],
                "step 1: missing required step",
            ),
        ]

        for label, case_id, steps, expected_needle in failing_cases:
            with tempfile.TemporaryDirectory(dir=unit_test_parent()) as tmp:
                live_dir = Path(tmp)
                if case_id == "back-magazine":
                    (live_dir / "preset-inputs").mkdir(parents=True, exist_ok=True)
                    (live_dir / "preset-inputs" / "magazine.png").write_bytes(b"png")

                def fake_run(cmd, cwd, env, **kwargs):
                    plan = json.loads(Path(env["PRESET_DAY_PLAN"]).read_text(encoding="utf-8"))
                    Path(plan["results"]).write_text(
                        json.dumps({"case": case_id, "steps": steps}) + "\n",
                        encoding="utf-8",
                    )
                    return mock.Mock(returncode=0, stdout="test result: ok. 1 passed; 0 failed\n")

                with mock.patch("feature_check_live.subprocess.run", side_effect=fake_run):
                    res = fcl.run_preset_smoke([case_id], "fake-host.exe", live_dir, ROOT)
                self.assertEqual(res["status"], "fail", label)
                self.assertFalse(res["ok"], label)
                self.assertEqual(res["passed"], 0, label)
                self.assertEqual(res["failed"], 1, label)
                self.assertIn(expected_needle, res["reason"], label)

        # Valid multi-step preset with an input_adapter step 0 and rule-bearing text step 1 passes.
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as tmp:
            live_dir = Path(tmp)

            def fake_multistep(cmd, cwd, env, **kwargs):
                plan = json.loads(Path(env["PRESET_DAY_PLAN"]).read_text(encoding="utf-8"))
                Path(plan["results"]).write_text(
                    json.dumps(
                        {
                            "case": "back-magazine",
                            "steps": [
                                {"step": 0, "kind": "text", "output": "한국어로 번역된 잡지 기사입니다.", "attempts": []},
                                {"step": 1, "kind": "text", "output": "Bài báo tạp chí đã được dịch đầy đủ sang tiếng Việt.", "attempts": []},
                            ],
                        }
                    )
                    + "\n",
                    encoding="utf-8",
                )
                return mock.Mock(returncode=0, stdout="test result: ok. 1 passed; 0 failed\n")

            (live_dir / "preset-inputs").mkdir(parents=True, exist_ok=True)
            (live_dir / "preset-inputs" / "magazine.png").write_bytes(b"png")
            with mock.patch("feature_check_live.subprocess.run", side_effect=fake_multistep):
                res = fcl.run_preset_smoke(["back-magazine"], "fake-host.exe", live_dir, ROOT)
            self.assertEqual(res["status"], "pass", res["reason"])
            self.assertTrue(res["ok"], res["reason"])
            self.assertEqual(res["passed"], 1)
            self.assertEqual(res["failed"], 0)

    def test_report_writes_html_with_status_changes_skipped_and_timing_delta(self):
        payload = {
            "mode": "quick+live",
            "cases": [
                {
                    "feature": "speech",
                    "tier": "normal",
                    "summary": "Spoken text and queue",
                    "status": "pass",
                    "ok": True,
                    "skipped": False,
                    "passed": 10,
                    "failed": 0,
                    "seconds": 0.4,
                    "checks": [{"status": "pass", "ok": True, "reason": ""}],
                },
                {
                    "feature": "speech",
                    "tier": "failure",
                    "summary": "Bad key and device loss",
                    "status": "fail",
                    "ok": False,
                    "skipped": False,
                    "passed": 0,
                    "failed": 1,
                    "seconds": 1.2,
                    "checks": [{"status": "fail", "ok": False, "reason": "filter matched 0 tests: missing::test"}],
                },
                {
                    "feature": "mini-apps",
                    "tier": "live",
                    "summary": "Needs local model fixture",
                    "status": "skipped",
                    "ok": False,
                    "skipped": True,
                    "passed": 0,
                    "failed": 0,
                    "seconds": 0.0,
                    "checks": [{"status": "skipped", "ok": False, "skipped": True, "reason": "skipped: fixture unset"}],
                },
            ],
        }
        earlier = {
            "cases": [
                {"feature": "speech", "tier": "normal", "status": "fail", "ok": False, "seconds": 0.2},
                {"feature": "speech", "tier": "failure", "status": "pass", "ok": True, "seconds": 1.0},
            ]
        }
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as tmp:
            report = fc.write_report(Path(tmp), payload, earlier)
            content = report.read_text(encoding="utf-8")
            self.assertIn("1/3</b> passed, <b>1</b> skipped, <b>1</b> failed", content)
            self.assertIn("+0.2s vs prev", content)
            self.assertIn("FAIL → PASS", content)
            self.assertIn("PASS → FAIL", content)
            self.assertIn("(NEW)", content)
            self.assertIn("SKIPPED", content)
            self.assertIn("filter matched 0 tests", content)


if __name__ == "__main__":
    unittest.main()
