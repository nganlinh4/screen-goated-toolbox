"""Exact file deltas, kept independent of noisy timing observations."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import struct
import zipfile

KINDS = ("artifact", "windows-compact", "android-full", "bundle")


def pe_sections(stream, length):
    # Raw section sizes include file alignment. llvm-size reports virtual sizes.
    if stream.read(2) != b"MZ":
        raise ValueError("Expected a Windows executable")
    stream.seek(60)
    stream.seek(int.from_bytes(stream.read(4), "little"))
    header = stream.read(24)
    if len(header) != 24 or not header.startswith(b"PE\0\0\x64\x86"):
        raise ValueError("Expected a Windows x64 executable")
    count, optional = struct.unpack_from("<H12xH", header, 6)
    stream.seek(optional, os.SEEK_CUR)
    parts = {}
    for _ in range(count):
        entry = stream.read(40)
        if len(entry) != 40:
            raise ValueError("Truncated PE section table")
        name, size, offset = struct.unpack_from("<8s8xII", entry)
        if offset + size > length:
            raise ValueError("Section outside executable")
        key = name.rstrip(b"\0").decode("ascii", "replace")
        parts[key] = parts.get(key, 0) + size
    if not parts.get(".text"):
        raise ValueError("Missing executable code")
    return parts


def archive_parts(stream, length, apk):
    with zipfile.ZipFile(stream) as archive:
        files = archive.infolist()
        packed = sum(entry.compress_size for entry in files)
        parts = {"Expanded entries": sum(entry.file_size for entry in files),
                 "Compressed entries": packed, "ZIP overhead": length - packed}
        if apk:
            if not {"AndroidManifest.xml", "classes.dex"} <= set(archive.namelist()):
                raise ValueError("Expected a Full APK")
            dex = [f for f in files if f.filename.startswith("classes") and f.filename.endswith(".dex")]
            parts["Expanded DEX"] = sum(f.file_size for f in dex)
            parts["Compressed DEX"] = sum(f.compress_size for f in dex)
            for folder, label in (("assets/", "assets"), ("lib/", "native libraries")):
                parts["Compressed " + label] = sum(f.compress_size for f in files if f.filename.startswith(folder))
            parts["Primary DEX"] = archive.getinfo("classes.dex").file_size
            profiles = {"assets/dexopt/baseline.prof", "assets/dexopt/baseline.profm"}
            parts["Embedded profiles"] = sum(f.file_size for f in files if f.filename in profiles)
        return parts


def identify(path, kind, profile):
    if kind not in KINDS or not profile.strip():
        raise ValueError("Specify an artifact kind and build profile")
    if kind in ("windows-compact", "android-full") and (
            not profile.startswith(kind + "/") or not profile.partition("/")[2].strip()):
        raise ValueError(f"Use a profile starting with {kind}/ and include target, toolchain, features and signing")
    with Path(path).open("rb") as stream:
        info = os.fstat(stream.fileno())
        if not info.st_size:
            raise ValueError("Empty artifact")
        parts = {}
        if kind == "windows-compact":
            parts = pe_sections(stream, info.st_size)
        elif kind in ("android-full", "bundle"):
            parts = archive_parts(stream, info.st_size, kind == "android-full")
        stream.seek(0)
        sha = hashlib.file_digest(stream, "sha256").hexdigest()
        end = os.fstat(stream.fileno())
        if (end.st_size, end.st_mtime_ns) != (info.st_size, info.st_mtime_ns):
            raise ValueError("Artifact changed during measurement")
    return dict(sha256=sha, artifactBytes=info.st_size, kind=kind, parts=parts)


def limits_for(kind, contract):
    if kind == "windows-compact":
        return {"Artifact": contract["windows"]["maxShippingBinaryBytes"]}
    if kind == "android-full":
        android = contract["android"]
        return {"Artifact": android["maxShippingArtifactBytes"], "Expanded DEX": android["maxDexBytes"],
                "Primary DEX": android["maxPrimaryDexBytes"], "Embedded profiles": android["maxEmbeddedProfileBytes"]}
    return {}


def compare(before, after, contract):
    for key in ("flow", "machine", "profile", "kind"):
        if not before.get(key) or before[key] != after.get(key):
            raise ValueError(f"Missing or different {key}")
    limits = limits_for(after["kind"], contract)
    required_parts = limits.keys() - {"Artifact"}
    if any(required_parts.difference(run["parts"]) for run in (before, after)):
        raise ValueError("Missing size measurements for a budgeted part")
    names = before["parts"].keys() | after["parts"].keys()
    # Archive totals were added over time. An absent metric in an older
    # manifest is unknown. An absent PE section really does contribute zero.
    if after["kind"] in ("android-full", "bundle"):
        names = before["parts"].keys() & after["parts"].keys()
    rows = []
    for name in ["Artifact", *sorted(names)]:
        old, new = [r["artifactBytes"] if name == "Artifact" else r["parts"].get(name, 0)
                    for r in (before, after)]
        limit = limits.get(name)
        delta = new - old
        status = "larger" if delta > 0 else "smaller" if delta < 0 else "unchanged"
        rows.append(dict(metric=name, baseline=old, candidate=new, delta=delta, limit=limit,
                         status="over budget" if limit is not None and new > limit else status))
    return rows
