import json
from pathlib import Path
import sys
import tempfile
from scripts.dev_cache_paths import unit_test_parent
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import catalog_benchmark_evidence as evidence  # noqa: E402

POLICY = {
    "vision_representative_max_edge_px": 1024,
    "minimum_representative_cases_per_vision_suite": 4,
    "minimum_timing_change_ratio": 1.25,
}


def attempt(model="model-a", case="case-1", status="success", **changes):
    row = {
        "suite": "text",
        "model_id": model,
        "case_id": case,
        "round": 1,
        "status": status,
        "response": "answer",
        "reference": "reference",
        "rubric": ["meaning", "tone"],
        "manual_review_required": True,
        "score": 0.5,
        "strict_pass": None,
        "latency_ms": 1000,
        "error": None if status == "success" else "HTTP 429\ndetail",
        "details": {},
    }
    return row | changes


def ten_cases(model, latency=1000, **changes):
    return [
        attempt(model, f"case-{index}", latency_ms=latency, response=f"answer {index}", **changes)
        for index in range(10)
    ]


class CatalogBenchmarkEvidenceTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir=unit_test_parent())
        self.addCleanup(folder.cleanup)
        self.day = Path(folder.name)

    def fragment(self, name, rows):
        folder = self.day / name
        folder.mkdir()
        text = "".join(json.dumps(row) + "\n" for row in rows)
        (folder / "attempts.jsonl").write_text(text, encoding="utf-8")

    def judge(self, rows, bits):
        lines = {f"{evidence.answer_key(row)}\t{bits}\tnote" for row in rows}
        (self.day / "judgments-test.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8")

    def test_a_failed_recovery_never_hides_an_earlier_success(self):
        self.fragment("01-shard", [attempt(response="first"), attempt(case="case-2", status="request_error")])
        self.fragment("recovery-2-01-shard", [attempt(status="request_error")])
        self.fragment("recovery-10-01-shard", [attempt(case="case-2", response="late")])
        self.fragment("complete", [attempt(case="case-3")])
        rows = {row["case_id"]: row for row in evidence.load_attempts(self.day)}
        self.assertEqual({case: row["response"] for case, row in rows.items()}, {"case-1": "first", "case-2": "late"})

    def test_a_partial_last_line_is_ignored_while_a_shard_is_running(self):
        path = self.day / "attempts.jsonl"
        path.write_text(json.dumps(attempt()) + '\n{"suite": "te', encoding="utf-8")
        self.assertEqual(len(evidence.read_jsonl(path)), 1)

    def test_packets_are_blind_and_share_identical_answers(self):
        rows = [attempt("secret-model-a"), attempt("secret-model-b"), attempt(status="request_error")]
        self.assertEqual(evidence.write_packets(self.day, rows, {}), {"case-1": 1})
        text = (self.day / "packets" / "case-1.md").read_text(encoding="utf-8")
        self.assertIn("1. meaning", text)
        self.assertNotIn("secret-model", text)

        self.judge(rows[:1], "11")
        self.assertEqual(evidence.write_packets(self.day, rows, {}), {})
        self.assertEqual(list((self.day / "packets").glob("*.md")), [])

    def test_structured_answers_are_listed_in_region_order(self):
        response = json.dumps({"translations": {"10": "ten", "2": "two"}})
        self.assertEqual(evidence.readable_answer(response), "2. two\n10. ten")
        for other in ("plain", "[1]", '{"translations": ["a"]}', '{"translations": {"x": "y"}}'):
            self.assertEqual(evidence.readable_answer(other), other)

    def test_reviews_need_one_bit_per_rubric_item_for_every_answer(self):
        rows = [attempt("model-a"), attempt("model-b")]
        with self.assertRaisesRegex(ValueError, "2 successful answers"):
            evidence.build_reviews(self.day, rows, "agent")
        self.judge(rows[:1], "1")
        with self.assertRaisesRegex(ValueError, "needs 2 rubric bits"):
            evidence.build_reviews(self.day, rows, "agent")
        self.judge(rows[:1], "10")
        document = evidence.build_reviews(self.day, rows, "agent")
        self.assertEqual([entry["model_id"] for entry in document["reviews"]], ["model-a", "model-b"])
        self.assertEqual(document["reviews"][0]["verdict"], "partial")
        self.assertEqual(document["reviews"][0]["rubric_checks"], [True, False])

    def test_a_conflicting_or_malformed_judgment_is_rejected(self):
        for lines in ("abc\t11\nabc\t10\n", "abc\tpass\n", "abc\t\n"):
            (self.day / "judgments-test.tsv").write_text(lines, encoding="utf-8")
            with self.assertRaises(ValueError):
                evidence.read_judgments(self.day)

    def test_scoreboard_uses_rubric_share_and_small_image_latency(self):
        large = {"input_image_width": 2000, "input_image_height": 900}
        small = {"input_image_width": 800, "input_image_height": 1024}
        ocr = {"suite": "ocr", "manual_review_required": False}
        rows = [
            attempt("model-a"),
            attempt("model-a", "case-2", status="request_error"),
            attempt("model-b", latency_ms=9000, details=large, **ocr),
            attempt("model-b", "case-2", latency_ms=700, details=small, **ocr),
        ]
        self.judge(rows[:1], "10")
        text, vision = evidence.scoreboard(self.day, rows, POLICY)
        self.assertEqual((text["returned"], text["attempts"], text["quality"]), (1, 2, 0.5))
        self.assertEqual(text["errors"], {"HTTP 429": 1})
        self.assertEqual((vision["timed"], vision["median_ms"]), (1, 700))

    def test_tries_count_the_failures_that_recovery_repaired(self):
        failed = attempt("model-a", status="request_error")
        self.fragment("model-a-text", [failed])
        self.fragment("recovery-1-model-a-text", [attempt("model-a")])
        (row,) = evidence.scoreboard(self.day, evidence.load_attempts(self.day), POLICY)
        self.assertEqual((row["returned"], row["attempts"], row["tries"]), (1, 1, 2))

    def test_timing_is_rewritten_only_beyond_the_dead_band(self):
        rows = ten_cases("steady", 1200) + ten_cases("slower", 1250) + ten_cases("faster", 700)
        rows += ten_cases("disabled", 5000) + ten_cases("flaky", 5000)[:7]
        self.judge(rows, "11")
        catalog = {
            "models": [
                {"id": name, "enabled": name != "disabled", "typical_latency_ms": 1000}
                for name in ("steady", "slower", "faster", "disabled", "flaky")
            ]
        }
        board = evidence.scoreboard(self.day, rows, POLICY)
        proposals = evidence.timing_proposals(board, catalog, POLICY, "benchmark-test")
        self.assertEqual(
            {row["model_id"]: row["apply"] for row in proposals},
            {"steady": False, "slower": True, "faster": True},
        )
        self.assertEqual(proposals[0]["source"], "benchmark-test:text")

    def test_case_health_finds_saturated_and_inverted_cases(self):
        rows = []
        for strength in range(4):
            for index in range(10):
                score = strength / 4
                if index == 0:
                    score = 1.0
                elif index == 1:
                    score = 1 - strength / 4
                rows.append(
                    attempt(f"model-{strength}", f"case-{index}", manual_review_required=False, score=score)
                )
        health = {case["case_id"]: case for case in evidence.case_health(rows, {}, "text")}
        self.assertEqual(health["case-0"]["spread"], 0)
        self.assertIsNone(health["case-0"]["discrimination"])
        self.assertEqual(health["case-1"]["discrimination"], -1)
        self.assertGreater(health["case-2"]["discrimination"], 0.9)


if __name__ == "__main__":
    unittest.main()
