"""Exercise the Windows build path rules without fetching dependencies."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from scripts.dev_cache_paths import unit_test_parent


SCRIPT = Path(__file__).resolve().parents[1] / "windows-build-paths.ps1"
PWSH = shutil.which("pwsh")


@unittest.skipUnless(os.name == "nt" and PWSH, "Windows PowerShell 7 is required")
class WindowsBuildPaths(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(dir=unit_test_parent())
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)

    def invoke(self, script):
        return subprocess.run(
            [PWSH, "-NoProfile", "-NonInteractive", "-Command",
             "$ErrorActionPreference = 'Stop'; . $env:PATH_HELPER\n" + script],
            cwd=self.root, capture_output=True, text=True, encoding="utf-8", timeout=30,
            env={**os.environ, "PATH_HELPER": str(SCRIPT), "PATH": f"{self.root};{os.environ['PATH']}",
                 "CARGO_HOME": str(self.root / "cache home")},
        )

    def test_specific_maps_follow_parents_and_exclude_unused_registries(self):
        sources = self.root / "cache home" / "registry" / "src"
        (sources / "unused").mkdir(parents=True)
        packages = [
            {"source": "registry+https://example.invalid",
             "manifest_path": str(sources / registry / package / "Cargo.toml")}
            for registry, package in (("b", "one"), ("a", "two"), ("a", "three"))
        ]
        (self.root / "metadata.json").write_text(json.dumps({"packages": packages}), encoding="ascii")
        (self.root / "cargo.cmd").write_text(
            '@echo off\nif not "%1"=="metadata" exit /b 2\ntype "%~dp0metadata.json"\n', encoding="ascii"
        )
        result = self.invoke('Get-SgtBuildSourceMaps "$PWD" Cargo.toml | ConvertTo-Json')
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = json.loads(result.stdout)
        keys = [row["Source"] for row in rows]
        self.assertEqual(keys, sorted(keys, key=len))
        registries = {row["Source"]: row["Destination"] for row in rows if row["Destination"].startswith("/crates/")}
        self.assertEqual(registries, {str(sources / "a"): "/crates/0", str(sources / "b"): "/crates/1"})

    def test_private_paths_are_rejected_across_encodings_and_byte_alignment(self):
        prefix = r"C:\Build space\Δ"
        for name, encoding in (("utf8", "utf-8"), ("wide", "utf-16le")):
            (self.root / name).write_bytes(b"\xff" + (prefix.replace("\\", "/") + "/file").encode(encoding))
        (self.root / "clean").write_bytes(b"\xff/crates/0/package/src/file.rs")
        result = self.invoke(r"""
            $prefix = 'C:\Build space\Δ'
            foreach ($name in 'utf8', 'wide') {
                try { Assert-ReleaseBinaryPrivacy (Join-Path $PWD $name) $prefix }
                catch { if ($_.Exception.Message -match 'private build path') { continue }; throw }
                throw 'Unmapped path accepted'
            }
            Assert-ReleaseBinaryPrivacy (Join-Path $PWD 'clean') $prefix
        """)
        self.assertEqual(result.returncode, 0, result.stderr)
