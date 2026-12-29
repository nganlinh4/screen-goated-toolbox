"""The shared staging index is read as empty only when GitHub confirms absence."""

import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from scripts.dev_cache_paths import unit_test_parent
from types import SimpleNamespace
import unittest
from unittest import mock


SCRIPT = Path(__file__).resolve().parents[1] / "component_release.py"
sys.path.insert(0, str(SCRIPT.parent))
SPEC = importlib.util.spec_from_file_location("component_release", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)
GITHUB = sys.modules["component_release_github"]

REPOSITORY = MODULE.REPOSITORY
RELEASE_ID = 7
TAG_LOOKUP = ("api", f"repos/{REPOSITORY}/releases/tags/{MODULE.STAGING_TAG}")
REPOSITORY_LOOKUP = ("api", f"repos/{REPOSITORY}")
ASSET_LISTING = (
    "api",
    "--paginate",
    "--slurp",
    f"repos/{REPOSITORY}/releases/{RELEASE_ID}/assets?per_page=100",
)
NOT_FOUND = "gh: Not Found (HTTP 404)\n"
RATE_LIMITED = "gh: API rate limit exceeded (HTTP 403)\n"


class FakeGh:
    """Answers `gh` invocations from a table; any unexpected command fails.

    Each listed failure happens once, like a transient outage, so a caller that
    swallowed it would go on to make calls this fake rejects.
    """

    def __init__(self, failures: dict[tuple[str, ...], str] | None = None, index=None):
        self.failures = dict(failures or {})
        self.index = index
        self.calls: list[tuple[str, ...]] = []

    def __call__(self, args, stdout=None):
        self.assert_gh(args)
        command = tuple(args[1:])
        self.calls.append(command)
        if command in self.failures:
            stderr = self.failures.pop(command)
            raise subprocess.CalledProcessError(1, args, output="", stderr=stderr)
        if command == TAG_LOOKUP:
            return self.ok(args, {"id": RELEASE_ID})
        if command == REPOSITORY_LOOKUP:
            return self.ok(args, {"full_name": REPOSITORY})
        if command == ASSET_LISTING:
            assets = [{"id": 1, "name": "other.bin"}]
            if self.index is not None:
                assets.append({"id": 2, "name": MODULE.INDEX_ASSET})
            return self.ok(args, [assets])
        if command[:2] == ("release", "download") and self.index is not None:
            directory = Path(command[command.index("--dir") + 1])
            (directory / MODULE.INDEX_ASSET).write_text(json.dumps(self.index), encoding="utf-8")
            return self.ok(args, None)
        raise AssertionError(f"unexpected gh call: {command}")

    def assert_gh(self, args):
        if not args or args[0] != "gh":
            raise AssertionError(f"only gh may be faked: {args}")

    @staticmethod
    def ok(args, value):
        return subprocess.CompletedProcess(args, 0, stdout=json.dumps(value), stderr="")

    def mutations(self) -> list[tuple[str, ...]]:
        return [
            call for call in self.calls
            if call[:2] == ("release", "upload") or "DELETE" in call
        ]


def staged_index() -> dict[str, object]:
    index = MODULE.empty_index(REPOSITORY)
    for name in ("first", "second"):
        index["contracts"][f"component-delivery/{name}.json"] = {
            "manifest": {},
            "assets": [{"owner": name, "asset": f"{name}.bin"}],
        }
    return index


class ExistingReleaseAssetsTests(unittest.TestCase):
    def assets(self, fake: FakeGh):
        with mock.patch.object(GITHUB, "run", side_effect=fake):
            return GITHUB.existing_release_assets(REPOSITORY, MODULE.STAGING_TAG)

    def test_present_release_lists_assets(self):
        self.assertEqual({"other.bin"}, set(self.assets(FakeGh())))

    def test_missing_tag_in_a_readable_repository_is_confirmed_absence(self):
        fake = FakeGh({TAG_LOOKUP: NOT_FOUND})
        self.assertIsNone(self.assets(fake))
        self.assertEqual([TAG_LOOKUP, REPOSITORY_LOOKUP], fake.calls)

    def test_unreadable_repository_is_not_an_empty_release(self):
        fake = FakeGh({TAG_LOOKUP: NOT_FOUND, REPOSITORY_LOOKUP: NOT_FOUND})
        with self.assertRaises(subprocess.CalledProcessError):
            self.assets(fake)

    def test_every_other_failure_propagates(self):
        for command, stderr in (
            (TAG_LOOKUP, RATE_LIMITED),
            (TAG_LOOKUP, "error connecting to api.github.com\n"),
            (ASSET_LISTING, NOT_FOUND),
            (ASSET_LISTING, "gh: Server Error (HTTP 502)\n"),
        ):
            with self.subTest(command=command[-1], stderr=stderr):
                with self.assertRaises(subprocess.CalledProcessError):
                    self.assets(FakeGh({command: stderr}))


