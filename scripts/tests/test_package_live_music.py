from __future__ import annotations

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

from scripts.dev_cache_paths import unit_test_parent

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))

import live_music_models as models  # noqa: E402 - needs the path above
import package_live_music as packager  # noqa: E402
import worker_package as shared  # noqa: E402

WORKER = REPO / "native/live_music_worker"


def run(model: onnx.ModelProto, **inputs: np.ndarray) -> np.ndarray:
    from onnx.reference import ReferenceEvaluator

    # The evaluator knows the unpacking step only since this version.
    model.opset_import[0].version = 21
    return ReferenceEvaluator(model).run(None, inputs)[0]


def matrix_model(weights: np.ndarray) -> onnx.ModelProto:
    node = helper.make_node("MatMul", ["x", "w"], ["y"])
    graph = helper.make_graph(
        [node],
        "matrix",
        [helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, weights.shape[0]])],
        [helper.make_tensor_value_info("y", TensorProto.FLOAT, [1, weights.shape[1]])],
        [numpy_helper.from_array(weights, "w")],
    )
    return helper.make_model(graph, opset_imports=[helper.make_opsetid("", models.OPSET)])


class ModelTests(unittest.TestCase):
    def setUp(self) -> None:
        random = np.random.default_rng(3)
        self.weights = random.normal(size=(300, 300)).astype(np.float32)
        self.x = random.normal(size=(1, 300)).astype(np.float32)

    def test_packed_and_halved_weights_change_the_result_very_little(self) -> None:
        plain = run(matrix_model(self.weights), x=self.x)
        for change, limit in ((models.pack_weights, 0.02), (models.halve_weights, 0.001)):
            model = matrix_model(self.weights)
            self.assertEqual(change(model), 1)
            stored = max(len(tensor.raw_data) for tensor in model.graph.initializer)
            self.assertLessEqual(stored, self.weights.nbytes // 2)
            error = np.abs(run(model, x=self.x) - plain).max() / np.abs(plain).max()
            self.assertLess(error, limit, change.__name__)

    def test_small_weights_stay_as_they_are(self) -> None:
        model = matrix_model(self.weights[:20, :20])
        self.assertEqual(models.pack_weights(model) + models.halve_weights(model), 0)

    def test_a_fixed_input_is_gone_and_keeps_its_values(self) -> None:
        model = matrix_model(self.weights)
        models.fix_input(model, "x", self.x)
        self.assertEqual(len(model.graph.input), 0)
        np.testing.assert_allclose(run(model), self.x @ self.weights, rtol=1e-4, atol=1e-4)


class PackageTests(unittest.TestCase):
    def test_the_worker_and_the_package_speak_the_same_protocol(self) -> None:
        source = (REPO / "native/live_music_protocol/src/lib.rs").read_text(encoding="utf-8")
        self.assertIn(f'pub const PROTOCOL: &str = "{packager.PROTOCOL}";', source)

    def test_every_source_and_license_is_pinned_to_one_revision(self) -> None:
        inputs = json.loads((WORKER / "package-inputs.json").read_text(encoding="utf-8"))
        listed = {record["path"] for record in inputs["sources"]}
        for name, _ in packager.PREPARE.values():
            self.assertIn(name, listed)
        for record in [*inputs["sources"], *inputs["licenses"]]:
            self.assertRegex(record["sha256"], r"^[0-9a-f]{64}$")
            self.assertNotRegex(record["url"], r"/(main|master)/")

    def test_changed_bytes_are_refused_and_paths_stay_inside(self) -> None:
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder:
            root = Path(folder)
            (root / "a.txt").write_bytes(b"music")
            digest = hashlib.sha256(b"music").hexdigest()
            record = {"path": "a.txt", "sha256": digest}
            self.assertEqual(shared.input_path(root, record), root / "a.txt")
            (root / "a.txt").write_bytes(b"noise")
            with self.assertRaises(ValueError):
                shared.input_path(root, record)
            with self.assertRaises(ValueError):
                shared.input_path(root, {"path": "../a.txt", "sha256": digest})

    def test_the_credits_name_the_makers_and_the_license(self) -> None:
        notice = (WORKER / "NOTICE.txt").read_text(encoding="utf-8")
        for words in ("Google", "Creative Commons Attribution 4.0", "Changes made"):
            self.assertIn(words, notice)


if __name__ == "__main__":
    unittest.main()
