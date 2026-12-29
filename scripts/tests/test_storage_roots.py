"""Keep scratch in known locations even when tools run outside CI."""
import ast
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from scripts.dev_cache_paths import package_job_parent, unit_test_parent


class ScratchRootsTests(unittest.TestCase):
    def test_cached_benchmark_binaries_are_separate_from_persistent_results(self):
        from scripts import catalog_benchmark_day as catalog

        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as scratch:
            base = Path(scratch).resolve()
            day = base / "checkpoints" / "run"
            source = base / "input.exe"
            day.mkdir(parents=True)
            with patch.dict(os.environ, SGT_DEV_CACHE_ROOT=str(base / "cache")):
                binary = catalog.benchmark_binary(day)
                self.assertTrue(binary.is_relative_to(base / "cache" / "evidence"))
                self.assertNotEqual(binary, catalog.benchmark_binary(base / "other" / "run"))
                for contents in [b"first", b"second"]:
                    source.write_bytes(contents)
                    catalog.publish_binary(day, source)
                    self.assertEqual(binary.read_bytes(), contents)
                with self.assertRaises(FileNotFoundError):
                    catalog.publish_binary(day, base / "missing")
                self.assertEqual(binary.read_bytes(), b"second")
                self.assertEqual(list(day.iterdir()), [])
                self.assertEqual(list(binary.parent.iterdir()), [binary])

    def test_failed_screenshot_never_reuses_or_removes_a_neighboring_profile(self):
        from scripts import preset_day

        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as scratch:
            base = Path(scratch)
            old = base / "capture.profile"
            old.mkdir()
            (old / "keep").write_bytes(b"unchanged")
            with patch.dict(os.environ, SGT_DEV_CACHE_ROOT=str(base / "cache")), patch.object(
                preset_day.subprocess, "run", side_effect=subprocess.TimeoutExpired("browser", 1),
            ) as run:
                with self.assertRaises(subprocess.TimeoutExpired):
                    preset_day.screenshot("about:blank", base / "capture.png", 500, 400)
                arguments = run.call_args.args[0]
                path = next(a.split("=", 1)[1] for a in arguments if a.startswith("--user-data-dir="))
                self.assertTrue(Path(path).is_relative_to(base / "cache"))
                self.assertFalse(Path(path).exists())
                self.assertEqual((old / "keep").read_bytes(), b"unchanged")

    def test_scoped_temp_and_job_roots(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as scratch:
            base = Path(scratch).resolve()
            expected = base / "screen-goated-toolbox" / "unit-tests"
            for inherited in (base, expected.parent):
                with patch.object(tempfile, "gettempdir", return_value=str(inherited)):
                    self.assertEqual(unit_test_parent(), expected)
            with patch.dict(os.environ, SGT_DEV_CACHE_ROOT=str(base / "cache")):
                self.assertEqual(package_job_parent(), base / "cache/packages/jobs/cli")

    def test_unrecognized_temp_parent_is_preserved(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as scratch:
            occupied = Path(scratch) / "screen-goated-toolbox"
            occupied.write_bytes(b"keep")
            with patch.object(tempfile, "gettempdir", return_value=scratch):
                with self.assertRaises((ValueError, OSError)):
                    unit_test_parent()
            self.assertEqual(occupied.read_bytes(), b"keep")

    def test_python_scratch_has_explicit_parent(self):
        repo = Path(__file__).resolve().parents[2]
        names = subprocess.check_output(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard",
             "--", "scripts/*.py", "tests/*.py", "mobile/*.py", "parity-fixtures/*.py"], cwd=repo
        ).decode("utf-8").split("\0")
        creation = {"NamedTemporaryFile", "TemporaryDirectory", "TemporaryFile", "mkdtemp", "mkstemp"}
        loose = []
        for name in names:
            path = repo / name
            if not path.is_file():
                continue
            tree = ast.parse(path.read_text(encoding="utf-8-sig"), filename=name)
            for call in ast.walk(tree):
                if not isinstance(call, ast.Call):
                    continue
                function = call.func
                if isinstance(function, ast.Attribute) and isinstance(function.value, ast.Name):
                    if function.value.id != "tempfile" or function.attr not in creation:
                        continue
                elif not (isinstance(function, ast.Name) and function.id in creation):
                    continue
                if not any(arg.arg == "dir" and not (
                    isinstance(arg.value, ast.Constant) and arg.value.value is None
                ) for arg in call.keywords):
                    loose.append(f"{name}:{call.lineno}")
        self.assertFalse(loose, f"Supply an owned scratch parent at {loose}")
