import json
from pathlib import Path
import tempfile
from scripts.dev_cache_paths import unit_test_parent
import unittest
import zipfile

from scripts import package_ui_assets as packages


ROOT = Path(__file__).resolve().parents[2]


class UiAssetPackagingTests(unittest.TestCase):
    def test_source_files_match_each_host_inventory(self):
        # Compare uncompressed entries across toolchains. The candidate builder
        # also checks the archive identity when --require-delivery is selected.
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            out = Path(directory)
            for component, build in packages.BUILDERS.items():
                source = ROOT / "component-delivery" / f"{component}-v1.json"
                tracked = json.loads(source.read_text("utf-8"))
                manifest = build(ROOT, out)
                self.assertEqual(manifest.keys(), tracked.keys())
                for key, pack in manifest.items():
                    with self.subTest(component=component, key=key):
                        if not isinstance(pack, dict):
                            self.assertEqual(pack, tracked[key])
                            continue
                        for field in ("id", "files", "unpackedSizeBytes"):
                            self.assertEqual(pack[field], tracked[key][field])
                        path = out / pack["asset"]
                        self.assertEqual(path.stat().st_size, pack["sizeBytes"])
                        self.assertEqual(packages.sha256(path.read_bytes()), pack["sha256"])
                        with zipfile.ZipFile(path) as archive:
                            files = pack["files"]
                            self.assertEqual(archive.namelist(), [f["path"] for f in files])
                            for entry in files:
                                data = archive.read(entry["path"])
                                self.assertEqual(packages.sha256(data), entry["sha256"])

    def test_archive_identity_is_stable_across_input_order(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            output = Path(directory)
            files = [("a", b"first"), ("b", b"second")]
            first = packages.build_zip(output, "pack", files)
            self.assertEqual(first, packages.build_zip(output, "pack", files[::-1]))

    def test_invalid_or_ambiguous_paths_are_rejected(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            for path in ["../a", "/a", "A", "a:b", "a\\b", "a//b", "a/./b"]:
                with self.subTest(path=path), self.assertRaises(ValueError):
                    packages.build_zip(Path(directory), "pack", [("a", b"1"), (path, b"2")])


if __name__ == "__main__":
    unittest.main()
