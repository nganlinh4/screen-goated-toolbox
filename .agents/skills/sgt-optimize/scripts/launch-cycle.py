"""Time matched pairs of real launches on a private desktop. Works with optimized builds."""
import argparse
from pathlib import Path
import importlib.util
import os
import tempfile
import time

from sgt_runs import digest, manifest, run_dir, write_new
from scripts.dev_cache_paths import unit_test_parent

LANGUAGE = "en"


def load_script(name):
    path = Path(__file__).with_name(name)
    spec = importlib.util.spec_from_file_location(path.stem.replace("-", "_"), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main_window(desktop, pid):
    """The first visible top-level window large enough to be the settings window."""
    import pywintypes
    import win32gui
    import win32process
    try:
        for hwnd in desktop.EnumDesktopWindows():
            if win32process.GetWindowThreadProcessId(hwnd)[1] == pid and win32gui.IsWindowVisible(hwnd):
                x, y, right, bottom = win32gui.GetWindowRect(hwnd)
                if right - x > 300 and bottom - y > 180:
                    return hwnd
    except pywintypes.error:  # A window can disappear while it is being inspected.
        pass
    return None


def tree(root):
    import psutil
    total = dict(privateBytes=0, threads=0, processes=0)
    for process in [root, *root.children(recursive=True)]:
        try:
            total["privateBytes"] += process.memory_info().private
            total["threads"] += process.num_threads()
            total["processes"] += 1
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            continue
    return total


def launch_once(cycle, artifact, state, settle):
    """One launch over a prepared profile. Timings start before the process exists."""
    import psutil
    import win32event
    with cycle.private_desktop(artifact, state) as (desktop, launch):
        started = time.perf_counter()
        handle, pid = launch()
        app = psutil.Process(pid)
        while main_window(desktop, pid) is None:
            if not win32event.WaitForSingleObject(handle, 5):
                raise RuntimeError("The app exited before showing its window")
            if time.perf_counter() - started > 60:
                raise TimeoutError("No window appeared")
        window = time.perf_counter() - started
        cpu = sum(app.cpu_times()[:2])
        time.sleep(settle)
        if not win32event.WaitForSingleObject(handle, 0):
            raise RuntimeError("The app exited while settling")
        after = tree(app)
        memory = app.memory_info()
        return dict(windowMs=round(window * 1000, 1), windowCpuMs=round(cpu * 1000, 1),
                    settledCpuMs=round(sum(app.cpu_times()[:2]) * 1000, 1), readOps=app.io_counters().read_count,
                    peakCommitBytes=memory.peak_pagefile, **after)


METRICS = {"windowMs": "ms", "windowCpuMs": "ms", "settledCpuMs": "ms", "readOps": "count",
           "peakCommitBytes": "bytes", "privateBytes": "bytes", "threads": "count", "processes": "count"}


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--before", nargs=2, required=True, metavar=("RUN", "EXE"))
    cli.add_argument("--after", nargs=2, required=True, metavar=("RUN", "EXE"))
    cli.add_argument("--pairs", type=int, default=8, choices=range(3, 31))
    cli.add_argument("--settle", type=float, default=2.5, help="Seconds to wait after the window appears")
    args = cli.parse_args()
    import psutil
    cycle, summarize = load_script("settings-cycle.py"), load_script("compare-runs.py").summarize
    builds = []
    for folder, exe in (args.before, args.after):
        run, exe = run_dir(folder), Path(exe).resolve(strict=True)
        data = manifest(run)
        if digest(exe) != data["sha256"]:
            cli.error("Executable differs from the registered artifact")
        builds.append((run, exe, data))
    rows, load = [[], []], []
    with tempfile.TemporaryDirectory(dir=unit_test_parent(), ignore_cleanup_errors=True) as temp:
        states = []
        for index, (_, exe, _) in enumerate(builds):
            state = Path(temp) / str(index)
            app = state / "local-app-data/screen-goated-toolbox"
            app.mkdir(parents=True)
            write_new(app / "config_v3.json", dict(ui_language=LANGUAGE, start_in_tray=False,
                      show_startup_animation=False, show_favorite_bubble=False))
            states.append(state)
            # The first launch installs assets and fills caches, which later pairs share.
            launch_once(cycle, exe, state, args.settle)
        for pair in range(args.pairs):
            if psutil.virtual_memory().available < 3 * 1024**3:
                raise SystemExit("Low memory reserve")
            psutil.cpu_percent()
            for index in ((0, 1) if pair % 2 == 0 else (1, 0)):
                rows[index].append(launch_once(cycle, builds[index][1], states[index], args.settle))
            load.append(psutil.cpu_percent())
            print(pair + 1, *(row[-1]["windowMs"] for row in rows), f"host {load[-1]}%", flush=True)
    pairing = f"launch-{builds[1][0].name}"
    protocol = f"warm-launch pairs={args.pairs} settle={args.settle}"
    # Printed here because toolchain and profile changes cannot use compare-runs.py.
    for metric, unit in METRICS.items():
        row = summarize(*([sample[metric] for sample in side] for side in rows), False, 0.05)
        print(f"{metric} ({unit}) {row['baseline']:g} -> {row['candidate']:g}  {row['changePct']}%  "
              f"{row['wins']}/{row['pairs']} better  {row['verdict']}")
    for side, (run, _, data) in enumerate(builds):
        series = [dict(case="warm launch", metric=metric, unit=unit, better="lower", correctness="window shown",
                       values=[row[metric] for row in rows[side]], pairHostCpuPct=load)
                  for metric, unit in METRICS.items()]
        write_new(run / "samples.json", dict(run=data["run"], sha256=data["sha256"], pairing=pairing,
                  environment=f"{os.cpu_count()} logical CPUs, private desktop", protocol=protocol, series=series))


if __name__ == "__main__":
    main()
