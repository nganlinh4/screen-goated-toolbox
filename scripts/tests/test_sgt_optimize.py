"""Behavioral checks for the repository performance skill. No live app or device."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile
from datetime import datetime, timezone, timedelta
from types import SimpleNamespace
from unittest.mock import patch

from scripts.dev_cache_paths import unit_test_parent

TOOLS = Path(__file__).resolve().parents[2] / ".agents/skills/sgt-optimize/scripts"


def load(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / (name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


with patch.object(sys, "path", [str(TOOLS), *sys.path]), patch.dict(sys.modules):
    inventory = load("inventory")
    review = inventory.maintenance
    runs = sys.modules["sgt_runs"]
    sizes = sys.modules["artifact_size"]
    compare = load("compare-runs")
    metrics = load("collect-metrics")
    report = load("generate-report")
    settings = load("settings-cycle")


class OptimizationTests(unittest.TestCase):
    def test_size_tracks_one_byte_growth_and_rejects_mismatched_builds(self):
        run = dict(flow="windows", machine="pc", profile="windows-compact/x64-rust", kind="windows-compact",
                   artifactBytes=90, parts={".text": 60, ".data": 10})
        contract = dict(windows=dict(maxShippingBinaryBytes=91))
        candidate = dict(run, artifactBytes=91, parts={".text": 61, ".rdata": 10})
        result = sizes.compare(run, candidate, contract)
        self.assertEqual(("larger", 1), (result[0]["status"], result[0]["delta"]))
        note, over = compare.size_signal(run, candidate, contract)
        self.assertIn("Artifact +1 B", note)
        self.assertIn(".rdata +10 B", note)
        self.assertFalse(over)
        self.assertEqual((None, False), compare.size_signal({}, candidate, contract))
        with self.assertRaisesRegex(ValueError, "kind"):
            compare.size_signal(run, dict(candidate, kind="bundle"), contract)
        self.assertEqual({".data": -10, ".rdata": 10, ".text": 1}, {r["metric"]: r["delta"] for r in result[1:]})
        self.assertEqual("over budget", sizes.compare(run, dict(candidate, artifactBytes=92), contract)[0]["status"])
        for key in ("machine", "profile", "flow", "kind"):
            with self.assertRaisesRegex(ValueError, key):
                sizes.compare(run, {**candidate, key: "different"}, contract)

    def test_size_comparison_can_be_replayed_without_replacing_existing_evidence(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            root = Path(temp).resolve()
            base, after, other = (root / name for name in ("base", "after", "other"))
            for folder, size in ((base, 120), (after, 90), (other, 90)):
                folder.mkdir()
                runs.write_new(folder / "run.json", dict(schema=1, run=folder.name, flow="recorder",
                               machine="pc", profile="worker", kind="artifact", artifactBytes=size, parts={}))
            output = after / "size.json"
            with patch.object(compare, "run_dir", side_effect=Path), contextlib.redirect_stdout(io.StringIO()), \
                    patch.object(sys, "argv", ["compare-runs.py", str(base), str(after), "--size"]):
                compare.main()
                original = output.read_bytes()
                os.utime(output, (1_700_000_000, 1_700_000_000))
                compare.main()
                sys.argv[1] = str(other)
                with self.assertRaisesRegex(SystemExit, "different"):
                    compare.main()
                self.assertEqual(output.stat().st_mtime, 1_700_000_000)
                self.assertEqual(output.read_bytes(), original)

    def test_pe_reports_raw_aligned_code_and_rejects_truncation(self):
        data = bytearray(1024)
        struct.pack_into("<2s58xI", data, 0, b"MZ", 128)
        struct.pack_into("<4sHH12xH", data, 128, b"PE\0\0", 0x8664, 1, 240)
        struct.pack_into("<8sI4xII", data, 128 + 24 + 240, b".text", 111, 512, 512)
        self.assertEqual({".text": 512}, sizes.pe_sections(io.BytesIO(data), len(data)))
        with self.assertRaises(ValueError):
            sizes.pe_sections(io.BytesIO(data[:-1]), len(data) - 1)
        with self.assertRaises(ValueError):
            sizes.identify("unused", "windows-compact", "debug")

    def test_archive_shrink_cannot_hide_expanded_dex_growth(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            path = Path(temp) / "app.apk"
            profile = "android-full/arm64-release"

            def measure(method, length):
                with zipfile.ZipFile(path, "w", compression=method) as archive:
                    archive.writestr("AndroidManifest.xml", "m")
                    archive.writestr("classes.dex", b"a" * length)
                    archive.writestr("classes2.dex", b"b" * 10)
                    archive.writestr("assets/dexopt/baseline.prof", b"p" * 2)
                return dict(flow="android", machine="pc", profile=profile,
                            **sizes.identify(path, "android-full", profile))

            a, b = measure(zipfile.ZIP_STORED, 100), measure(zipfile.ZIP_DEFLATED, 200)
            limits = dict(maxShippingArtifactBytes=2048, maxDexBytes=209, maxPrimaryDexBytes=200,
                          maxEmbeddedProfileBytes=2)
            rows = sizes.compare(a, b, dict(android=limits))
            self.assertEqual("smaller", rows[0]["status"])
            self.assertEqual(["Expanded DEX"], [r["metric"] for r in rows if r["status"] == "over budget"])
            parts = sizes.identify(path, "bundle", "archive")["parts"]
            self.assertEqual(213, parts["Expanded entries"])
            self.assertEqual(path.stat().st_size, parts["Compressed entries"] + parts["ZIP overhead"])
            self.assertEqual(110, a["parts"]["Compressed DEX"])
            self.assertEqual(2, a["parts"]["Compressed assets"])
            self.assertLess(b["parts"]["Compressed DEX"], 110)
            required = sizes.limits_for(a["kind"], dict(android=limits))
            old = dict(a, parts={k: v for k, v in a["parts"].items() if k in required})
            legacy = sizes.compare(old, b, dict(android=limits))
            self.assertNotIn("Compressed DEX", [row["metric"] for row in legacy])
            folder = Path(temp)
            b.update(schema=1, started="today", run=folder.name, revision="rev", source="v1")
            runs.write_new(folder / "run.json", b)
            runs.write_new(folder / "size.json", dict(baseline=a, candidate=b, comparisons=rows))
            page = report.render(folder, [])
            self.assertIn("over budget", page)
            self.assertIn("Expanded DEX", page)
            with patch.object(inventory, "fingerprint", return_value="v1"), \
                    patch.object(inventory, "read", return_value=dict(android=limits)):
                with self.assertRaisesRegex(ValueError, "over budget"):
                    inventory.finish(folder, path, ["size=pass"], "size.json", "measured", "apk", "clean", 1)

    def test_faster_timing_cannot_hide_an_over_budget_part(self):
        def timed(size, dex, latency):
            series = dict(case="cold", metric="startup", unit="ms", better="lower",
                          correctness="ready", values=[latency] * 10)
            return dict(flow="android", machine="pc", profile="android-full/local", kind="android-full",
                        artifactBytes=size, parts={"Expanded DEX": dex, "Primary DEX": 99, "Embedded profiles": 3},
                        samples=dict(protocol="1", environment="local", pairing="a", series=[series]))

        base = timed(500, 200, 30)
        candidate = timed(450, 210, 15)
        contract = dict(android=dict(maxShippingArtifactBytes=500, maxDexBytes=209, maxPrimaryDexBytes=100,
                                     maxEmbeddedProfileBytes=5))
        with patch.object(compare, "run_dir", side_effect=Path), patch.object(compare, "read", return_value=contract), \
                patch.object(compare, "load", side_effect=[base, candidate]), patch.object(compare, "write_new") as save, \
                patch.object(sys, "argv", ["compare-runs.py", "base", "candidate"]), contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit) as failure:
                compare.main()
            self.assertEqual(2, failure.exception.code)
            data = save.call_args.args[1]
            self.assertEqual("improved", data["comparisons"][0]["verdict"])
            self.assertIn("Over budget for Expanded DEX", data["sizeNote"])
        with self.assertRaisesRegex(ValueError, "Missing size"):
            compare.size_signal(base, dict(candidate, parts={}), contract)

    def test_settings_request_retries_a_busy_reader_without_changing_the_action(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            probe = Path(temp)
            settings.send_request(probe, "maximize", 1)
            replace = Path.replace
            attempts = []

            def busy(payload, destination):
                attempts.append(runs.read(payload))
                if len(attempts) == 1:
                    raise PermissionError()
                return replace(payload, destination)

            with patch.object(Path, "replace", busy):
                settings.send_request(probe, "restore", 2)
            request = dict(action="restore", id=2)
            self.assertEqual([request, request], attempts)
            self.assertEqual(request, runs.read(probe / "request.json"))

    def test_window_cycle_requires_isolated_build_and_matching_visible_frame(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            artifact = Path(temp) / "fixture.bin"
            artifact.write_bytes(b"SGT_RUNTIME_STATE_ROOT")
            identity = {"sha256": runs.digest(artifact)}
            with self.assertRaisesRegex(ValueError, "isolated"):
                settings.check_build(identity, artifact)
            artifact.write_bytes(artifact.read_bytes() + b" SGT_WINDOW_GEOMETRY_ACCEPTANCE")
            with self.assertRaisesRegex(ValueError, "registered"):
                settings.check_build(identity, artifact)
            settings.check_build({"sha256": runs.digest(artifact)}, artifact)
        state = dict(processId=9, visible=True, maximized=False, minimized=False, clientPixels=[0, 0, 920, 700])
        settings.check_frame(state, 9, False)
        for changes in (dict(processId=10), dict(visible=False), dict(minimized=True),
                        dict(maximized=True), dict(clientPixels=[0, 0, 0, 700])):
            with self.assertRaises(ValueError):
                settings.check_frame({**state, **changes}, 9, False)

    def test_repeatability_and_direction(self):
        base = [100] * 10
        lower = [80] * 9 + [120]
        self.assertEqual("improved", compare.summarize(base, lower, False, 0.05)["verdict"])
        self.assertEqual("regressed", compare.summarize(base, lower, True, 0.05)["verdict"])
        for uncertain in ([90, 110] * 5, [99] * 10, [100] * 10):
            result = compare.summarize(base, uncertain, False, 0.05)
            self.assertEqual("inconclusive", result["verdict"])
        self.assertIsNone(compare.summarize([0] * 8, [2] * 8, False, 0.05)["changePct"])
        fine = compare.summarize([2] * 8, [1] * 8, False, 0.05, resolution=1)
        self.assertEqual("inconclusive", fine["verdict"])

    def test_measurement_rejects_mismatch_and_invalid_samples(self):
        def run(values, identity="same", pairing="a"):
            series = dict(case="cold", metric="startup", unit="ms", better="lower",
                          correctness=identity, values=values)
            return dict(flow="startup", machine="pc", profile="compact", samples=dict(
                protocol="1", environment="local", pairing=pairing, series=[series]))
        base = run([40] * 8)
        for other in (run([20] * 7), run([10] * 8, "wrong"), run([10] * 8, pairing="b"),
                      run([float("nan")] * 8), run([-1] * 8)):
            with self.assertRaises(ValueError):
                compare.compare(base, other)
        self.assertEqual("improved", compare.compare(base, run([20] * 8))[0]["verdict"])
        base["samples"]["series"][0]["pairHostCpuPct"] = [100] * 8
        self.assertIn("busy host", compare.compare(base, run([20] * 8))[0]["verdict"])

    def test_lifetime_peaks_are_separate_from_sampled_tree_totals(self):
        def process(pid, current, high):
            return SimpleNamespace(
                pid=pid, oneshot=contextlib.nullcontext, create_time=lambda: 7,
                cpu_times=lambda: SimpleNamespace(user=1, system=0),
                memory_info=lambda: SimpleNamespace(rss=current, private=current,
                                                    peak_pagefile=high, peak_wset=high + 50),
                io_counters=lambda: SimpleNamespace(read_bytes=0, write_bytes=0),
                num_threads=lambda: 2, num_handles=lambda: 8, is_running=lambda: True)

        root = process(1, 240, 2000)
        root.children = lambda recursive: [process(2, 160, 6000)]
        row, _ = metrics.sample(None, root, {})
        self.assertEqual((400, 2000, 2050), (row["private"], row["rootPeakCommit"], row["rootPeakWorkingSet"]))
        page = report.resources({"rows": [row], "peaks": {"private": row["private"]}})
        self.assertIn("Sampled peak", page)
        self.assertIn("2,000 bytes", page)
        self.assertIn("2,050 bytes", page)
        self.assertNotIn("6,000", page)
        legacy = report.resources({"rows": [{"private": 100}], "peaks": {"private": 100}})
        self.assertNotIn("peak commit", legacy)

    def test_sampling_cost_and_cpu_pressure_are_visible(self):
        sample = dict(observerMs=2, hostCpuPct=15, skipped=0)
        self.assertFalse(metrics.quality([sample] * 4, 0.25))
        for issue in (dict(observerMs=300), dict(hostCpuPct=99), dict(skipped=1)):
            self.assertTrue(metrics.quality([{**sample, **issue}] * 4, 0.25))

    def test_shared_capture_and_meter_sources_invalidate_both_speech_flows(self):
        for flow in ("voice", "live"):
            paths = inventory.sources(flow)
            self.assertIn("src/api/audio", paths)
            self.assertIn("src/api/gemini_transcribe*", paths)
        self.assertIn("src/api/realtime_audio/capture*", inventory.sources("voice"))

    def test_startup_tracks_native_handoff(self):
        for source in ("src/runtime_support*", "src/verbatim_path.rs", "src/system_command.rs"):
            self.assertIn(source, inventory.sources("startup"))

    def test_dependency_upgrades_invalidate_only_affected_measurements(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder, \
                patch.dict(os.environ, env, clear=True), patch.object(runs, "ROOT", Path(folder)):
            runs.git("init", "--quiet")
            (runs.ROOT / "Cargo.lock").write_text("unchanged", encoding="utf-8")

            def change(name, affected, unaffected=()):
                def identity(flow):
                    return runs.fingerprint(inventory.sources(flow))

                before = {flow: identity(flow) for flow in (*affected, *unaffected)}
                path = runs.ROOT / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("upgraded", encoding="utf-8")
                for flow in before:
                    with self.subTest(name=name, flow=flow):
                        self.assertEqual(flow in affected, before[flow] != identity(flow))

            change("rust-toolchain.toml", ("windows", "android", "idle"))
            change("Cargo.toml", ("settings", "startup"))
            change("scripts/patched-crate-contract.ps1", ("startup", "windows"), ("android",))
            change("third_party/windows-capture/Cargo.toml", ("recorder",), ("voice",))
            change("native/screen_translate_worker/Cargo.lock", ("screen-translate",), ("live",))
            change("translation-gummy-ui/package-lock.json", ("live",), ("voice", "android"))
            change("tts-playground-ui/package.json", ("voice",), ("live",))
            change("image-to-svg-ui/package-lock.json", ("creation-ui",), ("recorder",))

    def test_inventory_reads_shared_pins_once_and_rechecks_on_resume(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as folder, \
                patch.object(runs, "ROOT", Path(folder)), patch.object(runs, "git", return_value=b"Cargo.lock\0"), \
                patch.object(inventory, "ledger", return_value=Path(folder) / "case.json"), \
                patch.object(runs.hashlib, "file_digest", wraps=runs.hashlib.file_digest) as reads, \
                patch.object(review, "review"):
            lock = runs.ROOT / "Cargo.lock"
            lock.write_bytes(b"before")
            row = dict(result="pass", source=runs.fingerprint(["Cargo.lock"]), time=runs.now())
            runs.write_new(inventory.ledger("idle"), {"cells": {"size": row}, "history": []})
            reads.reset_mock()
            with contextlib.redirect_stdout(io.StringIO()) as first:
                inventory.inventory()
            self.assertEqual(len(inventory.FLOWS), first.getvalue().count("pass"))
            reads.assert_called_once()
            lock.write_bytes(b"after")
            with contextlib.redirect_stdout(io.StringIO()) as second:
                inventory.inventory()
            self.assertEqual(len(inventory.FLOWS), second.getvalue().count("stale"))
            self.assertEqual(2, reads.call_count)

    def test_windows_size_tracks_compiler_and_measurement_settings(self):
        for source in ("build.ps1", "scripts/windows-build-paths.ps1", "scripts/binary-ownership.ps1",
                       "scripts/windows-performance.ps1", "scripts/cmake/msvc-static-runtime.cmake"):
            self.assertIn(source, inventory.sources("windows"))

    def test_recorder_covers_shared_worker_and_packaging_inputs(self):
        paths = inventory.sources("recorder")
        for source in ("native/recorder_worker", "src/api/realtime_audio/s2s*", "src/config",
                       "src/image_decode.rs", "component-notices/recorder-*", "screen-record/public",
                       "scripts/package_recorder_components.py", "src/api/audio/wav.rs", "src/process_job*",
                       "src/verbatim_path.rs", "screen-record/tests/wry", "src/overlay/webview_runtime.rs",
                       "src/paths.rs", "scripts/windows-build-paths.ps1",
                       "scripts/cmake/msvc-static-runtime.cmake"):
            self.assertIn(source, paths)
        self.assertNotIn("src/api/audio/utils.rs", paths)

    def test_scope_staleness_never_hides_known_failures(self):
        cells = {"speed": dict(result="pass", source="v1", time=runs.now()),
                 "stress": dict(result="fail", source="v1", time=runs.now())}
        actual = inventory.status(cells, "v2")
        self.assertEqual(("stale", "fail", "-"), (actual["speed"], actual["stress"], actual["visual"]))

    def test_bounded_review_history_and_due_dates(self):
        now = datetime.now(timezone.utc)
        row = dict(probe="preview", seconds=50, signal="clean", time=now.isoformat())
        history = []
        for i in range(12):
            history = review.append(history, dict(row, run=str(i)))
        self.assertEqual(8, len(history))
        self.assertEqual("4", history[0]["run"])
        self.assertTrue(review.due(history, None, now))
        self.assertFalse(review.due(history, now.isoformat(), now))
        self.assertFalse(review.due(history[:2], None, now))
        self.assertTrue(review.due(history[:2], None, now + timedelta(days=15)))
        self.assertIn("cheaper", next(review.suggestions(history)))
        history = review.append(history, dict(row, run="11", signal="caught"))
        self.assertIn("keep", next(review.suggestions(history)))
        self.assertEqual(8, len(history))

    def test_review_filters_unchanged_probes_without_shortening_the_trend(self):
        base = datetime.now(timezone.utc).replace(microsecond=0)
        before, last, after = [base.replace(microsecond=i).isoformat() for i in range(3)]
        row = dict(probe="render", seconds=50, signal="clean")
        history = [dict(row, probe="settled", time=before),
                   dict(row, time=before), dict(row, time=last), dict(row, time=after)]
        recent = list(review.suggestions(history, since=last))
        self.assertEqual(1, len(recent))
        self.assertIn("render  150s / 3 runs", recent[0])
        self.assertIn("cheaper", recent[0])
        self.assertEqual(2, len(list(review.suggestions(history))))
        self.assertEqual([], list(review.suggestions(history, since=after)))

    def test_automatic_review_leaves_per_probe_details_for_explicit_review(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp, \
                patch.object(review, "state_dir", return_value=Path(temp)):
            history = [dict(run=str(i), probe="bytes", signal="clean", seconds=50, time=runs.now())
                       for i in range(5)]
            path = Path(temp) / "windows.json"
            runs.write_new(path, dict(history=history))
            with contextlib.redirect_stdout(io.StringIO()) as output:
                review.review([path], automatic=True)
            self.assertEqual(1, len(output.getvalue().splitlines()))
            self.assertIn("inventory.py review", output.getvalue())
            with contextlib.redirect_stdout(io.StringIO()) as output:
                review.review([path], "Keep the cheap checks")
            self.assertIn("cheaper", output.getvalue())
            with contextlib.redirect_stdout(io.StringIO()) as output:
                review.review([path], automatic=True)
            self.assertEqual("", output.getvalue())

    def test_checkpoints_survive_evidence_expiry_and_reject_changed_artifacts(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp, contextlib.redirect_stdout(io.StringIO()):
            local = Path(temp).resolve()
            cache = local / "SGT-Development" / "cache"
            with patch.dict(os.environ, LOCALAPPDATA=str(local), SGT_DEV_CACHE_ROOT=str(cache)), \
                    patch.object(runs, "fingerprint", return_value="v1"), \
                    patch.object(inventory, "fingerprint", return_value="v1"), \
                    patch.object(runs, "git", return_value=b"test"):
                exe = local / "fixture.bin"
                exe.write_bytes(b"baseline")
                folder = runs.start("idle", [], exe, "test")
                self.assertEqual(8, runs.manifest(folder)["artifactBytes"])
                runs.write_new(folder / "proof.json", {"ok": True})
                args = (folder, exe, ["speed=pass"], "proof.json", "observed", "idle", "clean", 5)
                with self.assertRaisesRegex(ValueError, "320.*321"):
                    inventory.finish(*args[:4], "a" * 321, *args[5:])
                with self.assertRaisesRegex(ValueError, "separate evidence"):
                    inventory.finish(*args[:3], "run.json", *args[4:])
                legacy = runs.manifest(folder)
                del legacy["artifactBytes"]
                with patch.object(inventory, "manifest", return_value=legacy):
                    with self.assertRaisesRegex(ValueError, "measure artifact size"):
                        inventory.finish(folder, exe, ["size=pass"], *args[3:])
                inventory.finish(*args)
                checkpoint = inventory.ledger("idle")
                self.assertEqual("pass", runs.read(checkpoint)["cells"]["speed"]["result"])
                self.assertFalse(checkpoint.is_relative_to(cache))
                with self.assertRaises(ValueError):
                    runs.evidence(folder, "../fixture.bin")
                with patch.object(runs, "fingerprint", return_value="v2"), \
                        patch.object(inventory, "fingerprint", return_value="v2"):
                    retry = runs.repeat(folder, exe)
                    self.assertNotEqual(folder, retry)
                    self.assertEqual(folder.name, runs.manifest(retry)["repeatedFrom"])
                    self.assertEqual("v1", runs.manifest(retry)["source"])
                    self.assertEqual(8, runs.manifest(retry)["artifactBytes"])
                    self.assertFalse((retry / "proof.json").exists())
                    runs.write_new(retry / "proof.json", {"ok": True})
                    with self.assertRaisesRegex(ValueError, "Source or artifact changed"):
                        inventory.finish(retry, *args[1:])
                exe.write_bytes(b"changed")
                with self.assertRaisesRegex(ValueError, "Artifact differs"):
                    runs.repeat(folder, exe)
                with self.assertRaises(ValueError):
                    inventory.finish(*args)
                with self.assertRaises(ValueError):
                    runs.run_dir(local)

    def test_listing_survives_a_console_that_cannot_encode_a_summary(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            local = Path(temp).resolve() / "SGT-Development"
            state = local / "checkpoints/sgt-optimize"
            state.mkdir(parents=True)
            row = dict(time=runs.now(), run="opt-idle-x", source="old", result="pass", summary="0\u201352 ms \u2192 1 ms")
            runs.write_new(state / "idle.json", dict(schema=1, cells=dict(speed=row), failures={}, history=[]))
            result = subprocess.run([sys.executable, "-B", str(TOOLS / "inventory.py"), "list", "idle"],
                                    env={**os.environ, "LOCALAPPDATA": temp, "PYTHONIOENCODING": "ascii"},
                                    capture_output=True, text=True, timeout=120)
            self.assertEqual("", result.stderr)
            self.assertIn("0?52 ms ? 1 ms", result.stdout)

    def test_rotating_probes_keep_failures_until_the_same_case_passes(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            local = Path(temp).resolve()
            cache = local / "SGT-Development" / "cache"
            with patch.dict(os.environ, LOCALAPPDATA=str(local), SGT_DEV_CACHE_ROOT=str(cache)), \
                    patch.object(runs, "fingerprint", return_value="v1"), \
                    patch.object(inventory, "fingerprint", return_value="v1"), \
                    patch.object(runs, "git", return_value=b"test"):
                exe = local / "fixture.bin"
                exe.write_bytes(b"fixture")

                def record(probe, result):
                    with contextlib.redirect_stdout(io.StringIO()):
                        folder = runs.start("idle", [], exe, "test")
                        runs.write_new(folder / "proof.json", {"result": result})
                        signal = {"pass": "clean", "fail": "caught", "blocked": "blocked"}[result]
                        inventory.finish(folder, exe, [f"recovery={result}"], "proof.json",
                                         f"{probe} observed {result}", probe, signal, 1)
                        (folder / "proof.json").unlink()

                def details():
                    with contextlib.redirect_stdout(io.StringIO()) as output:
                        inventory.inventory("idle")
                    return output.getvalue()

                record("worker", "fail")
                record("tray", "fail")
                record("tray", "pass")
                self.assertIn("worker observed fail", details())
                record("worker", "blocked")
                for _ in range(review.WINDOW):
                    record("tray", "pass")
                self.assertIn("worker observed fail", details())
                self.assertIn("tray observed pass", details())
                state = runs.read(inventory.ledger("idle"))
                active = inventory.open_failures(state)
                self.assertEqual(["recovery/worker"], list(active))
                self.assertEqual("fail", inventory.status(state["cells"], "v1", active)["recovery"])
                record("worker", "pass")
                self.assertFalse(inventory.open_failures(runs.read(inventory.ledger("idle"))))
                self.assertNotIn("worker observed fail", details())

    def test_reporting_escapes_notes_and_surfaces_incomplete_diagnostics(self):
        with tempfile.TemporaryDirectory(dir=unit_test_parent()) as temp:
            folder = Path(temp)
            runs.write_new(folder / "run.json", dict(schema=1, run=folder.name, started="today", profile="dev",
                                                     revision="revision", sha256="hash", flow="idle"))
            runs.write_new(folder / "resources.json", dict(run=folder.name, rows=[], peaks={},
                                                           reason="interrupted", issues=["overrun"]))
            page = report.render(folder, ["<script>bad()</script>"])
            self.assertNotIn("<script>bad()", page)
            self.assertIn("overrun", page)
            self.assertIn("interrupted", page)
            frame = dict(action="<restore>", clientPixels=[0, 0, 1200, 800], image="cycle.png")
            runs.write_new(folder / "settings.json", dict(run=folder.name, frames=[frame]))
            with self.assertRaisesRegex(ValueError, "regular evidence"):
                report.render(folder, [])
            (folder / "cycle.png").write_bytes(b"image")
            self.assertIn("&lt;restore&gt; · 1200 × 800", report.render(folder, []))
