"""Exercise retention with isolated roots and deterministic storage pressure."""

import contextlib
import io
import json
import os
from pathlib import Path, PureWindowsPath
import shutil
import subprocess
import tempfile
import time
import unittest
from unittest import mock

from scripts.cache_maintenance import maintenance, storage
from scripts.dev_cache_paths import unit_test_parent
from scripts.cache_maintenance.policy import Activity, Limits, Policy
from scripts.cache_maintenance.storage import DAY, GIB, Inventory, exclusive_file, remove


REPO = Path(__file__).resolve().parents[2]


class MaintenanceTests(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory(dir=unit_test_parent())
        self.addCleanup(sandbox.cleanup)
        self.base = Path(sandbox.name)
        self.repo = self.base / "repo"
        self.cache = self.base / "cache"
        self.profile = self.cache / "cargo" / "dev" / "debug"
        self.now = time.time()

    def file(self, path, age=0, size=4096):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"a" * size)
        timestamp = self.now - age * DAY
        os.utime(path, (timestamp, timestamp))
        return path

    def run_policy(self, *, active=Activity(), goal=None, apply=True, protect="dev",
                   checkout=None):
        data, managed, _ = maintenance.inspect(self.cache, None)
        policy = Policy(Limits(), active, protect, self.now)
        if managed:
            policy.managed(managed)
        if checkout:
            policy.profile(data.add(checkout, self.repo), "checkout")
        with contextlib.redirect_stdout(io.StringIO()) as output:
            projected, deferred = maintenance.execute(
                policy, data, self.cache, self.repo, data.total if goal is None else goal, apply,
            )
        return projected, deferred, output.getvalue()

    def test_storage_pressure_and_reserve_have_separate_triggers(self):
        limits = Limits()
        self.assertEqual(limits.goal(40 * GIB, 20 * GIB), 40 * GIB)
        self.assertEqual(limits.goal(41 * GIB, 100 * GIB), 30 * GIB)
        self.assertEqual(limits.goal(15 * GIB, 19 * GIB), 14 * GIB)
        self.assertEqual(limits.goal(32 * GIB, 4 * GIB), 16 * GIB)
        self.assertEqual(limits.goal(5 * GIB, 1 * GIB), 0)

    def test_projection_stops_at_target_and_agrees_with_actual_removal(self):
        paths = [self.file(self.profile / "incremental" / f"crate-{i:013d}" / "state", age=i)
                 for i in range(4)]
        target = 3 * 4096
        projected, _, output = self.run_policy(goal=target, apply=False)
        self.assertTrue(all(path.exists() for path in paths))
        self.assertIn("superseded incremental", output)
        self.assertEqual(projected, target)
        actual, _, _ = self.run_policy(goal=target)
        self.assertEqual(actual, projected)
        self.assertEqual([p.exists() for p in paths], [True, True, True, False])

    def test_checkout_and_native_build_only_evict_known_compiler_folders(self):
        for profile in (self.repo / "target" / "debug",
                        self.repo / "native" / "pkg" / "target" / "debug",
                        self.repo / "target" / "x86_64-pc-windows-msvc" / "release"):
            self.file(profile / ".cargo-lock", size=0)
            source = self.file(profile / "incremental" / "crate" / "state")
            deps = self.file(profile / "deps" / "library.rlib")
            preserved = [self.file(profile / name) for name in (
                "app.exe", "published.apk", "report.json", "other/data",
            )]
            self.run_policy(goal=0, checkout=profile)
            self.assertFalse(source.exists() or deps.exists())
            self.assertTrue(all(p.exists() for p in preserved))
            self.assertTrue((profile / ".cargo-lock").exists())
        unowned = self.repo / "target" / "x86_64-pc-windows-msvc" / "debug"
        unknown = self.file(unowned / "deps" / "unrelated")
        self.run_policy(goal=0, checkout=unowned)
        self.assertTrue(unknown.exists())

    def test_hardlinks_only_release_bytes_once_and_only_after_last_link(self):
        first = self.file(self.profile / "incremental" / "pkg-0000000000000" / "part")
        second = self.profile / "incremental" / "pkg-0000000000001" / "part"
        second.parent.mkdir()
        os.link(first, second)
        data, _, _ = maintenance.inspect(self.cache, None)
        self.assertEqual(data.total, first.stat().st_size)
        self.assertEqual(self.run_policy(goal=0, apply=False)[0], 0)
        outside = self.base / "kept"
        os.link(second, outside)
        self.assertEqual(self.run_policy(goal=0)[0], 4096)
        self.assertEqual(outside.read_bytes(), b"a" * 4096)

    def test_in_use_profile_and_running_app_do_not_block_unrelated_work(self):
        profile = self.repo / "target" / "debug"
        self.file(profile / ".cargo-lock", size=0)
        exe = self.file(profile / "app.exe")
        deps = self.file(profile / "deps" / "lib.dll")
        obsolete = self.file(profile / "incremental" / "old" / "part")
        state = self.file(self.cache / "runtime" / "test" / "local-app-data" / "x", 30)
        log = self.file(self.cache / "logs" / "expired.log", 30)
        active = Activity(runtime=True, commands=exe.as_posix().casefold())
        self.run_policy(goal=0, active=active, checkout=profile)
        self.assertTrue(exe.exists() and deps.exists() and state.exists())
        self.assertFalse(obsolete.exists() or log.exists())

    @staticmethod
    def launched_app():
        return [
            dict(ProcessId=1, ParentProcessId=0, Created=10, Name="cargo.exe",
                 ExecutablePath=None, CommandLine='cargo +stable run --release'),
            dict(ProcessId=2, ParentProcessId=1, Created=20, Name="cargo.exe",
                 ExecutablePath=None, CommandLine='"C:/Rust tools/cargo.exe" run --release'),
            dict(ProcessId=3, ParentProcessId=2, Created=30, Name="screen-goated-toolbox.exe",
                 ExecutablePath="C:/build/cargo/dev/release/screen-goated-toolbox.exe",
                 CommandLine=None),
        ]

    @staticmethod
    def process_activity(processes):
        snapshot = subprocess.CompletedProcess([], 0, stdout=json.dumps(processes).encode())
        with mock.patch.object(subprocess, "run", return_value=snapshot):
            return maintenance.activity()

    def test_launched_desktop_keeps_its_lane_without_blocking_other_compiler_cleanup(self):
        processes = self.launched_app()
        for snapshot in (processes, processes[1:]):
            active = self.process_activity(snapshot)
            self.assertFalse(active.cargo)
            self.assertTrue(active.runtime)
            self.assertTrue(active.uses(PureWindowsPath("C:/build/cargo/dev")))
        old = self.file(self.cache / "cargo/package/debug/deps/build.rcgu.o", 4)
        state = self.file(self.cache / "runtime/test/local-app-data/profile", 30)
        self.run_policy(active=active)
        self.assertFalse(old.exists())
        self.assertTrue(state.exists())

    def test_compilers_and_other_launchers_still_defer_cargo_maintenance(self):
        for name in ("cargo", "cargo-sweep", "rustc", "clippy-driver"):
            with self.subTest(process=name):
                processes = self.launched_app()
                processes.append(dict(ProcessId=4, ParentProcessId=0, Created=25,
                                      Name=name + ".exe", CommandLine=None, ExecutablePath=None))
                self.assertTrue(self.process_activity(processes).cargo)
        self.assertTrue(self.process_activity(self.launched_app()[:2]).cargo)

    def test_unverified_process_lineage_cannot_exempt_a_builder(self):
        for index, fields in (
            (0, dict(CommandLine="cargo test -- run")),
            (1, dict(CommandLine=None)),
            (1, dict(CommandLine="cargo build --bin run")),
            (1, dict(Created=40)),
            (2, dict(Created=None)),
            (2, dict(ExecutablePath=None)),
            (2, dict(ExecutablePath="C:/build/cargo/dev/release/build/other.exe")),
            (2, dict(ParentProcessId=99)),
        ):
            with self.subTest(index=index, fields=fields):
                processes = self.launched_app()
                processes[index].update(fields)
                self.assertTrue(self.process_activity(processes).cargo)
        processes = self.launched_app()
        processes.append(dict(ProcessId=4, ParentProcessId=2, Created=22,
                              Name="build-script.exe", ExecutablePath=None, CommandLine=None))
        self.assertTrue(self.process_activity(processes).cargo)

    def test_busy_compiler_and_profile_lock_defer_removal_until_idle(self):
        profile = self.repo / "target" / "debug"
        lock = self.file(profile / ".cargo-build-lock", size=0)
        self.file(profile / ".cargo-lock", size=0)
        obj = self.file(profile / "deps" / "output")
        log = self.file(self.cache / "evidence" / "old-run" / "a.log", 30)
        self.run_policy(active=Activity(cargo=True), goal=0, checkout=profile)
        self.assertTrue(obj.exists())
        self.assertFalse(log.exists())
        with exclusive_file(lock):
            _, deferred, _ = self.run_policy(goal=0, checkout=profile)
            self.assertTrue(deferred and obj.exists())
        self.run_policy(goal=0, checkout=profile)
        self.assertFalse(obj.exists())

    def test_worktrees_checkpoints_history_and_unknown_state_are_preserved(self):
        saved = [self.file(self.cache / path, 90) for path in (
            "evidence/run/.git", "evidence/run/keep", "evidence/logs/checkpoints/data",
            "runtime/dev/local-app-data/history.json", "runtime/dev/temp/item",
            "runtime/standalone/unknown", "runtime/staging/local-app-data/root",
            "performance/verification/app.exe", "packages/release/saved/app.exe",
            "packages/promoted/contract.json", "promotion/index.json", "unknown/old",
            "staging/contracts/delivery.json", "manual-tests/input.wav",
            "packages/jobs/component/saved/recordings/clip", "credentials/key",
        )]
        old = self.file(self.cache / "packages/jobs/component/old/archive.zip", 20)
        new = self.file(self.cache / "packages/jobs/component/new/archive.zip", 1)
        self.run_policy(goal=0)
        self.assertTrue(all(path.exists() for path in saved))
        self.assertFalse(old.exists())
        self.assertTrue(new.exists())

    def test_windows_case_and_log_suffix_do_not_widen_deletion_scope(self):
        retained = [self.file(self.cache / name, 30) for name in (
            "runtime/Staging/local-app-data/contract.json",
            "runtime-state/STAGING/local-app-data/manifest.json",
            "evidence/Validation/report.json",
            "evidence/DEV-RUN-LOGS/report.json",
            "logs/archive.log/note.txt",
            "logs/Validation/archive.log/note.txt",
            "Packages/Staging/manifest.packages.json",
        )]
        expired = [self.file(self.cache / name, 30) for name in (
            "logs/Validation/expired.LOG",
            "evidence/DEV-RUN-LOGS/expired.log",
            "evidence/Validation/expired.Log",
            "logs/expired.LOG",
            "expired.LoG",
        )]
        recent = self.file(self.cache / "logs/Validation/recent.LOG", 1)
        self.run_policy(goal=0)
        self.assertEqual([], [str(path.relative_to(self.cache)) for path in retained if not path.exists()])
        self.assertTrue(recent.exists())
        self.assertFalse(any(path.exists() for path in expired))

    def test_changed_or_redirected_entry_is_not_removed(self):
        target = self.file(self.cache / "evidence/bucket/evidence", 30)
        data = Inventory()
        before = data.add(target.parent, self.cache)
        self.file(target.parent / "new", 0)
        with self.assertRaises(BlockingIOError):
            remove(before, self.cache)
        outside = self.file(self.base / "outside" / "kept", 30)
        redirect = target.parent / "redirect"
        if os.name == "nt":
            subprocess.run(
                ["powershell.exe", "-NoProfile", "-Command",
                 "New-Item -ItemType Junction -Path $env:LINK -Target $env:SOURCE | Out-Null"],
                env={**os.environ, "LINK": str(redirect), "SOURCE": str(outside.parent)},
                check=True,
            )
        else:
            redirect.symlink_to(outside.parent, target_is_directory=True)
        self.assertTrue(redirect.exists())
        try:
            self.assertTrue(data.add(target.parent, self.cache).blocked)
            with self.assertRaises(ValueError):
                data.add(redirect, self.cache)
            self.run_policy(goal=0)
            self.assertTrue(outside.exists() and target.exists())
        finally:
            if os.name == "nt":
                redirect.rmdir()
            else:
                redirect.unlink()

    def test_files_published_after_preflight_never_enter_the_deletion_list(self):
        for replace in (True, False):
            with self.subTest(replace=replace):
                old = self.file(self.cache / f"evidence/race-{replace}/old", 30)
                fresh = old if replace else old.with_name("new")
                candidate = Inventory().add(old.parent, self.cache)
                preflight = storage.unchanged

                def publish_after_check(entry):
                    ok = preflight(entry)
                    if entry is candidate:
                        if replace:
                            old.rename(self.base / "retained")
                        fresh.write_bytes(b"new")
                    return ok

                with mock.patch.object(storage, "unchanged", side_effect=publish_after_check):
                    with self.assertRaises(OSError):
                        remove(candidate, self.cache)
                self.assertEqual(fresh.read_bytes(), b"new")

    @mock.patch.object(shutil, "which", return_value="cargo-sweep")
    @mock.patch.object(maintenance, "activity", return_value=Activity())
    def test_sweep_rechecks_new_builds_and_profile_locks(self, activity, _which):
        lock = self.file(self.profile / ".cargo-lock", size=0)
        self.file(self.profile / "deps" / "file")
        lane = Inventory().add(self.profile.parent, self.cache)
        with mock.patch.object(subprocess, "run") as run:
            with exclusive_file(lock):
                self.assertTrue(maintenance.sweep([lane], self.cache, self.repo, 7, True))
            activity.return_value = Activity(cargo=True)
            self.assertTrue(maintenance.sweep([lane], self.cache, self.repo, 7, True))
            run.assert_not_called()

    @mock.patch.object(maintenance, "activity", return_value=Activity())
    def test_cargo_sweep_failure_is_reported(self, _activity):
        self.file(self.profile / ".cargo-lock")
        data = Inventory()
        lane = data.add(self.profile.parent, self.cache)
        with mock.patch.object(shutil, "which", return_value="cargo-sweep"), \
                mock.patch.object(subprocess, "run", return_value=mock.Mock(returncode=11)):
            with self.assertRaisesRegex(RuntimeError, "exit 11"):
                maintenance.sweep([lane], self.cache, self.repo, 7, True)

    def test_invalid_root_and_local_config_collision_are_rejected(self):
        with mock.patch.dict(os.environ, LOCALAPPDATA=str(self.base)):
            development = self.base / "SGT-Development"
            for root in [self.repo, self.repo / "cache", development, development / "checkpoints",
                         self.base / "screen-goated-toolbox"]:
                with self.assertRaises(ValueError):
                    maintenance.cache_location(REPO, root)
        config = self.file(self.repo / ".cargo" / maintenance.LOCAL_CONFIG)
        with self.assertRaises(ValueError):
            maintenance.configure(self.repo, self.cache)
        self.assertEqual(config.read_bytes(), b"a" * 4096)

    def test_temp_scope_matches_the_fixture_creator_without_granting_checkout_cleanup(self):
        scope = self.base / "screen-goated-toolbox"
        scope.mkdir()
        for temp in (self.base, scope):
            with self.subTest(temp=temp), mock.patch.dict(os.environ, TEMP=str(temp)), \
                    mock.patch.object(tempfile, "gettempdir", return_value=str(temp)):
                unit = unit_test_parent()
                self.assertEqual(scope / "unit-tests", unit)
                checkout = unit / "checkout"
                self.assertFalse(maintenance.cache_location(checkout, unit / "cache"))
                for repo, cache in ((REPO, unit / "cache"), (checkout, scope / "cache"), (checkout, unit)):
                    with self.assertRaises(ValueError):
                        maintenance.cache_location(repo, cache)

    @unittest.skipUnless(os.name == "nt", "Windows Task Scheduler wrapper")
    def test_task_retries_contention_and_propagates_errors(self):
        wrapper = self.repo / "tools" / "weekly-cargo-sweep.ps1"
        wrapper.parent.mkdir(parents=True)
        shutil.copyfile(REPO / "tools" / wrapper.name, wrapper)
        script = self.repo / "scripts" / "clean-dev-cache.ps1"
        script.parent.mkdir()
        args = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                "-File", str(wrapper), "-RetrySeconds", "1", "-MaxRetries", "1"]
        for code in (0, 9, 75):
            script.write_text(f"Write-Output 'invocation'\nexit {code}\n", encoding="ascii")
            result = subprocess.run(args, capture_output=True, text=True, timeout=12,
                                    env={**os.environ, "LOCALAPPDATA": str(self.base)})
            self.assertEqual(result.returncode, code, result.stderr)
            self.assertEqual(result.stdout.count("invocation"), 2 if code == 75 else 1)
        self.assertTrue((self.base / "SGT-Development/cache/logs/weekly-clean.log").exists())


if __name__ == "__main__":
    unittest.main()
