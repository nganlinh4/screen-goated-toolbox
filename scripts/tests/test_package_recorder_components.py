from __future__ import annotations

import importlib.util
import base64
import hashlib
import json
import zipfile
import zlib
import sys
import tempfile
from scripts.dev_cache_paths import unit_test_parent
import unittest
from pathlib import Path


REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))
SPEC = importlib.util.spec_from_file_location(
    "package_recorder_components",
    REPO / "scripts" / "package_recorder_components.py",
)
assert SPEC and SPEC.loader
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class RecorderPackageContractTests(unittest.TestCase):
    def test_missing_standard_text_requires_an_explicit_complete_corpus(self) -> None:
        packages = [{"name": "fixture", "version": "1", "licenseExpression": "MPL-2.0", "files": []}]
        with self.assertRaisesRegex(RuntimeError, "complete MPL-2.0 text is missing"):
            MODULE.complete_license_inventory("fixture", packages)
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as raw_temp:
            license_path = Path(raw_temp) / "MPL-2.0.txt"
            license_path.write_bytes(b"Mozilla Public License Version 2.0\n")
            text = MODULE.license_record(license_path)
        result = MODULE.complete_license_inventory("fixture", packages, {"MPL-2.0": text})
        ref = result["standardLicenseTexts"]["MPL-2.0"]
        self.assertEqual(ref, {key: value for key, value in text.items() if key != "base64"})
        self.assertEqual(result["documents"][ref["sha256"]]["text"].encode(), base64.b64decode(text["base64"]))
        self.assertEqual(result["packages"][0]["licenseTextIds"], ["MPL-2.0"])

    def test_supplemental_text_cannot_substitute_an_unrelated_license(self) -> None:
        packages = [{"name": "fixture", "version": "1", "licenseExpression": "MPL-2.0", "files": []}]
        with self.assertRaisesRegex(RuntimeError, "invalid identity"):
            MODULE.complete_license_inventory("fixture", packages, {
                "MPL-2.0": {"base64": base64.b64encode(b"unrelated text").decode("ascii")},
            })

    def test_original_file_bytes_are_shared_without_merging_names_or_authors(self) -> None:
        originals = [
            ("LICENSE", b"\xef\xbb\xbfalpha\r\ncopyright\n"),
            ("NOTICE", b"\xef\xbb\xbfalpha\r\ncopyright\n"),
            ("LICENSE", b"beta\r\ncopyright\r\n"),
            ("COPYING", b"\xff\x00\xfe"),
        ]
        packages = []
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            for index, (name, content) in enumerate(originals):
                path = Path(temp) / name
                path.write_bytes(content)
                packages.append({"name": str(index), "version": "1", "files": [MODULE.license_record(path)]})
        inventory = MODULE.complete_license_inventory("fixture", packages)
        saved = json.loads(json.dumps(inventory, ensure_ascii=False))
        self.assertEqual(saved["schemaVersion"], 2)
        self.assertEqual(len(saved["documents"]), 3)
        for package, (name, content) in zip(saved["packages"], originals, strict=True):
            ref, = package["files"]
            self.assertEqual(ref["name"], name)
            self.assertEqual(ref["sizeBytes"], len(content))
            self.assertEqual(ref["sha256"], hashlib.sha256(content).hexdigest())
            self.assertNotIn("base64", ref)
            doc = saved["documents"][ref["sha256"]]
            restored = doc["text"].encode() if "text" in doc else base64.b64decode(doc["base64"])
            self.assertEqual(restored, content)
        self.assertEqual(MODULE.complete_license_inventory("fixture", packages), inventory)
        for key, value in (("sha256", "0" * 64), ("sizeBytes", 0)):
            invalid = dict(packages[0]["files"][0])
            invalid[key] = value
            with self.assertRaisesRegex(RuntimeError, "does not match"):
                MODULE.license_reference(invalid, {})

    def test_streamed_entries_use_the_requested_deflate_level(self) -> None:
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as raw_temp:
            path = Path(raw_temp) / "notice.txt"
            data = b"\n".join(f"{index % 1357} license text {index % 9}".encode() for index in range(12000))
            path.write_bytes(data)
            archive = path.with_suffix(".zip")
            MODULE.deterministic_zip(archive, [(path.name, path)])
            expected = zlib.compressobj(9, zlib.DEFLATED, -15)
            size = len(expected.compress(data) + expected.flush())
            with zipfile.ZipFile(archive) as bundle:
                self.assertEqual(bundle.read(path.name), data)
                self.assertEqual(bundle.getinfo(path.name).compress_size, size)

    def test_package_is_deterministic_and_content_addressed(self) -> None:
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as raw_temp:
            temp = Path(raw_temp)
            output = temp / "output"
            output.mkdir()
            source = temp / "index.js"
            source.write_text("console.log('stable');\n", encoding="utf-8")
            files = [("assets/index.js", source)]

            first = MODULE.package(REPO, output, "screen-recorder", "1.0.0", files)
            second = MODULE.package(REPO, output, "screen-recorder", "1.0.0", files)

            self.assertEqual(first["asset"], second["asset"])
            self.assertEqual(first["sha256"], second["sha256"])
            self.assertTrue((output / str(first["asset"])).is_file())

    def test_unchanged_payload_reuses_verified_asset_name(self) -> None:
        current = {
            "id": "screen-recorder",
            "version": "5.5.0",
            "asset": "screen-recorder-5.5.0-aaaaaaaaaaaaaaaa.zip",
            "assetPath": "generated.zip",
            "sizeBytes": 12,
            "sha256": "a" * 64,
            "unpackedSizeBytes": 34,
            "files": [{"path": "index.html", "sizeBytes": 34, "sha256": "b" * 64}],
        }
        verified = dict(current)
        verified.update(
            version="5.4.3",
            asset="screen-recorder-5.4.3-aaaaaaaaaaaaaaaa.zip",
            downloadUrl="https://example.invalid/recorder.zip",
        )

        MODULE.reuse_verified_asset_names(
            {"components": [current]}, {"components": [verified]}
        )

        self.assertEqual(verified["asset"], current["asset"])
        self.assertEqual("5.5.0", current["version"])

    def test_package_rejects_unsafe_inventory_paths(self) -> None:
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as raw_temp:
            temp = Path(raw_temp)
            output = temp / "output"
            output.mkdir()
            source = temp / "file.txt"
            source.write_text("data", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "unsafe recorder package entry"):
                MODULE.package(
                    REPO,
                    output,
                    "screen-recorder",
                    "1.0.0",
                    [("../escape.txt", source)],
                )

    def test_build_script_defaults_to_managed_package_lanes(self) -> None:
        script = (REPO / "scripts" / "build-recorder-component-packs.ps1").read_text(
            encoding="utf-8",
        )
        self.assertIn('"cargo\\package"', script)
        self.assertIn('"packages\\jobs\\recorder"', script)
        self.assertNotIn('"local-runtime-bundles\\sgt_recorder"', script)
        self.assertNotIn('"native\\recorder_worker\\target"', script)


if __name__ == "__main__":
    unittest.main()
