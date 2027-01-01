"""Speak the OCR worker's framed protocol, version 1 (native/screen_translate_worker)."""
from __future__ import annotations

import json
import os
import struct
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

HEADER = struct.Struct("<4sHHQI")
COMPONENTS = Path(os.environ["LOCALAPPDATA"]) / "screen-goated-toolbox" / "components"


def newest(component: str) -> Path:
    versions = [path for path in (COMPONENTS / component).iterdir() if path.is_dir()]
    if not versions:
        raise SystemExit(f"{component} is not installed; run Screen Translate once")
    return max(versions, key=lambda path: path.stat().st_mtime)


def refuse_second_worker() -> None:
    """Two loaded workers can reset the graphics driver, which disturbs every open app."""
    name = "sgt-screen-text-detector-worker.exe"
    listing = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {name}", "/FO", "CSV", "/NH"], capture_output=True, text=True)
    if name in listing.stdout:
        raise SystemExit("Another OCR worker is running. Close Screen Translate or that test first.")


def wide(path: Path) -> list[int]:
    raw = str(path).encode("utf-16-le")
    return list(struct.unpack(f"<{len(raw) // 2}H", raw))


@dataclass
class Capture:
    regions: list = field(default_factory=list)
    layout: object = None
    readings: dict = field(default_factory=dict)
    error: str | None = None
    first_ms: float | None = None
    total_ms: float = 0.0


class Worker:
    def __init__(self, executable: Path | None = None, models: Path | None = None, runtime: Path | None = None):
        refuse_second_worker()
        package = newest("screen-text-detector")
        executable = executable or package / "bin/x64/sgt-screen-text-detector-worker.exe"
        runtime = runtime or newest("onnx-directml-runtime") / "bin/x64"
        models = models or package / "models/pp-ocr-screen-text"
        self.process = subprocess.Popen(
            [str(executable), "--stdio"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW,
            # Like the app: OpenVINO finds its own libraries only through the path.
            env={**os.environ, "PATH": f"{runtime}{os.pathsep}{os.environ['PATH']}"},
        )
        started = time.perf_counter()
        request = {
            "nonce": [7] * 32,
            "runtime_dir": wide(runtime),
            "detector_model": wide(models / "detector.onnx"),
            "reader_catalog": wide(models / "readers.json"),
        }
        self._send(1, 1, json.dumps(request).encode())
        answer = self._read()
        if answer["type"] != "Ready":
            raise RuntimeError(f"The worker did not start: {answer}")
        self.ready_ms = (time.perf_counter() - started) * 1000
        self._last_id = 1

    def __enter__(self) -> Worker:
        return self

    def __exit__(self, *_) -> None:
        self.process.terminate()
        self.process.wait(10)

    def _send(self, request_id: int, kind: int, payload: bytes) -> None:
        self.process.stdin.write(HEADER.pack(b"SGTS", 1, kind, request_id, len(payload)) + payload)
        self.process.stdin.flush()

    def _read(self) -> dict:
        header = self.process.stdout.read(HEADER.size)
        if len(header) != HEADER.size:
            raise RuntimeError("The worker ended early")
        return json.loads(self.process.stdout.read(HEADER.unpack(header)[4]))

    def capture(self, image: bytes) -> Capture:
        self._last_id += 1
        started = time.perf_counter()
        self._send(self._last_id, 2, image)
        result = Capture()
        while True:
            event = self._read()
            elapsed = (time.perf_counter() - started) * 1000
            if event["type"] == "Geometry":
                result.regions, result.layout = event["regions"], event["layout"]
            elif event["type"] == "Reading":
                result.first_ms = result.first_ms or elapsed
                completion = event["completion"]
                result.readings[completion["region_id"]] = completion["reading"].get("Text", "")
            else:
                result.total_ms = elapsed
                if event["type"] != "Finished":
                    result.error = json.dumps(event)
                return result
