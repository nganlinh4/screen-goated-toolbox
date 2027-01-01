import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest
from unittest import mock
import zipfile

from scripts.dev_cache_paths import unit_test_parent

SCRIPT = Path(__file__).resolve().parents[1] / "package_openvino.py"
SPEC = importlib.util.spec_from_file_location("package_openvino", SCRIPT)
assert SPEC and SPEC.loader
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


def library() -> bytes:
    return b"MZ" + bytes(58) + struct.pack("<I", 64) + b"PE\0\0" + struct.pack("<H", 0x8664)


class OpenVinoPackageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=unit_test_parent())
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def wheel(self, notices: list[str]) -> Path:
        wheel = self.root / "openvino.whl"
        with zipfile.ZipFile(wheel, "w") as archive:
            for name in MODULE.ENTRIES:
                archive.writestr(name, library())
            archive.writestr("openvino/libs/openvino_intel_gpu_plugin.dll", library())
            for name in notices:
                archive.writestr(f"{MODULE.LICENSES}/{name}", b"terms")
        source = {
            "sizeBytes": wheel.stat().st_size,
            "sha256": MODULE.package_component.__globals__["sha256"](wheel),
        }
        patch = mock.patch.dict(MODULE.SOURCE, source)
        patch.start()
        self.addCleanup(patch.stop)
        return wheel

    def test_only_the_processor_runtime_and_every_license_are_packaged(self):
        wheel = self.wheel(["LICENSE", "licensing/onetbb.txt"])
        files = MODULE.extract(wheel, self.root / "out")
        self.assertEqual(
            sorted(relative for relative, _ in files),
            sorted([*MODULE.ENTRIES.values(), "licenses/LICENSE", "licenses/onetbb.txt"]),
        )

    def test_licenses_that_are_missing_or_share_a_name_are_rejected(self):
        for index, notices in enumerate([[], ["LICENSE", "licensing/LICENSE"]]):
            with self.subTest(notices=notices), self.assertRaises(ValueError):
                MODULE.extract(self.wheel(notices), self.root / f"out-{index}")

    def test_a_changed_source_package_is_rejected(self):
        wheel = self.wheel(["LICENSE"])
        wheel.write_bytes(wheel.read_bytes() + b"x")
        with self.assertRaises(ValueError):
            MODULE.extract(wheel, self.root / "out")


if __name__ == "__main__":
    unittest.main()
