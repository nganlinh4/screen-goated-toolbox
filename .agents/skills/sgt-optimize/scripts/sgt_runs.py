"""Storage boundaries and source identity shared by the SGT optimization tools."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import platform
import re
import secrets
import stat
import subprocess
import sys
from datetime import datetime, timezone

import artifact_size

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT))
from scripts.dev_cache_paths import evidence_directory, managed_cache_root  # noqa: E402


def now():
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def fingerprint(paths, *, file_digest=digest):
    # Hash the working bytes, including staged and untracked changes. Avoid
    # invalidating a scan measurement every time unrelated documentation changes.
    names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *paths)
    result = hashlib.sha256()
    count = 0
    for name in sorted(set(names.split(b"\0")) - {b""}):
        path = ROOT / name.decode("utf-8")
        if path.is_file() and not path.is_symlink():
            result.update(name + b"\0" + bytes.fromhex(file_digest(path)))
            count += 1
    if not count:
        raise ValueError(f"No source files matched {paths}")
    return result.hexdigest()


def machine():
    # No user name, host name, serial number or process command line in evidence.
    return dict(os=platform.system(), release=platform.version(), arch=platform.machine(),
                cpu=os.environ.get("PROCESSOR_IDENTIFIER", platform.processor()), logical=os.cpu_count())


def read(path):
    return json.loads(Path(path).read_text(encoding="utf-8-sig"))


def write_new(path, data):
    with Path(path).open("x", encoding="utf-8") as stream:
        json.dump(data, stream, indent=2, ensure_ascii=False, allow_nan=False)
        stream.write("\n")


def redirected(path):
    info = path.lstat()
    return stat.S_ISLNK(info.st_mode) or bool(getattr(info, "st_file_attributes", 0) & 0x400)


def cache():
    local = Path(os.environ["LOCALAPPDATA"]).resolve(strict=True)
    dev = local / "SGT-Development"
    root = managed_cache_root()
    if root != dev / "cache" or any(p.exists() and redirected(p) for p in (dev, root)):
        raise ValueError("Expected the managed SGT development cache")
    return root


def state_dir(create=False):
    base = cache().parent
    for name in ("checkpoints", "sgt-optimize"):
        base = base / name
        if create:
            base.mkdir(exist_ok=True)
        if base.exists() and (redirected(base) or not base.is_dir()):
            raise ValueError("Unexpected checkpoint path")
    return base


def new_run(flow, **identity):
    cache()
    name = f"opt-{flow}-{datetime.now(timezone.utc):%Y%m%d-%H%M%S}-{secrets.token_hex(4)}"
    data = dict(schema=1, flow=flow, run=name, started=now(), machine=machine(), **identity)
    folder = evidence_directory(name)
    write_new(folder / "run.json", data)
    return folder


def start(flow, paths, artifact, profile, kind="artifact"):
    return new_run(flow, revision=git("rev-parse", "HEAD").decode().strip(),
                   source=fingerprint(paths), profile=profile, **artifact_size.identify(artifact, kind, profile))


def repeat(folder, artifact):
    # A retained baseline still belongs to the tree it was built from.
    data = manifest(folder)
    identity = artifact_size.identify(artifact, data.get("kind", "artifact"), data["profile"])
    if identity["sha256"] != data["sha256"]:
        raise ValueError("Artifact differs from the registered build")
    return new_run(data["flow"], repeatedFrom=data["run"], revision=data["revision"],
                   source=data["source"], profile=data["profile"], **identity)


def run_dir(path):
    folder = Path(path).absolute()
    expected = cache() / "evidence"
    if (folder.parent != expected or not re.fullmatch(r"opt-[a-z0-9-]+", folder.name)
            or folder.resolve(strict=True) != folder or redirected(folder) or redirected(expected)):
        raise ValueError("Use a fresh run from inventory.py start")
    return folder


def evidence(folder, name):
    p = folder / name
    if (not name or Path(name).name != name or ":" in name or not p.is_file()
            or redirected(p) or p.resolve(strict=True).parent != folder):
        raise ValueError("Expected a regular evidence file in this run")
    return p


def manifest(folder):
    data = read(evidence(folder, "run.json"))
    if data.get("schema") != 1 or data["run"] != folder.name:
        raise ValueError("Mismatched run manifest")
    return data
