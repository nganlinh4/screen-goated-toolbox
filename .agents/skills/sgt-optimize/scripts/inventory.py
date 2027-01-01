"""Pick an SGT flow and retain small, source-aware coverage records across cache expiry."""
from __future__ import annotations

import argparse
import os
import sys
from datetime import datetime, timezone, timedelta
from functools import cache

import artifact_size
import maintenance
from sgt_runs import (ROOT, digest, evidence, fingerprint, manifest, now, read, redirected,
                      repeat, run_dir, start, state_dir, write_new)

# Names are discovery hints. A passing cell covers the named case in its evidence,
# not every possible use of a feature. Shared changes also need impact review.
FLOWS = {
    "idle": ["src/gui/app*", "src/app_entry*", "src/task_runtime.rs", "src/overlay/webview_runtime.rs"],
    "startup": ["src/main.rs", "src/app_entry*", "src/gui/app*", "src/gui/splash*", "src/paths.rs",
                "src/runtime_support*", "src/verbatim_path.rs", "src/system_command.rs",
                "src/gui/window_state*", "src/ui_assets*", "src/gui/utils.rs", "src/icon_gen.rs"],
    "overlays": ["src/overlay/result", "src/overlay/status_compositor",
                 "src/overlay/mod.rs", "src/overlay/auto_copy_badge*", "src/overlay/window_selector",
                 "src/overlay/process/chain/templates.rs", "src/overlay/html_components",
                 "scripts/test_desktop_compositor_input.py", "scripts/test_result_geometry.py"],
    "capture": ["src/screen_capture*", "src/overlay/selection*", "src/hotkey*", "src/overlay/preset_wheel",
                "src/overlay/image_continuous_mode", "src/overlay/rounded_selection.rs",
                "src/overlay/shell_policy.rs", "src/overlay/image_capture_target.rs",
                "src/overlay/cached_dib.rs", "src/win_gdi.rs"],
    "screen-translate": ["src/overlay/screen_translate", "native/screen_text_detector_protocol",
                         "native/screen_translate_worker",
                         "src/screen_capture*", "src/overlay/image_capture_target.rs",
                         "src/overlay/result/scene_compositor", "src/overlay/cached_dib.rs", "src/win_gdi.rs"],
    "live": ["src/overlay/realtime*", "src/api/realtime_audio*", "src/overlay/html_components",
             "ui-shared/live-translate", "src/overlay/translation_gummy*", "translation-gummy-ui/src",
             "translation-gummy-ui/package*.json"],
    "music": ["src/overlay/prompt_dj", "promptdj-midi/src", "promptdj-midi/index.*", "promptdj-midi/package*.json",
              "native/live_music_worker", "native/live_music_protocol", "src/component_registry/ai_worker*",
              "src/component_registry/live_music.rs", "scripts/live_music_models.py"],
    "recorder": ["src/overlay/screen_record*", "screen-record/src", "screen-record/tests/perf",
                 "screen-record/tests/wry", "src/overlay/webview_runtime.rs", "src/paths.rs",
                 "screen-record/public", "screen-record/index.html", "screen-record/vite.config.ts",
                 "screen-record/package*.json", "native/recorder_worker", "native/recorder_protocol",
                 "third_party/windows-capture",
                 "src/config", "src/image_decode.rs", "src/process_job*", "src/api/realtime_audio/s2s*",
                 "src/api/audio/wav.rs", "src/verbatim_path.rs",
                 "src/api/gemini_live*", "src/api/tts*", "src/overlay/auto_copy_badge*",
                 "src/overlay/window_selector*", "src/overlay/html_components",
                 "scripts/build-recorder-component-packs.ps1", "scripts/package_recorder_components.py",
                 "scripts/windows-build-paths.ps1", "scripts/cmake/msvc-static-runtime.cmake",
                 "component-notices/recorder-*"],
    "presets": ["src/retry_model_chain*", "src/gui/settings_ui/preset*", "src/api",
                "src/overlay/process"],
    "voice": ["src/api/tts*", "src/overlay/tts_playground*", "src/overlay/recording", "tts-playground-ui/src",
              "tts-playground-ui/package*.json", "src/api/realtime_audio/capture*", "src/overlay/process/pipeline.rs"],
    "settings": ["src/gui/settings_ui*", "src/gui/app*", "src/config*"],
    "storage-scan": ["src/storage_usage*", "src/overlay/storage_files*", "src/overlay/webview_cache*",
                     "src/overlay/screen_record/*cache*", "src/paths.rs"],
    "history": ["src/gui/settings_ui/history*", "src/gui/settings_ui/global/storage*",
                "src/overlay/generation_history*"],
    "tools": ["src/component_registry*", "src/install_progress*", "src/task_runtime.rs",
              "src/gui/settings_ui/download_manager*", "src/gui/settings_ui/global/hub.rs",
              "src/gui/settings_ui/global/downloaded_tools*"],
    "creation-ui": ["src/overlay/image_to_svg*", "src/overlay/three_d_generator*",
                    "src/overlay/creation_*", "src/overlay/generation_history*", "src/bg_thread.rs",
                    "3d-generator-ui/src", "3d-generator-ui/package*.json",
                    "image-to-svg-ui/src", "image-to-svg-ui/package*.json"],
    "windows": ["src", "native/control_core", "native/language_catalog", "native/recorder_protocol",
                "native/screen_text_detector_protocol", "native/live_music_protocol",
                "build.ps1", "scripts/windows-build-paths.ps1", "scripts/binary-ownership.ps1",
                "scripts/windows-performance.ps1", "scripts/cmake/msvc-static-runtime.cmake",
                "build.rs", "build_support", "assets", "libs", "catalog",
                "component-catalog", "component-delivery", "model-delivery", "ui-shared",
                "parity-fixtures/image-to-svg/state-contract.json", "screen-record/src/config"],
    # Gradle also generates assets from the Windows control surface and catalogs.
    "android": ["mobile/androidApp/src", "mobile/androidApp/native", "mobile/androidApp/*.pro",
                "mobile/shared/src", "mobile/baselineprofile/src", "mobile/*.kts",
                "mobile/gradle", "mobile/gradle.properties", "mobile/scripts/generate*.py",
                "mobile/scripts/preset_overlay*.py", "ui-shared", "catalog", "component-delivery",
                "scripts/generate_android*.py", "scripts/model_catalog*.py", "scripts/preset_catalog.py",
                "parity-fixtures/phone-control", "parity-fixtures/tts-runtime",
                "parity-fixtures/image-to-svg/state-contract.json", "native/control_core",
                "src/overlay/computer_control/orb/orb.html", "src/overlay/text_selection/html.rs",
                "src/overlay/result/scene_compositor/control_surface/*.rs",
                "src/overlay/result/scene_compositor/dom_patch_runtime.js",
                "src/overlay/result/scene_compositor/vendor", "src/overlay/result/markdown_view",
                "src/overlay/html_components/grid_js.rs", "src/overlay/html_components/icons.rs",
                "src/overlay/recording", "src/overlay/text_input", "src/gui/locale/*/overlay.rs",
                "src/gui/locale/*/preset_editor.rs"],
}
FACETS = ("speed", "resources", "stress", "visual", "recovery", "size")
RESULTS = ("pass", "fail", "blocked", "inconclusive")


