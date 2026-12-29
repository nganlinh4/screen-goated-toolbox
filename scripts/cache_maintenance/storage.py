"""Read-only inventory, disk accounting, and guarded removal of selected entries."""

from __future__ import annotations

import ctypes
import os
import stat
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass, field
from pathlib import Path


GIB = 1024**3
MIB = 1024**2
DAY = 86400
REPARSE = getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400)
SPECIAL = stat.FILE_ATTRIBUTE_COMPRESSED | stat.FILE_ATTRIBUTE_SPARSE_FILE
PROTECTED = {
    ".git", ".hg", "checkpoints", "worktrees", "recordings", "downloads",
    "manual-tests", "sgtp.json", "history.json", "history_media",
    "config_v3.json", "credentials", "promoted", "promotion",
}


def redirected(info: os.stat_result) -> bool:
    return stat.S_ISLNK(info.st_mode) or bool(getattr(info, "st_file_attributes", 0) & REPARSE)


def check_path(path: Path, root: Path) -> None:
    """Reject redirects even when the final directory itself is ordinary."""
    if not path.is_absolute() or ".." in path.parts or not path.is_relative_to(root):
        raise ValueError(f"Path outside maintenance root {root}: {path}")
    current = root
    if root.resolve() != root:
        raise ValueError(f"Redirected root: {root}")
    for part in ("", *path.relative_to(root).parts):
        current = current / part
        try:
            info = current.lstat()
        except FileNotFoundError:
            break
        if redirected(info):
            raise ValueError(f"Redirected path: {current}")
    if path.resolve() != path:
        raise ValueError(f"Resolved path differs from inventory: {path}")


def stored_bytes(path: str, info: os.stat_result) -> int:
    """Count compressed and sparse files by occupied bytes, not logical length."""
    if os.name != "nt":
        return info.st_blocks * 512
    if not info.st_file_attributes & SPECIAL:
        return info.st_size
    high = ctypes.c_uint32()
    size = ctypes.windll.kernel32.GetCompressedFileSizeW(path, ctypes.byref(high)) & 0xffffffff
    if size == 0xffffffff and ctypes.windll.kernel32.GetLastError():
        raise ctypes.WinError()
    return (high.value << 32) | size


@dataclass(slots=True)
class Entry:
    path: Path
    info: os.stat_result
    children: dict[str, Entry] = field(default_factory=dict)
    stored: int = 0
    logical: int = 0
    newest: float = 0
    # Never count a link as freed while another directory still refers to it.
    links: list[tuple[int, int]] = field(default_factory=list)
    blocked: bool = False

    @property
    def directory(self) -> bool:
        return stat.S_ISDIR(self.info.st_mode)

    def child(self, *parts: str) -> Entry | None:
        item = self
        for part in parts:
            item = item.children.get(part.casefold())
            if item is None:
                return None
        return item

    def dirs(self):
        return (item for item in self.children.values() if item.directory)


class Inventory:
    def __init__(self):
        self.roots: list[Entry] = []
        self.shared: dict[tuple[int, int], tuple[int, int]] = {}
        self.skipped: list[Path] = []

    def add(self, path: Path, boundary: Path) -> Entry | None:
        check_path(path, boundary)
        if not path.exists():
            return None
        if not path.is_dir():
            raise ValueError(f"Expected directory: {path}")
        item = self._scan(path, path.lstat())
        self.roots.append(item)
        return item

    def _scan(self, path: Path, info: os.stat_result) -> Entry:
        item = Entry(path, info, blocked=path.name.casefold() in PROTECTED)
        if not item.directory:
            item.newest = info.st_mtime
            item.logical = info.st_size
            key = (info.st_dev, info.st_ino)
            if info.st_nlink > 1:
                item.links.append(key)
                if key in self.shared:
                    return item
            item.stored = stored_bytes(str(path), info)
            if item.links:
                self.shared[key] = (info.st_nlink, item.stored)
            return item
        try:
            with os.scandir(path) as entries:
                for child in entries:
                    try:
                        # DirEntry.stat may not report file identity or link counts on Windows.
                        child_info = os.lstat(child.path)
                        if redirected(child_info) or not (
                            stat.S_ISDIR(child_info.st_mode) or stat.S_ISREG(child_info.st_mode)
                        ):
                            item.blocked = True
                            self.skipped.append(Path(child.path))
                            continue
                        entry = self._scan(Path(child.path), child_info)
                    except OSError:
                        item.blocked = True
                        self.skipped.append(Path(child.path))
                        continue
                    item.children[child.name.casefold()] = entry
                    item.stored += entry.stored
                    item.logical += entry.logical
                    item.newest = max(item.newest, entry.newest)
                    item.links.extend(entry.links)
                    item.blocked |= entry.blocked
        except OSError:
            item.blocked = True
            self.skipped.append(path)
        if not item.newest:
            item.newest = info.st_mtime
        return item

    @property
    def total(self) -> int:
        return sum(entry.stored for entry in self.roots)

    def debit(self, entry: Entry) -> int:
        """Changes only the projection. Candidates must be disjoint."""
        if not entry.links:
            return entry.stored
        # The first in-scope link carried the charge during inventory.
        single = entry.stored - self._charged_links(entry)
        for key in entry.links:
            count, size = self.shared[key]
            if count == 1:
                single += size
            self.shared[key] = (count - 1, size)
        return single

    def _charged_links(self, entry: Entry) -> int:
        if not entry.directory:
            return entry.stored
        return sum(self._charged_links(child) for child in entry.children.values() if child.links)


