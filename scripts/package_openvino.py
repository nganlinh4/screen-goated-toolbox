#!/usr/bin/env python3
"""Create the deterministic Windows OpenVINO package for the processor.

Only what the screen reader needs: the runtime with its C interface, the ONNX
reader and the processor engine. Graphics, NPU and other formats stay out.
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from package_local_asr import package_component, validate_file, validate_x64_pe  # noqa: E402

COMPONENT_ID = "openvino-runtime"
VERSION = "2026.5.1"
SOURCE = {
    "name": "openvino-2026.5.1-23908-cp312-cp312-win_amd64.whl",
    "sizeBytes": 87_603_817,
    "sha256": "4820625a8b4e1070738ada559b0007200e6942fd73694102cef897397a1aa969",
}
LICENSES = f"openvino-{VERSION}.dist-info/licenses"
ENTRIES = {
    "openvino/libs/openvino.dll": "bin/x64/openvino.dll",
    "openvino/libs/openvino_c.dll": "bin/x64/openvino_c.dll",
    "openvino/libs/openvino_intel_cpu_plugin.dll": "bin/x64/openvino_intel_cpu_plugin.dll",
    "openvino/libs/openvino_onnx_frontend.dll": "bin/x64/openvino_onnx_frontend.dll",
    "openvino/libs/tbb12.dll": "bin/x64/tbb12.dll",
}


def extract(wheel: Path, output: Path) -> list[tuple[str, Path]]:
    validate_file(wheel, SOURCE["sizeBytes"], SOURCE["sha256"])
    files = []
    with zipfile.ZipFile(wheel) as source:
        notices = {
            name: f"licenses/{Path(name).name}"
            for name in source.namelist()
            if name.startswith(f"{LICENSES}/") and not name.endswith("/")
        }
        if len(set(notices.values())) != len(notices) or not notices:
            raise ValueError("the OpenVINO package has missing or ambiguous license files")
        for name, relative in {**ENTRIES, **notices}.items():
            target = output / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            with source.open(name) as reader, target.open("xb") as writer:
                shutil.copyfileobj(reader, writer, 1024 * 1024)
            if relative.startswith("bin/x64/"):
                validate_x64_pe(target)
            files.append((relative, target))
    return files


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wheel", type=Path, required=True, help=SOURCE["name"])
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()
    args.output_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="sgt-openvino-", dir=args.output_dir) as directory:
        files = extract(args.wheel, Path(directory))
        component = package_component(args.output_dir, COMPONENT_ID, VERSION, files)
    manifest = args.output_dir / "sgt_openvino.packages.json"
    manifest.write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "architecture": "x64",
                "components": [component],
                "sources": [SOURCE],
            },
            indent=2,
            sort_keys=True,
        )
        + "\n",
        encoding="utf-8",
    )
    print(manifest)
    print(f"{component['asset']} {component['sizeBytes']} {component['sha256']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
