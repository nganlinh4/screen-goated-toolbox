import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scripts.dev_cache_paths import unit_test_parent

SCRIPTS = Path(__file__).resolve().parents[2] / ".agents/skills/sgt-optimize/scripts"


def load_launch_cycle():
    with patch.object(sys, "path", [str(SCRIPTS), *sys.path]):
        spec = importlib.util.spec_from_file_location("launch_cycle", SCRIPTS / "launch-cycle.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module


class LaunchCycleTests(unittest.TestCase):
    def setUp(self):
        self.cycle = load_launch_cycle()

    def test_only_a_large_visible_window_of_the_app_ends_the_launch_timer(self):
        windows = {1: (7, True, (0, 0, 900, 600)), 2: (5, False, (0, 0, 900, 600)),
                   3: (5, True, (0, 0, 120, 40)), 4: (5, True, (10, 10, 910, 610))}
        gui = SimpleNamespace(IsWindowVisible=lambda hwnd: windows[hwnd][1],
                              GetWindowRect=lambda hwnd: windows[hwnd][2])
        process = SimpleNamespace(GetWindowThreadProcessId=lambda hwnd: (0, windows[hwnd][0]))
        desktop = SimpleNamespace(EnumDesktopWindows=lambda: list(windows))
        modules = dict(win32gui=gui, win32process=process, pywintypes=SimpleNamespace(error=OSError))
        with patch.dict(sys.modules, modules):
            self.assertEqual(self.cycle.main_window(desktop, 5), 4)
            self.assertIsNone(self.cycle.main_window(desktop, 9))

    def run_main(self, root, digests):
        order = []

        def launch(_, artifact, state, settle):
            order.append(Path(artifact).stem)
            return {metric: 100.0 for metric in self.cycle.METRICS}

        runs = [root / "old-run", root / "new-run"]
        args = ["launch-cycle.py", "--pairs", "3"]
        for flag, run, name in zip(("--before", "--after"), runs, ("old", "new")):
            run.mkdir()
            (root / f"{name}.exe").write_bytes(name.encode())
            args += [flag, str(run), str(root / f"{name}.exe")]
        psutil = SimpleNamespace(cpu_percent=lambda: 12.0,
                                 virtual_memory=lambda: SimpleNamespace(available=8 * 1024**3))
        with patch.dict(sys.modules, dict(psutil=psutil)), patch.object(sys, "argv", args), \
                patch.multiple(self.cycle, launch_once=launch, run_dir=Path,
                               manifest=lambda run: dict(run=run.name, sha256=digests[run.name])), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            self.cycle.main()
        return order, runs

    def test_pairs_alternate_after_one_unmeasured_launch_each(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            root = Path(temp)
            digests = {f"{name}-run": self.cycle.digest(self.write(root, name)) for name in ("old", "new")}
            order, runs = self.run_main(root, digests)
            self.assertEqual(order, ["old", "new", "old", "new", "new", "old", "old", "new"])
            old, new = (json.loads((run / "samples.json").read_text("utf-8")) for run in runs)
            self.assertEqual(old["pairing"], new["pairing"])
            self.assertTrue(all(len(row["values"]) == 3 for row in old["series"] + new["series"]))

    def test_a_replaced_executable_is_refused(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp, self.assertRaises(SystemExit):
            self.run_main(Path(temp), {"old-run": "0" * 64, "new-run": "0" * 64})

    @staticmethod
    def write(root, name):
        path = root / f"{name}.exe"
        path.write_bytes(name.encode())
        return path


if __name__ == "__main__":
    unittest.main()
