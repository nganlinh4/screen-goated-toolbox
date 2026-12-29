"""Path guards shared by deterministic package builders."""

from __future__ import annotations

import os
from pathlib import Path
import stat
import tempfile


def _child_directory(parent: Path, name: str) -> Path:
    child = parent / name
    child.mkdir(exist_ok=True)
    info = child.lstat()
    if not stat.S_ISDIR(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError(f"Scratch directory is redirected: {child}")
    return child


def unit_test_parent() -> Path:
    """Short-lived, private test fixtures always live below the scoped temp root."""
    base = Path(tempfile.gettempdir()).resolve(strict=True)
    if base.name.casefold() != "screen-goated-toolbox":
        base = _child_directory(base, "screen-goated-toolbox")
    return _child_directory(base, "unit-tests")


def managed_cache_root() -> Path:
    configured = os.environ.get("SGT_DEV_CACHE_ROOT")
    if configured:
        return Path(configured).resolve()
    local_app_data = os.environ.get("LOCALAPPDATA")
    if not local_app_data:
        raise ValueError("LOCALAPPDATA is required to resolve the managed dev cache")
    return (Path(local_app_data) / "SGT-Development" / "cache").resolve()


def package_job_parent() -> Path:
    """Release, validation and dependency jobs share the existing scratch TTL."""
    if os.name != "nt" and not os.environ.get("SGT_DEV_CACHE_ROOT"):
        return _child_directory(unit_test_parent(), "build")
    root = managed_cache_root()
    root.mkdir(parents=True, exist_ok=True)
    for name in ("packages", "jobs", "cli"):
        root = _child_directory(root, name)
    return root


def evidence_directory(name: str) -> Path:
    """One independently expiring diagnostic job, never a path supplied by a report."""
    if not name.isascii() or not name.replace("-", "").isalnum():
        raise ValueError("Expected a diagnostic job name")
    root = managed_cache_root()
    root.mkdir(parents=True, exist_ok=True)
    return _child_directory(_child_directory(root, "evidence"), name)


def require_repo_or_managed_cache(repo: Path, path: Path, label: str) -> Path:
    resolved = path.resolve()
    try:
        resolved.relative_to(repo.resolve())
        return resolved
    except ValueError:
        pass
    cache = managed_cache_root()
    try:
        relative = resolved.relative_to(cache)
    except ValueError as error:
        raise ValueError(
            f"{label} must stay inside the repository or managed dev cache"
        ) from error
    if not relative.parts or relative.parts[0] not in {
        "cargo",
        "packages",
        "evidence",
        "performance",
        "staging",
    }:
        raise ValueError(f"{label} is outside an allowed managed-cache area")
    return resolved


def manifest_path(repo: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(repo.resolve()).as_posix()
    except ValueError:
        return str(path.resolve())
