"""Exercise the debug Windows settings window on a private, non-interactive desktop."""
import argparse
import contextlib
import json
import mmap
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time

from sgt_runs import ROOT, digest, manifest, read, run_dir, write_new
from scripts.dev_cache_paths import unit_test_parent


def check_build(run, artifact):
    if digest(artifact) != run["sha256"]:
        raise ValueError("Executable differs from the registered artifact")
    with artifact.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as app:
        if any(app.find(key) < 0 for key in (b"SGT_WINDOW_GEOMETRY_ACCEPTANCE", b"SGT_RUNTIME_STATE_ROOT")):
            raise ValueError("Use the SGT debug build with isolated window acceptance")


@contextlib.contextmanager
def private_desktop(artifact, root):
    import win32con as con
    import win32event as event
    import win32job as job
    import win32process as process
    import win32service as service

    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("SGT_", "WEBVIEW2_"))}
    env.update(SGT_RUNTIME_STATE_ROOT=str(root), SGT_WINDOW_GEOMETRY_ACCEPTANCE="1",
               TEMP=str(root), TMP=str(root))
    info = process.STARTUPINFO()
    info.lpDesktop = "SGTMeasure" + secrets.token_hex(14)
    with contextlib.ExitStack() as stack:
        desktop = service.CreateDesktop(info.lpDesktop, 0, con.GENERIC_ALL, None)
        stack.callback(desktop.CloseDesktop)
        handles = []
        group = job.CreateJobObject(None, info.lpDesktop + "Job")

        def release():
            try:
                # The observer finalizes its session file after the host exits.
                end = time.monotonic() + 10
                normal = handles and event.WaitForSingleObject(handles[0], 0) == 0
                while normal and time.monotonic() < end:
                    counts = job.QueryInformationJobObject(group, job.JobObjectBasicAccountingInformation)
                    if not counts["ActiveProcesses"]:
                        break
                    time.sleep(0.05)
            finally:
                group.Close()  # Stops this job's remaining children on interruption.
                for handle in handles:
                    event.WaitForSingleObject(handle, 3000)
                    handle.Close()

        stack.callback(release)
        limit = job.JobObjectExtendedLimitInformation
        policy = job.QueryInformationJobObject(group, limit)
        policy["BasicLimitInformation"]["LimitFlags"] |= job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        job.SetInformationJobObject(group, limit, policy)

        def launch():
            handle, thread, pid, _ = process.CreateProcess(
                str(artifact), subprocess.list2cmdline([str(artifact)]), None, None, False,
                con.CREATE_SUSPENDED | con.CREATE_NO_WINDOW, env, str(ROOT), info)
            handles.append(handle)
            try:
                job.AssignProcessToJobObject(group, handle)
                process.ResumeThread(thread)
            except BaseException:
                process.TerminateProcess(handle, 1)
                raise
            finally:
                thread.Close()
            return handle, pid

        yield desktop, launch


def expect_exit(handle):
    import win32event
    import win32process
    if win32event.WaitForSingleObject(handle, 20000) or win32process.GetExitCodeProcess(handle):
        raise RuntimeError("Expected a clean exit")


def wait_for(path, handle, timeout=30):
    import win32event
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            return path.read_bytes()
        except (FileNotFoundError, PermissionError):
            if not win32event.WaitForSingleObject(handle, 25):
                return path.read_bytes()
    raise TimeoutError(path.name)


def send_request(probe, action, number):
    payload = probe / "request.next"
    write_new(payload, dict(action=action, id=number))
    # The host can still have the previous request open on Windows.
    end = time.monotonic() + 3
    while True:
        try:
            payload.replace(probe / "request.json")
            return
        except PermissionError:
            if time.monotonic() >= end:
                raise
            time.sleep(0.025)


def hidden(desktop, pid):
    import pywintypes
    import win32gui
    import win32process
    found = False
    try:
        for hwnd in desktop.EnumDesktopWindows():
            if win32process.GetWindowThreadProcessId(hwnd)[1] != pid:
                continue
            x, y, right, bottom = win32gui.GetWindowRect(hwnd)
            if right - x > 300 and bottom - y > 180:
                if win32gui.IsWindowVisible(hwnd):
                    return False
                found = True
    except pywintypes.error:  # A window may have been destroyed mid-sample.
        return False
    return found


