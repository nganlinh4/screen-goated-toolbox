#!/usr/bin/env python3
"""Package the live music engine for Android phones.

It starts from the prepared Windows models, which `package_live_music.py` makes, and from the
sound decoder, which `live_music_phone_sound.py` restates with TensorFlow. Each file must be
exactly the one that was tested.

The app fetches single files out of the published archive, so they lie in it as they are, and
a list beside it says where each one starts.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import struct
import zipfile
from pathlib import Path

import live_music_phone_models as phone_models
from worker_package import (
    FIXED_TIMESTAMP,
    MAX_ASSET_BYTES,
    input_path,
    prepare_output,
    sha256,
    verify,
    write_rust_licenses,
)

COMPONENT_ID = "android-live-music"
ASSET_PREFIX = "sgt-live-music-android-arm64"
TARGET = "aarch64-linux-android"
LIBRARY_DIR = "lib/arm64-v8a"
MODEL_DIR = "models/mrt2-small-phone"
ENGINE = f"{LIBRARY_DIR}/libsgt_live_music.so"
# Where each file comes from in the archives of LiteRT.
LITERT = {
    f"{LIBRARY_DIR}/libLiteRt.so": ("litert-2.5.0.aar", "jni/arm64-v8a/libLiteRt.so"),
    f"{LIBRARY_DIR}/libLiteRtClGlAccelerator.so": (
        "litert-gpu-2.5.0.aar",
        "jni/arm64-v8a/libLiteRtClGlAccelerator.so",
    ),
    "licenses/LiteRT-LICENSE.txt": ("litert-2.5.0.aar", "LICENSE"),
    "licenses/LiteRT-THIRD-PARTY-NOTICES.txt": ("litert-2.5.0.aar", "THIRD_PARTY_NOTICE.txt"),
}
SOUND = ("sound.tflite", "sound.safetensors")
VOCABULARY = "vocabulary.json"

MACHINE_ARM64 = 183
LOADED = 1
# Newer phones refuse libraries whose parts start at smaller steps.
PAGE = 16 * 1024
# A file in an archive starts behind this much, its name and its extra field.
LOCAL_HEADER = struct.Struct("<4s5H3L2H")


def validate_library(path: Path) -> Path:
    """Refuses what a 64-bit Arm phone with large pages cannot load."""
    data = path.read_bytes()
    if data[:5] != b"\x7fELF\x02" or struct.unpack_from("<H", data, 18)[0] != MACHINE_ARM64:
        raise ValueError(f"{path.name} is no library for 64-bit Arm")
    (table,) = struct.unpack_from("<Q", data, 32)
    size, count = struct.unpack_from("<2H", data, 54)
    for place in range(table, table + size * count, size):
        kind, *_, alignment = struct.unpack_from("<2L6Q", data, place)
        if kind == LOADED and alignment % PAGE:
            raise ValueError(f"{path.name} is not made for pages of 16 KB")
    return path


def unpack(archives: Path, output: Path) -> list[tuple[str, Path]]:
    files = []
    for path, (archive, member) in LITERT.items():
        target = output / Path(path).name
        with zipfile.ZipFile(archives / archive) as source, source.open(member) as reader:
            with target.open("wb") as writer:
                shutil.copyfileobj(reader, writer, 1024 * 1024)
        files.append((path, target))
    return files


def prepare_models(
    inputs: dict, windows: Path, sound: Path, output: Path
) -> list[tuple[str, Path]]:
    made = {
        "music.safetensors": phone_models.music(windows, output / "music.safetensors"),
        "words.safetensors": phone_models.words(windows, output / "words.safetensors"),
        VOCABULARY: windows / VOCABULARY,
        **{name: sound / name for name in SOUND},
    }
    expected = {record["path"]: record["sha256"] for record in inputs["models"]}
    if set(expected) != {f"{MODEL_DIR}/{name}" for name in made}:
        raise ValueError("The prepared models are not the listed ones")
    return [
        (f"{MODEL_DIR}/{name}", verify(path, expected[f"{MODEL_DIR}/{name}"]))
        for name, path in made.items()
    ]


def store(path: Path, files: list[tuple[str, Path]]) -> None:
    """Writes the files one after the other, without packing them."""
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_STORED) as target:
        for name, source in files:
            info = zipfile.ZipInfo(name, FIXED_TIMESTAMP)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            info.file_size = source.stat().st_size
            with source.open("rb") as reader, target.open(info, "w") as writer:
                shutil.copyfileobj(reader, writer, 1024 * 1024)


def places(path: Path) -> list[dict[str, object]]:
    """Where each file lies in the archive, read back from the archive itself."""
    records = []
    with zipfile.ZipFile(path) as source, path.open("rb") as archive:
        for info in source.infolist():
            archive.seek(info.header_offset)
            *_, name, extra = LOCAL_HEADER.unpack(archive.read(LOCAL_HEADER.size))
            offset = info.header_offset + LOCAL_HEADER.size + name + extra
            archive.seek(offset)
            digest = hashlib.sha256(archive.read(info.file_size)).hexdigest()
            records.append(
                {
                    "path": info.filename,
                    "offset": offset,
                    "sizeBytes": info.file_size,
                    "sha256": digest,
                }
            )
    return records


def package(output: Path, files: list[tuple[str, Path]]) -> Path:
    """Returns the list that describes the archive beside it."""
    # The libraries come first: with them the app finds out whether a phone is fast enough.
    files = sorted(files, key=lambda file: (not file[0].startswith("lib/"), file[0]))
    candidate = output / f"{ASSET_PREFIX}.candidate.zip"
    store(candidate, files)
    digest = sha256(candidate)
    archive = candidate.replace(output / f"{ASSET_PREFIX}-{digest[:16]}.zip")
    described = {
        "schemaVersion": 1,
        "id": COMPONENT_ID,
        "asset": archive.name,
        "sizeBytes": archive.stat().st_size,
        "sha256": digest,
        "files": places(archive),
    }
    wanted = [(name, path.stat().st_size, sha256(path)) for name, path in files]
    if [(file["path"], file["sizeBytes"], file["sha256"]) for file in described["files"]] != wanted:
        raise ValueError("The archive holds other bytes than its files")
    if described["sizeBytes"] > MAX_ASSET_BYTES:
        raise ValueError("The archive exceeds the release asset boundary")
    descriptor = archive.with_suffix(".packages.json")
    descriptor.write_text(json.dumps(described, indent=2) + "\n", encoding="utf-8")
    return descriptor


def read_inputs(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["library", "windows-models", "sound", "input-root", "output-dir"]:
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    output = prepare_output(repo, args.output_dir)
    scratch = output / "parts"
    scratch.mkdir(exist_ok=True)
    manifest = repo / "native/live_music_worker/Cargo.toml"
    windows_inputs = read_inputs(manifest.with_name("package-inputs.json"))
    inputs_path = manifest.with_name("package-inputs-android.json")
    inputs = read_inputs(inputs_path)
    for record in windows_inputs["models"]:
        verify(args.windows_models / Path(record["path"]).name, record["sha256"])
    for record in inputs["sources"]:
        input_path(args.input_root, record)
    inventory, notices = write_rust_licenses(repo, manifest, scratch, COMPONENT_ID, TARGET)
    files = [
        (ENGINE, args.library),
        *unpack(args.input_root, scratch),
        *prepare_models(inputs, args.windows_models, args.sound, scratch),
        *(
            (record["path"], input_path(args.input_root, record))
            for record in windows_inputs["licenses"]
        ),
        ("licenses/NOTICE.txt", manifest.with_name("NOTICE.txt")),
        ("licenses/NOTICE-android.txt", manifest.with_name("NOTICE-android.txt")),
        ("licenses/THIRD-PARTY-LICENSES.json", inventory),
        ("licenses/THIRD-PARTY-NOTICES.txt", notices),
        ("licenses/PACKAGE-INPUTS.json", inputs_path),
    ]
    for name, path in files:
        if name.startswith(LIBRARY_DIR):
            validate_library(path)
    print(package(output, files))
    shutil.rmtree(scratch)


if __name__ == "__main__":
    main()