def sources(flow):
    # Feature flags, compiler pins and path patches can change compiled code
    # without changing the resolved versions in Cargo.lock.
    deps = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml"]
    if flow != "android":
        deps += ["scripts/patched-crate-contract.ps1", "scripts/*.patch",
                 "third_party/egui-wgpu", "third_party/wgpu-hal"]
    if flow in {"startup", "settings", "capture"}:
        deps += ["src/gui/icons", "build_support/icon_atlas.rs"]
    if flow in {"startup", "history"}:
        deps += ["src/app_state.rs", "src/history*"]
    if flow in {"startup", "history", "live", "creation-ui"}:
        deps += ["src/json_file.rs"]
    if flow in {"voice", "live"}:
        deps += ["src/api/audio", "src/api/gemini_transcribe*"]
    if flow == "history":
        deps += ["src/overlay/creation_intent_journal*", "src/overlay/creation_source_snapshot*",
                 "src/overlay/creation_output*"]
    if flow in {"overlays", "screen-translate", "live", "voice"}:
        deps += ["src/overlay/renderer_supervisor*", "src/overlay/compositor_*", "src/bg_thread.rs"]
    if flow in {"capture", "overlays", "screen-translate", "presets"}:
        deps += ["src/overlay/utils/clipboard*", "src/win_raii.rs"]
    if flow in {"capture", "overlays", "screen-translate", "presets", "creation-ui"}:
        deps += ["src/image_decode.rs", "src/overlay/utils/media.rs"]
    if flow in {"overlays", "screen-translate", "live", "capture"}:
        deps += ["src/compressed_assets.rs", "build_support/compressed_assets.rs", "build_support/templates"]
    return FLOWS[flow] + deps + ["scripts/performance-contract.json"]