def tray(folder, desktop, launch, pid, seconds):
    import psutil
    app = psutil.Process(pid)
    last = sum(app.cpu_times()[:2])
    stable = 0
    for _ in range(90):
        time.sleep(0.5)
        current = sum(app.cpu_times()[:2])
        stable = stable + 1 if current - last < 0.025 and hidden(desktop, pid) else 0
        if stable == 6:
            break
        last = current
    else:
        raise TimeoutError("Tray launch did not settle while hidden")
    monitor = Path(__file__).with_name("collect-metrics.py")
    result = subprocess.run([sys.executable, "-B", monitor, folder, "--pid", str(pid),
                             "--seconds", str(seconds), "--interval", "1"], timeout=seconds + 30)
    if result.returncode not in (0, 2) or not (folder / "resources.json").is_file():
        raise RuntimeError("Resource sampling failed")
    if read(folder / "resources.json")["reason"] != "duration" or not hidden(desktop, pid):
        raise RuntimeError("Tray idle ended early or settings became visible")
    expect_exit(launch()[0])
    return result.returncode

def check_frame(info, pid, maximized):
    if (info["processId"] != pid or not info["visible"] or info["minimized"]
            or info["maximized"] != maximized or min(info["clientPixels"][2:]) <= 0):
        raise ValueError("Unexpected settings window state")


def exercise(folder, artifact, root, seconds, cycles, language):
    import psutil
    app = root / "local-app-data/screen-goated-toolbox"
    app.mkdir(parents=True)
    write_new(app / "config_v3.json", dict(ui_language=language, start_in_tray=bool(seconds),
                                          show_startup_animation=False, show_favorite_bubble=False))
    probe = root / "geometry-acceptance"
    frames = []
    with private_desktop(artifact, root) as (desktop, launch):
        handle, pid = launch()
        status = tray(folder, desktop, launch, pid, seconds) if seconds else 0
        ready = json.loads(wait_for(probe / "ready.json", handle, 45))
        check_frame(ready, pid, False)
        actions = ["snapshot"] + ["maximize", "restore"] * cycles
        for number, action in enumerate([*actions, "quit"], 1):
            if psutil.virtual_memory().available < 2 * 1024**3:
                raise RuntimeError("Low memory reserve")
            send_request(probe, action, number)
            if action == "quit":
                expect_exit(handle)
                if not (probe / f"response-{number}.json").is_file():
                    raise RuntimeError("Missing exit acknowledgement")
                break
            image = f"screenshot-{number}.png"
            pixels = wait_for(probe / image, handle)
            info = json.loads(wait_for(probe / f"response-{number}.json", handle))
            check_frame(info, pid, action == "maximize")
            if action == "restore" and any(info[key] != ready[key] for key in ("outerPixels", "clientPixels")):
                raise ValueError("Restore changed the original geometry")
            if not pixels.startswith(b"\x89PNG\r\n\x1a\n"):
                raise ValueError("Missing application screenshot")
            with (folder / image).open("xb") as stream:
                stream.write(pixels)
            frames.append(dict(action=action, image=image, **info))
            print(action, info["clientPixels"], flush=True)
    write_new(folder / "settings.json", dict(run=folder.name, traySeconds=seconds, language=language, frames=frames))
    return status


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=run_dir)
    parser.add_argument("--artifact", type=Path, required=True)
    parser.add_argument("--tray-seconds", type=int, default=0)
    parser.add_argument("--cycles", type=int, default=1, choices=range(6))
    parser.add_argument("--language", default="en", help="App UI language code")
    args = parser.parse_args()
    if os.name != "nt" or (args.tray_seconds and not 10 <= args.tray_seconds <= 300):
        parser.error("Windows only. Use 10–300 seconds for a tray trace.")
    if any(p.name != "run.json" for p in args.run.iterdir()):
        parser.error("Start a fresh run")
    import psutil
    if psutil.virtual_memory().available < 3 * 1024**3 or psutil.disk_usage(str(args.run)).free < 2 * 1024**3:
        parser.error("Insufficient available memory or disk space")
    artifact = args.artifact.resolve(strict=True)
    check_build(manifest(args.run), artifact)
    fixture = tempfile.TemporaryDirectory(dir=unit_test_parent())
    try:
        return exercise(args.run, artifact, Path(fixture.name), args.tray_seconds, args.cycles, args.language)
    finally:
        # Job termination and closing Windows file handles can race on interruption.
        end = time.monotonic() + 5
        while True:
            try:
                fixture.cleanup()
                break
            except PermissionError:
                if time.monotonic() >= end:
                    raise
                time.sleep(0.1)


if __name__ == "__main__":
    raise SystemExit(main())
