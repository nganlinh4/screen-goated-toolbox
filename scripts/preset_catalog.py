"""Kotlin for the built-in presets of `catalog/presets.json`.

Windows reads the same file in `src/config/preset/defaults/mod.rs`; the meaning
of the fields and of what is left out has to stay the same in both.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Callable

from model_catalog_realtime import PLATFORMS

KINDS = {
    "image": "IMAGE",
    "text_select": "TEXT_SELECT",
    "text_input": "TEXT_INPUT",
    "mic": "MIC",
    "device_audio": "DEVICE_AUDIO",
}
STEP_KINDS = {
    "input": "INPUT_ADAPTER",
    "image": "IMAGE",
    "text": "TEXT",
    "audio": "AUDIO",
}


def load(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def android_presets(catalog: dict, android_models: set[str]) -> list[dict]:
    """The built-ins that work on Android; `platforms` names where the others do."""
    presets = []
    for preset in catalog["presets"]:
        platforms = preset.get("platforms", sorted(PLATFORMS))
        if not platforms or not set(platforms) <= PLATFORMS:
            raise ValueError(f"{preset['id']}: platforms must be a non-empty subset of {sorted(PLATFORMS)}")
        if "android" not in platforms:
            continue
        for model in (step.get("model", "") for step in preset.get("steps", [])):
            # Constants are checked where the model catalog writes them.
            if model and not model.isupper() and model not in android_models:
                raise ValueError(f"{preset['id']}: Android has no model {model}")
        presets.append(preset)
    return presets


def _prompt(catalog: dict, step: dict) -> str:
    if "prompt" not in step:
        return ""
    text = catalog["prompts"][step["prompt"]]
    return text if isinstance(text, str) else "\n".join(text)


def _step(catalog: dict, step: dict, quoted: Callable[[str], str]) -> list[str]:
    kind = step["type"]
    model = step.get("model", "")
    fields = {
        "id": quoted(kind),
        "blockType": f"BlockType.{STEP_KINDS[kind]}",
        # Constants of the model catalog have the same names in Kotlin.
        "model": model if model.isupper() else quoted(model),
        "prompt": quoted(_prompt(catalog, step)),
        "streamingEnabled": step.get("stream", kind == "text"),
        "searchEnabled": step.get("search", False),
        "renderMode": quoted(step.get("render", "markdown_stream")),
        "showOverlay": step.get("show", kind != "input"),
        "autoCopy": step.get("copy", False),
        "autoSpeak": step.get("speak", False),
    }
    if kind != "input":
        language = step.get("language", "own")
        language = catalog["languages"].get(language, language)
        fields["languageVars"] = f'mapOf("language1" to {quoted(language)})'
    return _call("ProcessingBlock", fields, " " * 12)


def _preset(catalog: dict, preset: dict, quoted: Callable[[str], str]) -> list[str]:
    fields = {
        "id": quoted(preset["id"]),
        "nameEn": quoted(preset["names"]["en"]),
        "nameVi": quoted(preset["names"]["vi"]),
        "nameKo": quoted(preset["names"]["ko"]),
        "presetType": f"PresetType.{KINDS[preset['kind']]}",
        "audioSource": quoted("device" if preset["kind"] == "device_audio" else "mic"),
        "promptMode": quoted("dynamic" if preset.get("ask_first") else "fixed"),
        "autoPaste": preset.get("paste", False),
        "autoStopRecording": preset.get("stop_on_silence", False),
        "continuousInput": preset.get("stay_open", False),
        "isMaster": preset.get("master", False),
        "showControllerUi": preset.get("master", False),
    }
    connections = ", ".join(f"{start} to {end}" for start, end in preset.get("connections", []))
    if connections:
        fields["blockConnections"] = f"listOf({connections})"
    lines = _call("Preset", fields, " " * 4)
    steps = [line for step in preset.get("steps", []) for line in _step(catalog, step, quoted)]
    lines[-1:-1] = ["        blocks = listOf(", *steps, "        ),"]
    return lines


def _call(name: str, fields: dict, indent: str) -> list[str]:
    def written(value: object) -> str:
        return str(value).lower() if isinstance(value, bool) else str(value)

    arguments = [f"{indent}    {key} = {written(value)}," for key, value in fields.items()]
    return [f"{indent}{name}(", *arguments, f"{indent}),"]


def kotlin(catalog: dict, android_models: set[str], quoted: Callable[[str], str]) -> str:
    shown = android_presets(catalog, android_models)
    presets = [line for preset in shown for line in _preset(catalog, preset, quoted)]
    return "\n".join(
        [
            "package dev.screengoated.toolbox.mobile.shared.preset",
            "",
            "// Generated from catalog/presets.json. Do not edit by hand.",
            "internal val generatedDefaultPresets: List<Preset> = listOf(",
            *presets,
            ")",
            "",
            "/** Fingerprints of every prompt that a built-in was ever released with. */",
            "val shippedPresetPrompts: Set<String> = setOf(",
            *(f"    {quoted(mark)}," for mark in catalog["shipped_prompts"]),
            ")",
            "",
        ]
    )
