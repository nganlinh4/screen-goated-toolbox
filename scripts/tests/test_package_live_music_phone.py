from __future__ import annotations

import hashlib
import json
import struct
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

import numpy as np

from scripts.dev_cache_paths import unit_test_parent

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))

import live_music_phone_models as models  # noqa: E402 - needs the path above
import package_live_music_phone as packager  # noqa: E402

WORKER = REPO / "native/live_music_worker"


def library(machine: int = packager.MACHINE_ARM64, page: int = packager.PAGE) -> bytes:
    """A library with one part and nothing in it."""
    header = bytearray(64)
    header[:5] = b"\x7fELF\x02"
    struct.pack_into("<H", header, 18, machine)
    struct.pack_into("<Q", header, 32, len(header))
    struct.pack_into("<2H", header, 54, 56, 1)
    return bytes(header) + struct.pack("<2L6Q", packager.LOADED, 5, 0, 0, 0, 64, 64, page)


class TableTests(unittest.TestCase):
    def setUp(self) -> None:
        self.random = np.random.default_rng(4)
        scales = np.geomspace(0.1, 10, 32)
        self.weights = (self.random.normal(size=(24, 32)) * scales).astype(np.float32)

    def saved(self, tables: models.Tables) -> dict[str, np.ndarray]:
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder:
            return models.load_file(tables.save(Path(folder) / "tables.safetensors"))

    @staticmethod
    def multiplied(stored: dict[str, np.ndarray], name: str, x: np.ndarray) -> np.ndarray:
        """Takes the groups apart again, as the phone does."""
        groups = stored[name]
        steps = groups.transpose(0, 2, 1, 3).reshape(groups.shape[0] * models.OUTPUTS, -1)
        return (steps @ x - stored[f"{name}.zero"] * x.sum()) * stored[f"{name}.scale"]

    def test_a_table_keeps_its_products_in_its_new_order(self) -> None:
        tables, x = models.Tables(), self.random.normal(size=24)
        tables.matrix("plain", models.Packed.rounded(self.weights))
        tables.fine_matrix("fine", self.weights)
        stored, exact = self.saved(tables), x @ self.weights
        error = np.abs(self.multiplied(stored, "plain", x) - exact) / np.abs(exact).max()
        self.assertLess(error.max(), 0.02)
        both = self.multiplied(stored, "fine", x) + self.multiplied(stored, "fine.fine", x)
        self.assertLess((np.abs(both - exact) / np.abs(exact).max()).max(), 1e-4)

    def test_tables_of_odd_sizes_are_refused(self) -> None:
        with self.assertRaises(ValueError):
            models.Tables().matrix("odd", models.Packed.rounded(self.weights[:, :20]))

    def test_every_table_for_the_fast_instructions_starts_at_an_even_place(self) -> None:
        tables = models.Tables()
        tables.reals("few", np.zeros(3))
        for name in ("a", "b"):
            tables.matrix(name, models.Packed.rounded(self.weights))
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder:
            data = tables.save(Path(folder) / "tables.safetensors").read_bytes()
        (length,) = struct.unpack_from("<Q", data)
        self.assertEqual((8 + length) % models.ALIGNMENT, 0)
        listed = json.loads(data[8 : 8 + length])
        starts = [listed[name]["data_offsets"][0] for name in ("a", "b")]
        self.assertEqual([start % models.ALIGNMENT for start in starts], [0, 0])


class ArchiveTests(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory(dir=unit_test_parent())
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        contents = {
            "models/a.bin": b"music" * 1000,
            "licenses/NOTICE.txt": b"thanks",
            "lib/arm64-v8a/libz.so": b"code",
        }
        self.files = []
        for index, (name, content) in enumerate(contents.items()):
            (self.root / str(index)).write_bytes(content)
            self.files.append((name, self.root / str(index)))

    def test_each_file_can_be_cut_out_of_the_archive(self) -> None:
        descriptor = packager.package(self.root, self.files)
        described = json.loads(descriptor.read_text(encoding="utf-8"))
        archive = self.root / described["asset"]
        data = archive.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        self.assertEqual(described["sha256"], digest)
        self.assertEqual(described["sizeBytes"], len(data))
        self.assertEqual(archive.name, f"{packager.ASSET_PREFIX}-{digest[:16]}.zip")
        self.assertEqual(descriptor.name, f"{archive.stem}.packages.json")
        for file in described["files"]:
            content = data[file["offset"] : file["offset"] + file["sizeBytes"]]
            self.assertEqual(content, dict(self.files)[file["path"]].read_bytes())
            self.assertEqual(file["sha256"], hashlib.sha256(content).hexdigest())
        order = [file["path"].split("/")[0] for file in described["files"]]
        self.assertEqual(order, ["lib", "licenses", "models"])
        with zipfile.ZipFile(archive) as opened:
            self.assertIsNone(opened.testzip())

    def test_the_same_files_make_the_same_archive(self) -> None:
        names = {packager.package(self.root, files).name for files in (self.files, self.files[::-1])}
        self.assertEqual(len(names), 1)

    def test_only_libraries_that_new_phones_can_load_are_taken(self) -> None:
        path = self.root / "library.so"
        path.write_bytes(library())
        self.assertEqual(packager.validate_library(path), path)
        for wrong in (library(machine=62), library(page=4096), b"MZ" + bytes(100)):
            path.write_bytes(wrong)
            with self.assertRaises(ValueError):
                packager.validate_library(path)


class InputTests(unittest.TestCase):
    def test_every_input_is_pinned(self) -> None:
        inputs = packager.read_inputs(WORKER / "package-inputs-android.json")
        sources = {record["path"] for record in inputs["sources"]}
        self.assertEqual(sources, {archive for archive, _ in packager.LITERT.values()})
        for record in [*inputs["sources"], *inputs["models"]]:
            self.assertRegex(record["sha256"], r"^[0-9a-f]{64}$")
        for record in inputs["sources"]:
            self.assertRegex(record["url"], r"^https://dl\.google\.com/.*/2\.5\.0/")

    def test_engine_and_package_use_the_same_folders(self) -> None:
        stage = (WORKER / "src/phone/device/stage.rs").read_text(encoding="utf-8")
        for name in (packager.LIBRARY_DIR, packager.MODEL_DIR, packager.VOCABULARY, *packager.SOUND):
            self.assertIn(f'"{name}"', stage)

    def test_the_credits_name_what_was_added(self) -> None:
        notice = (WORKER / "NOTICE-android.txt").read_text(encoding="utf-8")
        for words in ("LiteRT 2.5.0", "Apache License", "Further changes made"):
            self.assertIn(words, notice)


if __name__ == "__main__":
    unittest.main()