def _same(entry: Entry, info: os.stat_result) -> bool:
    return (
        not redirected(info) and os.path.samestat(info, entry.info)
        and stat.S_IFMT(info.st_mode) == stat.S_IFMT(entry.info.st_mode)
        and (entry.directory or
             (info.st_mtime_ns, info.st_size) == (entry.info.st_mtime_ns, entry.info.st_size))
    )


def unchanged(entry: Entry) -> bool:
    """Do not recurse through new links or delete a directory with new contents."""
    info = entry.path.lstat()
    if not _same(entry, info):
        return False
    if not entry.directory:
        return True
    if set(os.listdir(entry.path)) != {child.path.name for child in entry.children.values()}:
        return False
    return all(unchanged(child) for child in entry.children.values())


if os.name == "nt":
    import msvcrt
    from ctypes import wintypes as win

    _kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    _open = _kernel.CreateFileW
    _open.argtypes = (win.LPCWSTR, win.DWORD, win.DWORD, win.LPVOID, win.DWORD, win.DWORD, win.HANDLE)
    _open.restype = win.HANDLE
    _disposition = _kernel.SetFileInformationByHandle
    _disposition.argtypes = (win.HANDLE, ctypes.c_int, win.LPVOID, win.DWORD)
    _disposition.restype = win.BOOL
    _kernel.CloseHandle.argtypes = (win.HANDLE,)


@contextmanager
def _pinned(path: Path, *, delete=False):
    """Hold the checked object against rename. Never follow the final component."""
    if os.name != "nt":
        yield path.lstat(), None
        return
    read_attributes, delete_access = 0x80, 0x10000
    read_share, write_share = 1, 2
    open_existing, backup_semantics, open_reparse = 3, 0x02000000, 0x00200000
    name = str(path)
    if not name.startswith("\\\\?\\"):
        name = "\\\\?\\UNC\\" + name[2:] if name.startswith("\\\\") else "\\\\?\\" + name
    handle = _open(name, read_attributes | (delete_access if delete else 0),
                   read_share if delete else read_share | write_share, None,
                   open_existing, backup_semantics | open_reparse, None)
    if handle == win.HANDLE(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        fd = msvcrt.open_osfhandle(handle, os.O_RDONLY)
    except BaseException:
        _kernel.CloseHandle(handle)
        raise
    try:
        yield os.fstat(fd), handle
    finally:
        os.close(fd)


def _remove_snapshot(entry: Entry):
    # A second tool can publish new files after preflight. Never enumerate a
    # fresh deletion list or unlink a replacement just because it has the same name.
    with _pinned(entry.path, delete=True) as (info, handle):
        if not _same(entry, info):
            raise BlockingIOError(f"Entry changed during cleanup: {entry.path}")
        for child in entry.children.values():
            _remove_snapshot(child)
        if os.name == "nt":
            disposition = win.BYTE(1)
            if not _disposition(handle, 4, ctypes.byref(disposition), ctypes.sizeof(disposition)):
                error = ctypes.get_last_error()
                if error == 145:  # ERROR_DIR_NOT_EMPTY
                    raise BlockingIOError(f"New contents in {entry.path}")
                raise ctypes.WinError(error)
        elif entry.directory:
            entry.path.rmdir()
        else:
            entry.path.unlink()


def remove(entry: Entry, boundary: Path) -> None:
    if entry.blocked or entry.path == boundary:
        raise ValueError(f"Protected entry: {entry.path}")
    check_path(entry.path, boundary)
    with ExitStack() as guards:
        ancestor = boundary
        for part in ("", *entry.path.parent.relative_to(boundary).parts):
            ancestor = ancestor / part
            info, _ = guards.enter_context(_pinned(ancestor))
            if redirected(info) or not stat.S_ISDIR(info.st_mode):
                raise BlockingIOError(f"Changed maintenance path: {ancestor}")
        if not unchanged(entry):
            raise BlockingIOError(f"Changed during maintenance: {entry.path}")
        _remove_snapshot(entry)


class LockBusy(BlockingIOError):
    """Only lock acquisition contention is eligible for a scheduled retry."""


@contextmanager
def exclusive_file(path: Path, *, create: bool = False):
    if path.exists() and (redirected(path.lstat()) or path.stat().st_nlink != 1):
        raise ValueError(f"Not an owned lock file: {path}")
    with path.open("a+b" if create else "r+b") as handle:
        handle.seek(0)
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except (BlockingIOError, PermissionError) as error:
            raise LockBusy(str(path)) from error
        yield  # Closing the descriptor also releases the byte-range lock.


@contextmanager
def cargo_locks(profile: Path, root: Path):
    """Acquire the same profile locks Cargo uses. Never unlink those locks."""
    check_path(profile, root)
    with ExitStack() as stack:
        for name in (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"):
            lock = profile / name
            if lock.exists():
                stack.enter_context(exclusive_file(lock))
        yield
