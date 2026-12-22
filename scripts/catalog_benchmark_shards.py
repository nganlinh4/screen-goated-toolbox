#!/usr/bin/env python3
"""Build the hosted benchmark matrix from the canonical model catalog."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path


HOSTED_PROVIDERS = {"google", "gemini-live", "groq", "openrouter", "nvidia", "taalas"}
PROVIDER_WIDE_SHARDS = {"openrouter", "nvidia"}
# These quotas are generous enough across keys to run text and vision side by side.
MODALITY_SHARDS = {"google", "gemini-live"}
SUITE_ORDER = ("text", "coordinate", "ocr")


def csv_values(value: str) -> set[str]:
    return {item.strip() for item in value.split(",") if item.strip()}


def runs_coordinates(catalog: dict, model: dict, requested_models: set[str]) -> bool:
    """Coordinates decide control grounding only, at two calls a case.

    Models outside that chain run them only when a focused request asks.
    """
    grounding = catalog["feature_model_chains"]["computer_control_grounding"]
    return bool(requested_models) or model["id"] in grounding


def build_shards(catalog: dict, requested_models: set[str], requested_suites: set[str]) -> list[dict]:
    unknown_suites = requested_suites.difference(SUITE_ORDER)
    if unknown_suites:
        raise ValueError(f"unknown suites: {sorted(unknown_suites)}")
    non_llm = set(catalog["non_llm_ids"])
    groups: dict[tuple[str, str, str], list[dict]] = defaultdict(list)
    matched_requests: set[str] = set()
    for model in catalog["models"]:
        if not model.get("enabled") or model["id"] in non_llm:
            continue
        if model["provider"] not in HOSTED_PROVIDERS:
            continue
        if model["model_type"] not in {"Text", "Vision"}:
            continue
        profile = catalog["model_profiles"][f"{model['provider']}:{model['full_name']}"]
        if profile["search_tool_enabled_by_default"]:
            continue
        if requested_models:
            matches = {model["id"], model["full_name"]}.intersection(requested_models)
            if not matches:
                continue
            matched_requests.update(matches)
        provider = model["provider"]
        scope = provider if provider in PROVIDER_WIDE_SHARDS else model["full_name"]
        modality = model["model_type"].lower() if provider in MODALITY_SHARDS else ""
        groups[(provider, scope, modality)].append(model)

    unmatched = requested_models.difference(matched_requests)
    if unmatched:
        # A typo or retired identifier must not silently shrink a focused run.
        raise ValueError(f"requested models match no benchmarkable catalog model: {sorted(unmatched)}")

    shards = []
    for index, ((provider, scope, modality), models) in enumerate(sorted(groups.items()), start=1):
        suites = set()
        if any(model["model_type"] == "Text" for model in models) and "text" in requested_suites:
            suites.add("text")
        vision = [model for model in models if model["model_type"] == "Vision"]
        if vision:
            suites.update(requested_suites.intersection({"ocr"}))
        if any(runs_coordinates(catalog, model, requested_models) for model in vision):
            suites.update(requested_suites.intersection({"coordinate"}))
        if provider == "nvidia" and not requested_models:
            # Feed offers can add modalities absent from the compiled catalog.
            suites.update(requested_suites.difference({"coordinate"}))
        if not suites:
            continue
        identity = ":".join(part for part in (provider, scope, modality) if part)
        stem = re.sub(r"[^a-z0-9]+", "-", identity.lower()).strip("-")[:56]
        # The digest covers the suites, so focused runs never share an output folder.
        suite_list = ",".join(suite for suite in SUITE_ORDER if suite in suites)
        digest = hashlib.sha256(f"{identity}|{suite_list}".encode()).hexdigest()[:8]
        slug = f"{stem}-{digest}"
        model_ids = ",".join(sorted(model["id"] for model in models))
        # An unfiltered NVIDIA shard picks up newly discovered signed-feed rows too.
        benchmark_models = model_ids if provider != "nvidia" or requested_models else ""
        shards.append(
            {
                "index": index,
                "id": slug,
                "provider": provider,
                "models": benchmark_models,
                "catalog_models": model_ids,
                "suites": suite_list,
            }
        )
    return shards


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--catalog", type=Path, default=Path("catalog/model_catalog.json"))
    parser.add_argument("--models", default="")
    parser.add_argument("--suites", default="text,coordinate,ocr")
    args = parser.parse_args()
    catalog = json.loads(args.catalog.read_text(encoding="utf-8"))
    try:
        shards = build_shards(catalog, csv_values(args.models), csv_values(args.suites))
    except ValueError as error:
        raise SystemExit(str(error)) from error
    if not shards:
        raise SystemExit("no hosted benchmark shards matched")
    print(json.dumps({"include": shards}, separators=(",", ":")))


if __name__ == "__main__":
    main()