def ledger(flow, create=False):
    if flow not in FLOWS:
        raise ValueError(f"Unknown flow {flow}")
    path = state_dir(create) / f"{flow}.json"
    if path.exists() and redirected(path):
        raise ValueError("Unexpected checkpoint file")
    return path


def open_failures(state):
    if "failures" in state:
        return state["failures"]
    # Earlier checkpoints kept only the most recent measurement per facet.
    probes = {row["run"]: row["probe"] for row in state.get("history", [])}
    return {f"{facet}/{probes.get(row['run'], 'legacy')}": row for facet, row in state["cells"].items()
            if row["result"] == "fail"}


def status(records, current, failures=()):
    cutoff = datetime.now(timezone.utc) - timedelta(days=30)
    unresolved = {key.split("/")[0] for key in failures}
    cells = {}
    for facet in FACETS:
        row = records.get(facet)
        if facet in unresolved or (row and row["result"] == "fail"):
            cells[facet] = "fail"
        elif row is None:
            cells[facet] = "-"
        elif row["source"] != current or datetime.fromisoformat(row["time"]) < cutoff:
            cells[facet] = "stale"
        else:
            cells[facet] = row["result"]
    return cells


def inventory(flow=None):
    # Share reads only within this listing. Start and finish always hash fresh bytes.
    file_digest = cache(digest)
    rows = []
    for name in ([flow] if flow else FLOWS):
        path = ledger(name)
        state = read(path) if path.exists() else {"cells": {}, "history": []}
        records = state["cells"]
        failures = open_failures(state)
        current = fingerprint(sources(name), file_digest=file_digest) if records else ""
        cells = status(records, current, failures)
        order = (0 if "fail" in cells.values() else 1, list(cells.values()).count("pass"))
        rows.append((order, name, cells))
        if flow:
            details = {}
            for key, row in failures.items():
                print(f"Unresolved {key}  {row['run']}  {row['summary']}")
            for facet, row in records.items():
                if row["result"] == "fail":
                    continue
                key = (row["time"], row["run"], row["summary"])
                details.setdefault(key, []).append(f"{facet}={row['result']}")
            shown = {row["run"] for row in (*records.values(), *failures.values())}
            for row in state["history"]:
                if row["run"] not in shown and "summary" in row:
                    details[(row["time"], row["run"], row["summary"])] = [row["probe"], row["signal"]]
            for (date, run, text), facets in sorted(details.items()):
                print(f"{', '.join(facets)}  {date}  {run}  {text}")
    width = max(map(len, FLOWS)) + 2
    print(f"{'flow':<{width}}" + "".join(f"{key:<14}" for key in FACETS))
    for _, name, cells in sorted(rows, key=lambda row: row[0]):
        print(f"{name:<{width}}" + "".join(f"{value:<14}" for value in cells.values()))
    maintenance.review(map(ledger, FLOWS), automatic=True)


