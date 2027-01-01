"""What every native worker package shares: pinned inputs, licenses and one reproducible zip."""
from __future__ import annotations

import base64
import hashlib
import json
import re
import shutil
import struct
import subprocess
import urllib.request
import zipfile
from pathlib import Path

FIXED_TIMESTAMP = (1980, 1, 1, 0, 0, 0)
MACHINE_X64 = 0x8664
WINDOWS_TARGET = "x86_64-pc-windows-msvc"
MAX_ASSET_BYTES = 2_000_000_000
LICENSE_PREFIXES = ("license", "licence", "copying", "notice", "copyright")
# First-party crates carry the repository license, not a third-party notice.
FIRST_PARTY = frozenset(
    {
        "sgt-live-music-protocol",
        "sgt-live-music-worker",
        "sgt-screen-text-detector-protocol",
        "sgt-screen-translate-worker",
    }
)
# Repositories whose crates leave their license file out, and our copy of it from the
# commit the crates were published from.
UPSTREAM_LICENSES = {
    "https://github.com/intel/openvino-rs": "openvino-rs-LICENSE",
    "https://github.com/jni-rs/jni-rs": "jni-rs-LICENSE-MIT",
    "https://github.com/jni-rs/jni-sys": "jni-sys-LICENSE-MIT",
}
UPSTREAM_LICENSE_ROOT = (
    Path(__file__).resolve().parents[1] / "native/screen_translate_worker/licenses"
)


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def worker_version(manifest: Path) -> str:
    match = re.search(
        r'^version\s*=\s*"([^"]+)"', manifest.read_text(encoding="utf-8"), re.MULTILINE
    )
    if not match:
        raise RuntimeError("worker version is missing")
    return match.group(1)


def validate_x64_pe(path: Path) -> None:
    if not path.is_file() or path.is_symlink():
        raise RuntimeError(f"worker is not a regular file: {path}")
    with path.open("rb") as stream:
        dos = stream.read(64)
        if len(dos) != 64 or dos[:2] != b"MZ":
            raise RuntimeError("worker is not a PE executable")
        stream.seek(struct.unpack_from("<I", dos, 0x3C)[0])
        header = stream.read(6)
    if header[:4] != b"PE\0\0" or struct.unpack_from("<H", header, 4)[0] != MACHINE_X64:
        raise RuntimeError("worker is not an x64 PE executable")


def verify(path: Path, digest: str) -> Path:
    if not path.is_file() or path.is_symlink() or sha256(path) != digest:
        raise ValueError(f"Package input differs from pinned bytes: {path}")
    return path


def license_files(package: dict[str, object], upstream: Path) -> list[Path]:
    files = sorted(
        path
        for path in Path(package["manifest_path"]).parent.iterdir()
        if path.is_file()
        and not path.is_symlink()
        and path.name.casefold().startswith(LICENSE_PREFIXES)
    )
    if not files and (name := UPSTREAM_LICENSES.get(package.get("repository"))):
        files = [upstream / name]
    if not files:
        raise RuntimeError(f"license files are missing for {package['name']}")
    return files


def is_shipped(dependency: dict) -> bool:
    """False for what only the tests need."""
    kinds = dependency.get("dep_kinds")
    return not kinds or any(kind["kind"] != "dev" for kind in kinds)


def third_party_packages(metadata: dict) -> list[dict[str, object]]:
    """Every package reachable from the resolve root, minus first-party crates."""
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    pending = [metadata["resolve"]["root"]]
    reachable: set[str] = set()
    while pending:
        package_id = pending.pop()
        if package_id in reachable:
            continue
        reachable.add(package_id)
        pending.extend(
            dependency["pkg"] for dependency in nodes[package_id]["deps"] if is_shipped(dependency)
        )
    return [
        packages[package_id]
        for package_id in reachable
        if packages[package_id]["name"] not in FIRST_PARTY
    ]


