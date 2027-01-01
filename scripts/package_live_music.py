#!/usr/bin/env python3
"""Package the live music worker with the models it plays from.

The input folder holds the files of `package-inputs.json` under their own paths. The models
are prepared here for both engines, and each must come out exactly as it was tested.
"""
from __future__ import annotations

import argparse
import json
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Callable

import numpy as np
import onnx

import live_music_models as models
from worker_package import (
    input_path,
    package,
    prepare_output,
    validate_x64_pe,
    verify,
    worker_version,
    write_rust_licenses,
)

COMPONENT_ID = "live-music"
PROTOCOL = "sgtm-v1"
WORKER_PATH = "bin/x64/sgt-live-music-worker.exe"
MODEL_DIR = "models/mrt2-small"
# The mapper's loop always takes this many turns.
MAPPER_TURNS = 8
# The pieces before this one are control signs and the 256 bytes.
FIRST_BYTE = 3
FIRST_PIECE = FIRST_BYTE + 256


def composer(model: onnx.ModelProto) -> None:
    models.pack_weights(model)


def sampler(model: onnx.ModelProto) -> None:
    models.pack_weights(model)


def sound(model: onnx.ModelProto) -> None:
    models.halve_weights(model)


def text(model: onnx.ModelProto) -> None:
    names = {"serving_default_ids:0": "ids", "serving_default_paddings:0": "paddings"}
    models.rename_ends(model, names, ["embedding"])
    models.pack_weights(model)


def mapper(model: onnx.ModelProto) -> None:
    models.unroll_loop(model, MAPPER_TURNS)
    names = {"serving_default_args_0:0": "embedding", "serving_default_args_1:0": "noise"}
    models.rename_ends(model, names, ["style"])
    models.halve_weights(model)
    # The same prompt must always mean the same style, as in the original.
    noise = np.random.RandomState(0).randn(768).astype(np.float32)
    models.fix_input(model, "noise", noise)


def quantizer(model: onnx.ModelProto) -> None:
    models.rename_ends(model, {"quantize_inputs:0": "style"}, ["tokens"])
    models.halve_weights(model)


PREPARE: dict[str, tuple[str, Callable[[onnx.ModelProto], None]]] = {
    "composer.onnx": ("mrt2_small/lm_step.onnx", composer),
    "sampler.onnx": ("mrt2_small/depth_sample.onnx", sampler),
    "sound.onnx": ("spectrostream/codec_step.onnx", sound),
    "text.onnx": ("musiccoca/text_encoder.onnx", text),
    "mapper.onnx": ("musiccoca/mapper.onnx", mapper),
    "quantizer.onnx": ("musiccoca/pretrained_vector_quantizer.onnx", quantizer),
}
VOCABULARY = ("vocabulary.json", "musiccoca/spm.model")


def prepare(name: str, root: Path, output: Path) -> Path:
    source, steps = PREPARE[name]
    model = models.load(root / source)
    steps(model)
    models.save(model, output / name)
    return output / name


def write_vocabulary(source: Path, target: Path) -> Path:
    from sentencepiece import sentencepiece_model_pb2

    words = sentencepiece_model_pb2.ModelProto()
    words.ParseFromString(source.read_bytes())
    pieces = [[piece.piece, piece.score] for piece in words.pieces[FIRST_PIECE:]]
    content = {"bytes": FIRST_BYTE, "first": FIRST_PIECE, "pieces": pieces}
    target.write_text(
        json.dumps(content, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
    )
    return target


def prepare_all(inputs: dict, root: Path, output: Path) -> list[tuple[str, Path]]:
    for record in inputs["sources"]:
        input_path(root, record)
    made = {VOCABULARY[0]: write_vocabulary(root / VOCABULARY[1], output / VOCABULARY[0])}
    # Two at a time, because the largest model needs several gigabytes of memory.
    with ProcessPoolExecutor(max_workers=2) as pool:
        jobs = {name: pool.submit(prepare, name, root, output) for name in PREPARE}
        made |= {name: job.result() for name, job in jobs.items()}
    expected = {record["path"]: record["sha256"] for record in inputs["models"]}
    if set(expected) != {f"{MODEL_DIR}/{name}" for name in made}:
        raise ValueError("The prepared models are not the listed ones")
    return [
        (f"{MODEL_DIR}/{name}", verify(path, expected[f"{MODEL_DIR}/{name}"]))
        for name, path in made.items()
    ]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["worker", "input-root", "output-dir"]:
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    output = prepare_output(repo, args.output_dir)
    manifest = repo / "native/live_music_worker/Cargo.toml"
    inputs_path = manifest.with_name("package-inputs.json")
    inputs = json.loads(inputs_path.read_text(encoding="utf-8"))
    validate_x64_pe(args.worker)
    inventory, notices = write_rust_licenses(repo, manifest, output, COMPONENT_ID)
    files = [
        (WORKER_PATH, args.worker),
        *prepare_all(inputs, args.input_root, output),
        *((record["path"], input_path(args.input_root, record)) for record in inputs["licenses"]),
        ("licenses/NOTICE.txt", manifest.with_name("NOTICE.txt")),
        ("licenses/THIRD-PARTY-LICENSES.json", inventory),
        ("licenses/THIRD-PARTY-NOTICES.txt", notices),
        ("licenses/PACKAGE-INPUTS.json", inputs_path),
    ]
    print(package(output, COMPONENT_ID, worker_version(manifest), PROTOCOL, files))


if __name__ == "__main__":
    main()
