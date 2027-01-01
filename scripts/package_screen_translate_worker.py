#!/usr/bin/env python3
"""Package the pinned native incremental Screen Translate component."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from worker_package import (
    input_path,
    package,
    prepare_output,
    sha256,
    validate_x64_pe,
    worker_version,
    write_rust_licenses,
)

COMPONENT_ID = "screen-text-detector"
PROTOCOL = "sgts-v1"
WORKER_PATH = "bin/x64/sgt-screen-text-detector-worker.exe"
MODELS = "models/pp-ocr-screen-text/"
# Our own files, kept beside the worker's source.
OWN_MODEL_FILES = ["readers.json", "icons.onnx"]


def compact_recognizer_model(source: Path, target: Path) -> str:
    """Append a top-3 output so the worker never copies the full probability grid."""
    import onnx
    from onnx import TensorProto, helper

    model = onnx.load(source, load_external_data=False)
    if len(model.graph.output) != 1:
        raise RuntimeError("recognizer model must expose exactly one probability output")
    probabilities = model.graph.output[0].name
    values = f"{probabilities}_top3_values"
    indices = f"{probabilities}_top3_indices"
    opset = next(
        (entry.version for entry in model.opset_import if entry.domain in ("", "ai.onnx")),
        None,
    )
    if opset is None:
        raise RuntimeError("recognizer model has no default ONNX opset")
    if opset >= 10:
        k_name = f"{probabilities}_top3_k"
        model.graph.initializer.append(helper.make_tensor(k_name, TensorProto.INT64, [1], [3]))
        node = helper.make_node(
            "TopK", [probabilities, k_name], [values, indices], axis=-1, largest=1, sorted=1
        )
    else:
        node = helper.make_node("TopK", [probabilities], [values, indices], axis=-1, k=3)
    model.graph.node.append(node)
    del model.graph.output[:]
    model.graph.output.extend(
        [
            helper.make_tensor_value_info(values, TensorProto.FLOAT, [None, None, 3]),
            helper.make_tensor_value_info(indices, TensorProto.INT64, [None, None, 3]),
        ]
    )
    onnx.checker.check_model(model)
    onnx.save_model(model, target)
    onnx.checker.check_model(onnx.load(target, load_external_data=False))
    return sha256(target)


def model_inputs(inputs: dict, input_root: Path, output: Path) -> list[tuple[str, Path]]:
    files = []
    for section in ["models", "licenses"]:
        for record in inputs[section]:
            source = input_path(input_root, record)
            if transformation := record.get("transformation"):
                if transformation != "sorted-top3":
                    raise ValueError("Unknown model transformation")
                transformed = output / (record["packagedSha256"] + ".onnx")
                if compact_recognizer_model(source, transformed) != record["packagedSha256"]:
                    raise ValueError("Transformed model differs from reviewed bytes")
                source = transformed
            files.append((record["path"], source))
    return files


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["worker", "input-root", "output-dir"]:
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    output = prepare_output(repo, args.output_dir)
    manifest = repo / "native/screen_translate_worker/Cargo.toml"
    inputs_path = manifest.with_name("package-inputs.json")
    inputs = json.loads(inputs_path.read_text(encoding="utf-8"))
    validate_x64_pe(args.worker)
    inventory, notices = write_rust_licenses(repo, manifest, output, COMPONENT_ID)
    files = [
        (WORKER_PATH, args.worker),
        *model_inputs(inputs, args.input_root, output),
        ("licenses/THIRD-PARTY-LICENSES.json", inventory),
        ("licenses/THIRD-PARTY-NOTICES.txt", notices),
        ("licenses/PACKAGE-INPUTS.json", inputs_path),
        *((MODELS + name, manifest.with_name(name)) for name in OWN_MODEL_FILES),
    ]
    print(package(output, COMPONENT_ID, worker_version(manifest), PROTOCOL, files))


if __name__ == "__main__":
    main()