def dependency_packages(
    repo: Path, manifest: Path, target: str
) -> list[dict[str, object]]:
    result = subprocess.run(
        [
            "cargo", "metadata", "--locked", "--filter-platform", target,
            "--format-version", "1", "--manifest-path", str(manifest),
        ],
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    return third_party_packages(json.loads(result.stdout))


def write_rust_licenses(
    repo: Path, manifest: Path, output: Path, component: str, target: str = WINDOWS_TARGET
) -> tuple[Path, Path]:
    records = []
    notices = [
        f"Screen Goated Toolbox - {component} third-party notices",
        "Full upstream license files follow for every resolved Rust dependency.",
    ]
    packages = sorted(
        dependency_packages(repo, manifest, target),
        key=lambda item: (item["name"], item["version"]),
    )
    for package in packages:
        files = license_files(package, UPSTREAM_LICENSE_ROOT)
        file_records = []
        notices.append(
            f"\n{'=' * 78}\n{package['name']} {package['version']}\n"
            f"License: {package.get('license')}\nSource: {package.get('repository')}"
        )
        for path in files:
            data = path.read_bytes()
            file_records.append(
                {
                    "name": path.name,
                    "sizeBytes": len(data),
                    "sha256": hashlib.sha256(data).hexdigest(),
                    "base64": base64.b64encode(data).decode("ascii"),
                }
            )
            notices.append(f"\n--- {path.name} ---\n{data.decode('utf-8').rstrip()}\n")
        records.append(
            {
                "name": package["name"],
                "version": package["version"],
                "licenseExpression": package.get("license"),
                "repository": package.get("repository"),
                "files": file_records,
            }
        )
    inventory = output / f".{component}-third-party-licenses.json"
    notice = output / f".{component}-third-party-notices.txt"
    inventory.write_text(
        json.dumps(
            {"schemaVersion": 1, "rust": records},
            ensure_ascii=False,
            sort_keys=True,
            separators=(",", ":"),
        )
        + "\n",
        encoding="utf-8",
    )
    notice.write_text("\n".join(notices), encoding="utf-8")
    return inventory, notice


def archive(path: Path, files: list[tuple[str, Path]]) -> None:
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as target:
        for relative, source in sorted(files):
            info = zipfile.ZipInfo(relative, FIXED_TIMESTAMP)
            info.compress_type = zipfile.ZIP_DEFLATED
            info._compresslevel = 1
            info.create_system = 3
            info.external_attr = (0o100755 if relative.endswith(".exe") else 0o100644) << 16
            with source.open("rb") as reader, target.open(info, "w") as writer:
                shutil.copyfileobj(reader, writer, 1024 * 1024)


def package(
    output: Path, component: str, version: str, protocol: str, files: list[tuple[str, Path]]
) -> Path:
    """Writes the archive twice, which proves that it is reproducible, and describes it."""
    records = [
        {"path": relative, "sizeBytes": path.stat().st_size, "sha256": sha256(path)}
        for relative, path in sorted(files)
    ]
    first = output / f"{component}.candidate.zip"
    second = output / f"{component}.verify.zip"
    archive(first, files)
    digest = sha256(first)
    archive(second, files)
    if sha256(second) != digest:
        raise ValueError("Component package is not deterministic")
    second.unlink()
    name = f"{component}-{version}-{digest[:16]}.zip"
    destination = output / name
    if destination.exists():
        verify(destination, digest)
        first.unlink()
    else:
        first.rename(destination)
    described = {
        "id": component,
        "version": version,
        "protocol": protocol,
        "asset": name,
        "assetPath": str(destination),
        "sizeBytes": destination.stat().st_size,
        "sha256": digest,
        "unpackedSizeBytes": sum(record["sizeBytes"] for record in records),
        "files": records,
    }
    if described["sizeBytes"] > MAX_ASSET_BYTES:
        raise ValueError("Component exceeds the release asset boundary")
    descriptor = output / f"{component.replace('-', '_')}.packages.json"
    descriptor.write_text(
        json.dumps({"schemaVersion": 1, "architecture": "x64", "component": described}, indent=2)
        + "\n",
        encoding="utf-8",
    )
    return descriptor


def prepare_output(repo: Path, output: Path) -> Path:
    output = output.resolve()
    if output.is_relative_to(repo):
        raise ValueError("Package output must be outside the repository")
    output.mkdir(parents=True, exist_ok=True)
    return output


def input_path(root: Path, record: dict) -> Path:
    """A pinned input with checked bytes. One that is missing is downloaded first."""
    relative = Path(record["path"])
    if relative.is_absolute() or ".." in relative.parts:
        raise ValueError("Package input must be relative")
    path = root / relative
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        partial = path.with_name(f"{path.name}.partial")
        with urllib.request.urlopen(record["url"]) as reader, partial.open("wb") as writer:
            shutil.copyfileobj(reader, writer, 1024 * 1024)
        verify(partial, record["sha256"]).rename(path)
    return verify(path, record["sha256"])
