import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import preset_catalog  # noqa: E402
from generate_android_preset_model_catalog import (  # noqa: E402
    android_model_ids,
    kotlin_string,
    load_manifest,
)


class PresetCatalogTests(unittest.TestCase):
    def setUp(self):
        self.catalog = preset_catalog.load(ROOT / "catalog/presets.json")
        self.models = android_model_ids(load_manifest(ROOT / "catalog/model_catalog.json"))
        self.kotlin = preset_catalog.kotlin(self.catalog, self.models, kotlin_string)

    def test_every_android_preset_and_step_becomes_kotlin(self):
        presets = preset_catalog.android_presets(self.catalog, self.models)
        steps = [step for preset in presets for step in preset.get("steps", [])]
        self.assertEqual(self.kotlin.count("    Preset(\n"), len(presets))
        self.assertEqual(self.kotlin.count("ProcessingBlock(\n"), len(steps))
        self.assertEqual(self.kotlin.count("("), self.kotlin.count(")"))

    def test_named_models_are_constants_that_the_generator_writes(self):
        manifest = load_manifest(ROOT / "catalog/model_catalog.json")
        written = {"DEFAULT_IMAGE_MODEL_ID", "DEFAULT_TEXT_MODEL_ID", *manifest["preset_defaults"]}
        used = set(re.findall(r"model = ([A-Z_\d]+),", self.kotlin))
        self.assertTrue(used)
        self.assertLessEqual(used, written)

    def test_what_a_preset_leaves_out_follows_the_kind_of_its_steps(self):
        catalog = {
            "languages": {"own": "Vietnamese", "foreign": "Korean"},
            "shipped_prompts": [],
            "prompts": {"cost": ["Costs $5", 'or "less"']},
            "presets": [
                {
                    "id": "preset_test",
                    "names": {"en": "a", "vi": "b", "ko": "c"},
                    "kind": "text_input",
                    "steps": [
                        {"type": "input"},
                        {"type": "text", "model": "x-text", "prompt": "cost", "language": "foreign"},
                    ],
                    "connections": [[0, 1]],
                }
            ],
        }
        kotlin = preset_catalog.kotlin(catalog, {"x-text"}, kotlin_string)
        first, second = kotlin.split("ProcessingBlock(")[1:]
        self.assertIn("streamingEnabled = false", first)
        self.assertIn("showOverlay = false", first)
        self.assertIn("streamingEnabled = true", second)
        self.assertIn("showOverlay = true", second)
        self.assertIn('model = "x-text"', second)
        self.assertIn('prompt = "Costs \\$5\\nor \\"less\\""', second)
        self.assertIn('mapOf("language1" to "Korean")', second)

    def test_android_gets_no_preset_or_model_it_cannot_run(self):
        step = {"type": "image", "model": "local-test-vision"}
        elsewhere = {"id": "preset_pc", "platforms": ["windows"], "steps": [step]}
        everywhere = {"id": "preset_all", "steps": [{"type": "image", "model": "x-vision"}]}
        catalog = {"presets": [elsewhere, everywhere]}
        shown = preset_catalog.android_presets(catalog, {"x-vision"})
        self.assertEqual([preset["id"] for preset in shown], ["preset_all"])
        for platforms in (["android"], [], ["ios"]):
            with self.assertRaises(ValueError):
                preset_catalog.android_presets(
                    {"presets": [{**elsewhere, "platforms": platforms}]}, {"x-vision"}
                )


if __name__ == "__main__":
    unittest.main()