class StagingIndexTests(unittest.TestCase):
    def test_load_reads_the_remote_index_or_a_confirmed_empty_one(self):
        index = staged_index()
        for case, fake, expected in (
            ("index present", FakeGh(index=index), index),
            ("index asset missing", FakeGh(), MODULE.empty_index(REPOSITORY)),
            ("release missing", FakeGh({TAG_LOOKUP: NOT_FOUND}), MODULE.empty_index(REPOSITORY)),
        ):
            with self.subTest(case):
                with mock.patch.object(GITHUB, "run", side_effect=fake):
                    self.assertEqual(expected, MODULE.load_staging_index(REPOSITORY))

    def test_stage_stops_before_rewriting_the_index_after_a_failed_lookup(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            root = Path(directory)
            args = worker_stage_args(root)
            fake = FakeGh({TAG_LOOKUP: RATE_LIMITED}, index=staged_index())
            with (
                mock.patch.object(GITHUB, "run", side_effect=fake),
                mock.patch.object(MODULE, "ensure_staging_release"),
            ):
                with self.assertRaises(subprocess.CalledProcessError):
                    MODULE.stage(args)

            self.assertEqual([], fake.mutations())
            self.assertFalse((root / "cache" / "staging").exists())

    def test_discard_keeps_local_contract_after_a_failed_lookup(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            args, contract = discard_args(Path(directory))
            fake = FakeGh({ASSET_LISTING: "gh: Server Error (HTTP 502)\n"}, index=staged_index())
            with mock.patch.object(GITHUB, "run", side_effect=fake):
                with self.assertRaises(subprocess.CalledProcessError):
                    MODULE.discard(args)

            self.assertTrue(contract.exists())
            self.assertEqual([], fake.mutations())

    def test_discard_removes_local_contract_when_the_release_is_confirmed_missing(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as directory:
            args, contract = discard_args(Path(directory))
            fake = FakeGh({TAG_LOOKUP: NOT_FOUND})
            with mock.patch.object(GITHUB, "run", side_effect=fake):
                self.assertEqual(0, MODULE.discard(args))

            self.assertFalse(contract.exists())
            self.assertEqual([], fake.mutations())


def worker_stage_args(root: Path) -> SimpleNamespace:
    payload = b"candidate"
    digest = hashlib.sha256(payload).hexdigest()
    name = f"worker-{digest[:16]}.bin"
    (root / name).write_bytes(payload)
    record = {"id": "worker", "asset": name, "sizeBytes": len(payload), "sha256": digest}
    tracked = root / "tracked.json"
    package = root / "package.json"
    tracked.write_text(
        json.dumps({"component": {**record, "asset": "old-0000000000000000.bin", "sha256": "0" * 64}}),
        encoding="utf-8",
    )
    package.write_text(
        json.dumps({"component": {**record, "assetPath": str(root / name)}}),
        encoding="utf-8",
    )
    return SimpleNamespace(
        repository=REPOSITORY,
        package_manifest=str(package),
        tracked_manifest=str(tracked),
        contract_relative="component-delivery/worker.json",
        select=["worker"],
        repo_root=str(root),
        asset_root=str(root),
        cache_root=str(root / "cache"),
    )


def discard_args(root: Path) -> tuple[SimpleNamespace, Path]:
    relative = "component-delivery/worker.json"
    contract = root / "staging" / "contracts" / relative
    contract.parent.mkdir(parents=True)
    contract.write_text("{}", encoding="utf-8")
    args = SimpleNamespace(repository=REPOSITORY, contract_relative=relative, cache_root=str(root))
    return args, contract


if __name__ == "__main__":
    unittest.main()