def finish(folder, artifact, checks, proof, summary, probe, signal, seconds):
    data = manifest(folder)
    flow = data["flow"]
    if data["source"] != fingerprint(sources(flow)) or digest(artifact) != data["sha256"]:
        raise ValueError("Source or artifact changed. Rerun in a fresh directory.")
    if not summary.strip() or len(summary) > maintenance.NOTE_LIMIT:
        raise ValueError(f"Use 1–{maintenance.NOTE_LIMIT} characters for the summary (received {len(summary)})")
    if proof == "run.json":
        raise ValueError("Use a separate evidence file for the observed result")
    file = evidence(folder, proof)
    if not file.stat().st_size:
        raise ValueError("Empty evidence file")
    values = dict(pair.split("=", 1) for pair in checks)
    if (not values or len(values) != len(checks) or not values.keys() <= set(FACETS)
            or not set(values.values()) <= set(RESULTS)):
        raise ValueError(f"Specify each facet once from {FACETS}, with results from {RESULTS}")
    if values.get("size") == "pass":
        if "artifactBytes" not in data:
            raise ValueError("Repeat this run to measure artifact size before passing a size check")
        rows = artifact_size.compare(data, data, read(ROOT / "scripts/performance-contract.json"))
        if any(r["status"] == "over budget" for r in rows):
            raise ValueError("Cannot pass a size check over budget")
    record = {k: data[k] for k in ("run", "source", "revision", "sha256", "profile", "machine")}
    if "artifactBytes" in data:
        record.update(artifactBytes=data["artifactBytes"], kind=data["kind"])
    record.update(time=now(), proof=proof, proofSha256=digest(file), summary=summary.strip())
    path = ledger(flow, True)
    # One writer per flow. Refuse accidental concurrent edits instead of losing a result.
    lock = path.with_suffix(".lock")
    with lock.open("x") as stream:
        stream.write(str(os.getpid()))
    try:
        state = read(path) if path.exists() else {"cells": {}, "history": []}
        existing = state["cells"]
        failures = state["failures"] = open_failures(state)
        row = maintenance.observation(data, probe, signal, seconds)
        row["summary"] = record["summary"]
        for facet, value in values.items():
            old = existing.get(facet)
            if old and old["run"] != data["run"] and old["time"] > data["started"]:
                raise ValueError("A more recent session updated this facet")
            existing[facet] = dict(record, result=value)
            key = f"{facet}/{probe}"
            if value == "fail":
                failures[key] = existing[facet]
            elif value == "pass":
                failures.pop(key, None)
        state["history"] = maintenance.append(state["history"], row)
        temp = path.with_suffix(f".{data['run']}.tmp")
        write_new(temp, state)
        temp.replace(path)
    finally:
        lock.unlink()
    print(path)
    maintenance.review(map(ledger, FLOWS), automatic=True)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    sub = cli.add_subparsers(dest="action", required=True)
    sub.add_parser("list").add_argument("flow", nargs="?", choices=FLOWS)
    review = sub.add_parser("review")
    review.add_argument("--all", action="store_true", help="Include probes unchanged since the last review")
    review.add_argument("--done", metavar="DECISION",
                        help=f"Review decision, up to {maintenance.NOTE_LIMIT} characters")
    begin = sub.add_parser("start")
    begin.add_argument("flow", choices=FLOWS)
    begin.add_argument("--artifact", required=True)
    begin.add_argument("--profile", required=True)
    begin.add_argument("--kind", choices=artifact_size.KINDS, default="artifact")
    retry = sub.add_parser("repeat", help="Remeasure a registered build in fresh evidence")
    retry.add_argument("run", type=run_dir)
    retry.add_argument("--artifact", required=True)
    end = sub.add_parser("finish")
    end.add_argument("run")
    end.add_argument("--artifact", required=True)
    end.add_argument("--check", action="append", required=True, metavar="FACET=RESULT")
    end.add_argument("--evidence", required=True)
    end.add_argument("--summary", required=True, help=f"Result and next lead, up to {maintenance.NOTE_LIMIT} characters")
    end.add_argument("--probe", required=True)
    end.add_argument("--signal", required=True, choices=maintenance.SIGNALS)
    end.add_argument("--seconds", type=int)
    args = cli.parse_args()
    if args.action == "start":
        print(start(args.flow, sources(args.flow), args.artifact, args.profile, args.kind))
    elif args.action == "repeat":
        print(repeat(args.run, args.artifact))
    elif args.action == "finish":
        finish(run_dir(args.run), args.artifact, args.check, args.evidence, args.summary,
               args.probe, args.signal, args.seconds)
    elif args.action == "review":
        maintenance.review(map(ledger, FLOWS), args.done, show_all=args.all)
    else:
        inventory(args.flow)


if __name__ == "__main__":
    # Summaries can hold characters that a legacy console code page lacks.
    sys.stdout.reconfigure(errors="replace")
    main()
