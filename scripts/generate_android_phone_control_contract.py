#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
from typing import Any


SCHEMA_VERSION = 2
STATIC_DECLARATION_COUNT = 5
ACTION_CORE_TOOL_COUNT = 10
EXPECTED_LIVE_TOOLS = (
    "act",
    "keep_scrolling",
    "watch",
    "recall_history",
    "end_session",
)
EXPECTED_ACTION_CORE_TOOLS = (
    "run_program",
    "do",
    "batch",
    "open_url",
    "read",
    "look",
    "system",
    "playback",
    "show",
    "search",
)
SHARED_CORE_LIBRARY = "sgt_control_core"
ASSET_PATH = "phone_control/catalog.json"
PROMPT_ASSET_PATH = "phone_control/prompt_core.txt"
AUTHORITY_ASSET_PATH = "phone_control/authority-matrix.json"
ORB_ASSET_PATH = "phone_control/orb.html"
ORB_CONTRACT_ASSET_PATH = "phone_control/orb-contract.json"
PLATFORM_DEVICE_TOKEN = "{{PLATFORM_DEVICE}}"


def _validate_tool_declarations(
    declarations: Any,
    *,
    label: str,
    expected_names: tuple[str, ...],
    require_blocking: bool,
) -> None:
    if not isinstance(declarations, list):
        raise ValueError(f"{label} must be an array")
    if len(declarations) != len(expected_names):
        raise ValueError(
            f"expected {len(expected_names)} {label}, got {len(declarations)}"
        )

    allowed_fields = (
        {"name", "description", "parameters", "behavior"}
        if require_blocking
        else {"name", "description", "parameters"}
    )
    names: set[str] = set()
    for index, declaration in enumerate(declarations):
        if not isinstance(declaration, dict):
            raise ValueError(f"{label} entry {index} must be an object")
        if not set(declaration).issubset(allowed_fields) or not {
            "name",
            "description",
            "parameters",
        }.issubset(declaration):
            raise ValueError(f"{label} entry {index} has unsupported fields")
        if require_blocking and declaration.get("behavior") != "BLOCKING":
            raise ValueError(
                f"{label} entry {index} must declare behavior=BLOCKING"
            )
        name = declaration["name"]
        description = declaration["description"]
        parameters = declaration["parameters"]
        if not isinstance(name, str) or not name:
            raise ValueError(f"{label} entry {index} has no name")
        if name in names:
            raise ValueError(f"duplicate {label} declaration: {name}")
        names.add(name)
        if not isinstance(description, str) or not description.strip():
            raise ValueError(f"{name} has no description")
        if not isinstance(parameters, dict) or parameters.get("type") != "object":
            raise ValueError(f"{name} parameters must be an object schema")
        properties = parameters.get("properties")
        if not isinstance(properties, dict):
            raise ValueError(f"{name} parameters must define properties")
        required = parameters.get("required", [])
        if (
            not isinstance(required, list)
            or not all(isinstance(field, str) for field in required)
            or not set(required).issubset(properties)
        ):
            raise ValueError(f"{name} has invalid required fields")

    if names != set(expected_names):
        raise ValueError(
            f"{label} names mismatch: expected {sorted(expected_names)}, got {sorted(names)}"
        )


def load_catalog(source: Path) -> dict[str, Any]:
    catalog = json.loads(source.read_text(encoding="utf-8"))
    if not isinstance(catalog, dict):
        raise ValueError("Phone Control catalog must be a JSON object")
    if set(catalog) != {
        "schemaVersion",
        "functionDeclarations",
        "actionCoreTools",
    }:
        raise ValueError("Phone Control catalog has unsupported top-level fields")
    if catalog["schemaVersion"] != SCHEMA_VERSION:
        raise ValueError(
            f"Phone Control catalog schema must be {SCHEMA_VERSION}"
        )

    _validate_tool_declarations(
        catalog["functionDeclarations"],
        label="functionDeclarations",
        expected_names=EXPECTED_LIVE_TOOLS,
        require_blocking=True,
    )
    _validate_tool_declarations(
        catalog["actionCoreTools"],
        label="actionCoreTools",
        expected_names=EXPECTED_ACTION_CORE_TOOLS,
        require_blocking=False,
    )
    return catalog


def compact_json(catalog: dict[str, Any]) -> str:
    return json.dumps(catalog, ensure_ascii=False, separators=(",", ":"))


def load_prompt(source: Path) -> str:
    prompt = source.read_text(encoding="utf-8")
    if prompt.count(PLATFORM_DEVICE_TOKEN) != 1:
        raise ValueError("prompt core must contain one platform-device token")
    if not prompt.endswith("\n"):
        raise ValueError("prompt core must end with a newline")
    if "confirm:true" in prompt or "ERR_CONSEQUENTIAL_" in prompt:
        raise ValueError("prompt core must not reintroduce confirmation gating")
    return prompt


def load_authority_matrix(source: Path) -> dict[str, Any]:
    matrix = json.loads(source.read_text(encoding="utf-8"))
    if not isinstance(matrix, dict) or matrix.get("feature") != "phone-control":
        raise ValueError("authority matrix must describe phone-control")
    distribution = matrix.get("distribution")
    if not isinstance(distribution, dict):
        raise ValueError("authority matrix must define distribution parity")
    if set(distribution.get("agentFlavors", [])) != {"play", "full"}:
        raise ValueError("Phone Control must ship in both play and full flavors")
    if (
        distribution.get("behavior") != "identical"
        or distribution.get("catalogAndRuntimeMustMatch") is not True
        or distribution.get("minimumApiLevel") != 29
        or distribution.get("api29WindowDisplayScope") != "default_display_only"
        or distribution.get("api29WindowDisplayIdAccess")
        != "never_call_api_30_accessor"
    ):
        raise ValueError("Phone Control flavor behavior and runtime must stay identical")
    providers = matrix.get("providers")
    routes = matrix.get("routes")
    states = matrix.get("capabilityStates")
    if not isinstance(providers, list) or not providers:
        raise ValueError("authority matrix must define providers")
    if not isinstance(routes, list) or not routes:
        raise ValueError("authority matrix must define routes")
    if not isinstance(states, list) or not states:
        raise ValueError("authority matrix must define capability states")
    provider_ids = [provider.get("id") for provider in providers if isinstance(provider, dict)]
    if len(provider_ids) != len(providers) or any(not value for value in provider_ids):
        raise ValueError("authority providers must have ids")
    if len(set(provider_ids)) != len(provider_ids):
        raise ValueError("authority provider ids must be unique")
    for route in routes:
        if not isinstance(route, dict) or not route.get("capability"):
            raise ValueError("authority routes must name a capability")
        candidates = route.get("providers")
        if not isinstance(candidates, list) or not candidates:
            raise ValueError("authority routes must name providers")
        unknown = set(candidates) - set(provider_ids)
        if unknown:
            raise ValueError(f"authority route references unknown providers: {sorted(unknown)}")
    validate_dual_core_authority(matrix, set(provider_ids))
    validate_surface_semantics(matrix)
    return matrix


def validate_dual_core_authority(
    matrix: dict[str, Any],
    provider_ids: set[str],
) -> None:
    core = matrix.get("sharedThinkingCore")
    if not isinstance(core, dict):
        raise ValueError("authority matrix must define sharedThinkingCore")
    if core.get("library") != SHARED_CORE_LIBRARY:
        raise ValueError(f"sharedThinkingCore.library must be {SHARED_CORE_LIBRARY}")
    if core.get("liveFrontendTools") != list(EXPECTED_LIVE_TOOLS):
        raise ValueError("sharedThinkingCore.liveFrontendTools mismatch")
    if core.get("actionCoreTools") != list(EXPECTED_ACTION_CORE_TOOLS):
        raise ValueError("sharedThinkingCore.actionCoreTools mismatch")
    if core.get("liveFrontendSeesScreen") is not False:
        raise ValueError("Live front-end must not receive screen images")
    if core.get("confirmationPrompts") is not False:
        raise ValueError("confirmation prompts must remain disabled")
    if core.get("requestContractQuorum") is not False:
        raise ValueError("request contract quorum must remain disabled")

    mapping = matrix.get("actionCoreToolMapping")
    if not isinstance(mapping, dict) or set(mapping) != set(EXPECTED_ACTION_CORE_TOOLS):
        raise ValueError("actionCoreToolMapping must cover all 10 Action Core tools")
    for tool_name, entry in mapping.items():
        if not isinstance(entry, dict):
            raise ValueError(f"actionCoreToolMapping[{tool_name}] must be an object")
        mapped_providers = entry.get("providers")
        if not isinstance(mapped_providers, list) or not mapped_providers:
            raise ValueError(f"actionCoreToolMapping[{tool_name}] must list providers")
        unknown = set(mapped_providers) - provider_ids
        if unknown:
            raise ValueError(
                f"actionCoreToolMapping[{tool_name}] references unknown providers: {sorted(unknown)}"
            )

    target_authority = matrix.get("targetEffectAuthority")
    if (
        not isinstance(target_authority, dict)
        or target_authority.get("consequentialRequiresConfirm") is not False
        or target_authority.get("osOwnedConfirmationIsAlwaysUserStep") is not True
    ):
        raise ValueError(
            "targetEffectAuthority must disable consequential confirmation while keeping OS-owned user steps"
        )


def validate_surface_semantics(matrix: dict[str, Any]) -> None:
    surface = matrix.get("surfaceSemantics")
    if not isinstance(surface, dict):
        raise ValueError("authority matrix must define Android surface semantics")
    if surface.get("listWindowsScope") != "current_interactive_surfaces_only":
        raise ValueError("list_windows must be scoped to current interactive surfaces")

    ownership = surface.get("ownership")
    if (
        not isinstance(ownership, dict)
        or ownership.get("controllerOwnedScope")
        != "accessibility_overlay_or_same_package_non_application_window"
        or ownership.get("samePackageApplicationWindow") != "ordinary_targetable_surface"
        or ownership.get("ordinaryToolsBlockControllerOverlay") is not True
    ):
        raise ValueError("controller ownership must exclude ordinary same-package activities")

    token = surface.get("token")
    if not isinstance(token, dict):
        raise ValueError("surface semantics must define observation-bound tokens")
    if (
        token.get("lifetime") != "current_observation_generation"
        or token.get("staleResult") != "stale_target"
        or token.get("staleEffect") != "proven_no_effect"
        or token.get("exactResolutionRequired") is not True
    ):
        raise ValueError("surface tokens must resolve exactly and fail stale with no effect")

    resolution = surface.get("nameResolution")
    if not isinstance(resolution, dict):
        raise ValueError("surface semantics must define exact name resolution")
    if (
        resolution.get("zeroMatches") != "target_not_found"
        or resolution.get("multipleMatches") != "ambiguous_target"
        or resolution.get("firstMatchFallback") is not False
    ):
        raise ValueError("surface name resolution must reject missing or ambiguous matches")

    focus = surface.get("focusWindow")
    text = surface.get("textTargeting")
    navigation = surface.get("systemNavigationKeys")
    stale_recovery = surface.get("staleRecovery")
    invalidation = surface.get("observationInvalidation")
    paste = surface.get("pasteArtifactTargeting")
    minimize = surface.get("minimizeWindow")
    move = surface.get("moveWindow")
    resize = surface.get("resizeWindow")
    visual = surface.get("visualObservation")
    if not all(isinstance(value, dict) for value in (focus, minimize, move, resize)):
        raise ValueError("surface semantics must define every window-tool boundary")
    if focus.get("successPostcondition") != (
        "fresh_observation_proves_requested_package_active_and_focused"
    ):
        raise ValueError("focus_window must require a verified fresh postcondition")
    if (
        not isinstance(text, dict)
        or text.get("tools") != ["type_text", "key_combination"]
        or text.get("target") != "current_surface_token"
        or text.get("nodeIdMayReplaceSurfaceToken") is not False
    ):
        raise ValueError("only explicit text tools use the current surface token")
    if (
        not isinstance(navigation, dict)
        or navigation.get("tool") != "key_combination"
        or navigation.get("target") != "current_surface_token"
        or navigation.get("baselineProvider") != "accessibility"
        or navigation.get("focusedEditorRequired") is not False
        or navigation.get("exactForegroundSurfaceLeaseRequired") is not True
        or navigation.get("foregroundSurfaceScope") != "current_non_controller_platform_window"
        or navigation.get("pointerGeometryRequired") is not False
        or navigation.get("inactiveHigherWindowBlocksDispatch") is not False
        or navigation.get("activeOsOwnedUserStepBlocksDispatch") is not True
        or navigation.get("singleKeyOnly") is not True
        or navigation.get("keys") != [
            "back",
            "home",
            "recents",
            "notifications",
            "quick_settings",
        ]
    ):
        raise ValueError("Android system navigation keys must remain exact Accessibility actions")
    if (
        not isinstance(stale_recovery, dict)
        or stale_recovery.get("automaticTargetRebinding") is not False
        or stale_recovery.get("provenNoEffectReceiptAttachesFreshObservation") is not True
        or stale_recovery.get("attachedObservationContainsCurrentSurfaceTargets") is not True
        or stale_recovery.get("retryUsesOnlyAttachedGeneration") is not True
    ):
        raise ValueError("stale target recovery must attach fresh evidence without rebinding")
    if (
        not isinstance(invalidation, dict)
        or invalidation.get("backgroundVisualCaptureMayReplaceActionLeases") is not False
        or invalidation.get("windowTopologyEventsInvalidateImmediately") is not True
        or invalidation.get(
            "ambientViewClickScrollAndTextEventsInvalidateImmediately"
        ) is not False
        or invalidation.get(
            "ambientViewClickScrollAndTextEventsAdvanceVisualRevision"
        ) is not True
        or invalidation.get("controllerAcceptedMutationInvalidatesImmediately") is not True
        or invalidation.get("semanticOnlyAccessibilityChurnInvalidatesImmediately") is not False
        or invalidation.get("windowContentChangedRetiresSemanticLeases") is not False
        or invalidation.get("windowContentChangedAdvancesVisualRevision") is not True
        or invalidation.get("semanticLeaseSafetyAfterContentChurn")
        != "live_node_path_and_fingerprint_revalidation"
        or invalidation.get("everyMutationRevalidatesLiveTargetFingerprint") is not True
        or invalidation.get("hardEventDuringCaptureResult") != "stale_frame"
        or invalidation.get("staleVisualCaptureRetriesAreBounded") is not True
        or invalidation.get("captureOverlaySuppression")
        != "post_capture_controller_region_mask"
        or invalidation.get("captureOverlayMayMutateLiveView") is not False
        or invalidation.get("captureOverlayMayUpdateWindowManagerLayout") is not False
        or invalidation.get("captureOverlayMaySelfInvalidateGeneration") is not False
    ):
        raise ValueError("observation invalidation must separate leases from visual streaming")
    if (
        not isinstance(paste, dict)
        or paste.get("target") != "fresh_unique_focused_editor"
        or paste.get("surfaceTokenParameter") is not False
        or paste.get("artifactBodyStaysLocal") is not True
    ):
        raise ValueError("paste_artifact must use fresh unique focus without a target parameter")
    if minimize.get("supportedScope") != "sole_active_fullscreen_app":
        raise ValueError("minimize_window must keep its narrow Android scope")
    if any(
        value.get("arbitraryAndroidGeometry") != "unsupported_on_surface"
        for value in (move, resize)
    ):
        raise ValueError("arbitrary Android move/resize must stay unsupported")
    if (
        not isinstance(visual, dict)
        or visual.get("normalFrame") != "current_view_with_numbered_6x5_grid"
        or visual.get("look") != "clean_current_view_frame_for_same_live_model"
        or visual.get("staleResult") != "stale_frame"
        or visual.get("overlayPolicy") != (
            "window_capture_excludes_controller_overlay_and_display_capture_masks_"
            "controller_region_without_live_ui_mutation"
        )
        or visual.get("ambientCaptureMutatesLiveOverlay") is not False
        or visual.get("projectionFallbackWithoutAccessibility")
        != "clean_whole_display_without_semantic_or_coordinate_lease"
        or visual.get("projectionFallbackMayAuthorizeAccessibilityMutation") is not False
        or visual.get("ambientSemanticCaptureAttempts") != 1
        or visual.get("ambientSemanticFailurePolicy")
        != "immediate_projection_only_without_coordinate_lease"
        or visual.get("ambientSemanticFailureCodes")
        != [
            "capability_unavailable",
            "stale_frame",
            "surface_unavailable",
            "surface_unstable",
        ]
        or visual.get("explicitVisualToolStalePolicy")
        != "bounded_retry_then_typed_failure"
    ):
        raise ValueError("visual observations must use exact generation-bound clean/grid frames")


def load_orb_contract(source: Path, renderer_source: Path) -> tuple[dict[str, Any], str]:
    contract = json.loads(source.read_text(encoding="utf-8"))
    renderer = renderer_source.read_bytes().decode("utf-8")
    expected_fields = {
        "schemaVersion",
        "feature",
        "canonicalAsset",
        "androidAsset",
        "invariants",
        "stateLabels",
        "toolStateGroups",
        "defaultToolState",
        "scrollDirectionIcons",
        "captureRoutes",
    }
    if not isinstance(contract, dict) or set(contract) != expected_fields:
        raise ValueError("orb contract has unsupported top-level fields")
    if contract["schemaVersion"] != 6 or contract["feature"] != "phone-control-orb":
        raise ValueError("orb contract identity is invalid")
    if contract["canonicalAsset"] != "src/overlay/computer_control/orb/orb.html":
        raise ValueError("orb contract must point at the Windows canonical renderer")
    if contract["androidAsset"] != ORB_ASSET_PATH:
        raise ValueError("orb contract Android asset path is invalid")

    invariants = contract["invariants"]
    if not isinstance(invariants, dict) or any(value is not True for key, value in invariants.items() if key.startswith("same")):
        raise ValueError("orb renderer parity invariants must remain enabled")
    if invariants.get("captureDoesNotMutateVisibleOverlayWhenWindowCaptureIsAvailable") is not True:
        raise ValueError("window-scoped capture must not mutate the visible orb")
    if invariants.get("captureRegionOwner") != "canonical_renderer_orb_region":
        raise ValueError("capture exclusion must use the canonical renderer region")
    if invariants.get("captureRegionIncludes") != "orb_glow_and_caption":
        raise ValueError("capture exclusion must cover the complete controller visual")
    if invariants.get("interactionRegion") != "orb_touch_shim_only":
        raise ValueError("caption pixels must not consume underlying touches")
    if invariants.get("captionGrowthDoesNotExpandTouchSurface") is not True:
        raise ValueError("caption growth must remain visual-only")
    if invariants.get("allPointerProvidersRelocateBeforeIntersectingDispatch") is not True:
        raise ValueError("every pointer backend must share overlay avoidance")
    if invariants.get("controllerOverlayEventsDoNotInvalidateExternalLeases") is not True:
        raise ValueError("controller windows must not invalidate external leases")
    if invariants.get("freshReceiptPostconditionDoesNotPublishTransientWarning") is not True:
        raise ValueError("fresh receipts must not publish transient reconciliation warnings")
    if invariants.get("unchangedVisualStateDoesNotRerender") is not True:
        raise ValueError("unchanged orb state must not trigger renderer churn")
    if invariants.get("internalOrProviderErrorTextNeverBecomesCaption") is not True:
        raise ValueError("internal failures must remain outside the orb caption")
    if invariants.get("degradedStatePresentation") != (
        "preserve_current_conversation_state"
    ):
        raise ValueError("degraded runtime state must not flash a system-error glyph")
    if invariants.get("degradedStateCaption") != (
        "empty_unless_explicit_user_step_guidance"
    ):
        raise ValueError("degraded captions must contain only explicit user guidance")
    if invariants.get("conversationCaptionOwner") != (
        "current_generation_transcription_only"
    ):
        raise ValueError("orb conversation captions must be generation-correlated")
    audio_reaction = invariants.get("audioReaction")
    if (
        not isinstance(audio_reaction, dict)
        or audio_reaction.get("inputUnit") != "normalized_pcm16_rms"
        or audio_reaction.get("voicedThreshold") != 120 / 32768
        or audio_reaction.get("gain") != 32768 / 4000
        or audio_reaction.get("minimumOutput") != 0.0
        or audio_reaction.get("maximumOutput") != 1.0
        or audio_reaction.get("updateIntervalMs") != 80
        or audio_reaction.get("affectsSemantics") is not False
    ):
        raise ValueError("orb audio reaction must match the Windows PCM16 mapping")
    emotion = invariants.get("respondingPresentation")
    if (
        not isinstance(emotion, dict)
        or emotion.get("icon") != "sentiment_neutral"
        or emotion.get("replyTextSentToClassifier") is not False
        or emotion.get("doesNotBlockSpeechOrTools") is not True
    ):
        raise ValueError("responding presentation must not send reply text to a classifier")
    if "{label:'responding', icon:'sentiment_neutral'" not in renderer:
        raise ValueError("responding state must use the canonical neutral glyph")
    if (
        invariants.get("sameCaptionRenderer") is not True
        or invariants.get("sameIncrementalCaptionMotion") is not True
    ):
        raise ValueError("Android must use the canonical incremental caption renderer")
    if (
        invariants.get("captionFont") != "Google Sans Flex"
        or invariants.get("captionFontReadyBeforeVisible") is not True
        or invariants.get("captionFontPayloadOwner") != "shared_product_font"
    ):
        raise ValueError("orb typography must use the ready shared product font")
    if invariants.get("androidVisualHost") != (
        "trusted_accessibility_overlay_with_non_obscuring_fallback"
    ):
        raise ValueError("Android orb host must preserve touch-through rendering")
    if invariants.get("androidVisualDisplay") != "default_physical_display":
        raise ValueError("Android orb must render on the default physical display")
    if invariants.get("visualOverlayDoesNotConsumeUnderlyingTouches") is not True:
        raise ValueError("Android orb visuals must not consume underlying touches")
    expected_dismiss = {
        "dragDismissOwner": "shared_android_dismiss_bubble",
        "dragDismissTargets": "single_bottom_target",
        "dragDismissCommit": "stop_phone_control_service",
        "dragDismissCancel": "hide_target_and_keep_session",
        "dragDismissCoordinates": "current_raw_pointer",
    }
    if any(invariants.get(key) != value for key, value in expected_dismiss.items()):
        raise ValueError("Android orb drag-dismiss contract is incomplete")

    states = contract["stateLabels"]
    if not isinstance(states, list) or not states or len(states) != len(set(states)):
        raise ValueError("orb state labels must be a unique non-empty array")
    for state in states:
        if not isinstance(state, str) or f"label:'{state}'" not in renderer:
            raise ValueError(f"orb renderer is missing state: {state}")

    groups = contract["toolStateGroups"]
    if not isinstance(groups, dict) or not groups:
        raise ValueError("orb contract must define tool-state groups")
    seen_tools: set[str] = set()
    for state, tools in groups.items():
        if state not in states or not isinstance(tools, list) or not tools:
            raise ValueError(f"invalid orb tool-state group: {state}")
        for tool in tools:
            if not isinstance(tool, str) or not tool or tool in seen_tools:
                raise ValueError(f"duplicate or invalid orb tool mapping: {tool}")
            seen_tools.add(tool)
    required_orb_tools = set(EXPECTED_LIVE_TOOLS) | set(EXPECTED_ACTION_CORE_TOOLS)
    missing_orb_tools = required_orb_tools - seen_tools
    if missing_orb_tools:
        raise ValueError(
            f"orb contract is missing Dual-Core tool mappings: {sorted(missing_orb_tools)}"
        )
    if contract["defaultToolState"] not in states:
        raise ValueError("default orb tool state is not a canonical renderer state")

    direction_icons = contract["scrollDirectionIcons"]
    if not isinstance(direction_icons, dict) or set(direction_icons) != {"up", "down", "left", "right"}:
        raise ValueError("orb scroll directions must cover up, down, left, and right")
    for icon in direction_icons.values():
        if not isinstance(icon, str) or f"{icon}:" not in renderer:
            raise ValueError(f"orb renderer is missing directional icon: {icon}")
    return contract, renderer


def write_if_changed(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists() or path.read_text(encoding="utf-8") != content:
        path.write_text(content, encoding="utf-8", newline="\n")


def write_bytes_if_changed(path: Path, content: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists() or path.read_bytes() != content:
        path.write_bytes(content)


def generate(
    catalog: dict[str, Any],
    prompt: str,
    kotlin_output: Path,
    asset_output: Path,
    prompt_output: Path,
    authority_matrix: dict[str, Any],
    authority_output: Path,
    orb_contract: dict[str, Any],
    orb_renderer: str,
    orb_contract_output: Path,
    orb_output: Path,
) -> None:
    digest = hashlib.sha256(compact_json(catalog).encode("utf-8")).hexdigest()
    prompt_digest = hashlib.sha256(prompt.encode("utf-8")).hexdigest()
    orb_digest = hashlib.sha256(orb_renderer.encode("utf-8")).hexdigest()
    tool_state_arms = []
    for state, tools in orb_contract["toolStateGroups"].items():
        quoted_tools = ", ".join(json.dumps(tool) for tool in tools)
        tool_state_arms.append(f"        {quoted_tools} -> {json.dumps(state)}")
    tool_state_when = "\n".join(tool_state_arms)
    direction_arms = "\n".join(
        f"        {json.dumps(direction)} -> {json.dumps(icon)}"
        for direction, icon in orb_contract["scrollDirectionIcons"].items()
    )
    live_tools_literal = ", ".join(json.dumps(name) for name in EXPECTED_LIVE_TOOLS)
    core_tools_literal = ", ".join(json.dumps(name) for name in EXPECTED_ACTION_CORE_TOOLS)
    kotlin = f"""package dev.screengoated.toolbox.mobile.phonecontrol

// Generated from the Windows-owned Phone Control catalog and prompt core. Do not edit.
internal object GeneratedPhoneControlContract {{
    const val SCHEMA_VERSION = {SCHEMA_VERSION}
    const val STATIC_DECLARATION_COUNT = {STATIC_DECLARATION_COUNT}
    const val ACTION_CORE_TOOL_COUNT = {ACTION_CORE_TOOL_COUNT}
    const val SHARED_CORE_LIBRARY = "{SHARED_CORE_LIBRARY}"
    val LIVE_TOOLS: Set<String> = setOf({live_tools_literal})
    val ACTION_CORE_TOOLS: Set<String> = setOf({core_tools_literal})
    const val CATALOG_SHA256 = "{digest}"
    const val CATALOG_ASSET_PATH = "{ASSET_PATH}"
    const val PROMPT_CORE_SHA256 = "{prompt_digest}"
    const val PROMPT_CORE_ASSET_PATH = "{PROMPT_ASSET_PATH}"
    const val AUTHORITY_MATRIX_ASSET_PATH = "{AUTHORITY_ASSET_PATH}"
    const val ORB_ASSET_PATH = "{ORB_ASSET_PATH}"
    const val ORB_CONTRACT_ASSET_PATH = "{ORB_CONTRACT_ASSET_PATH}"
    const val ORB_SHA256 = "{orb_digest}"
    const val ORB_STATE_IDLE = "idle"
    const val ORB_STATE_THINKING = "thinking"
    const val ORB_STATE_RESPONDING = "responding"
    const val ORB_STATE_DONE = "done"
    const val ORB_STATE_ERROR = "error"
    const val ORB_STATE_SCROLL = "scroll"
    const val PLATFORM_DEVICE_TOKEN = "{PLATFORM_DEVICE_TOKEN}"

    fun orbStateForTool(name: String): String = when (name) {{
{tool_state_when}
        else -> {json.dumps(orb_contract["defaultToolState"])}
    }}

    fun scrollIconForDirection(direction: String?): String = when (direction) {{
{direction_arms}
        else -> {json.dumps(orb_contract["scrollDirectionIcons"]["down"])}
    }}
}}
"""
    asset = json.dumps(catalog, ensure_ascii=False, indent=2) + "\n"
    write_if_changed(kotlin_output, kotlin)
    write_if_changed(asset_output, asset)
    write_if_changed(prompt_output, prompt)
    write_if_changed(
        authority_output,
        json.dumps(authority_matrix, ensure_ascii=False, indent=2) + "\n",
    )
    write_if_changed(
        orb_contract_output,
        json.dumps(orb_contract, ensure_ascii=False, indent=2) + "\n",
    )
    write_bytes_if_changed(orb_output, orb_renderer.encode("utf-8"))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--catalog-source", required=True)
    parser.add_argument("--prompt-source", required=True)
    parser.add_argument("--authority-source", required=True)
    parser.add_argument("--orb-contract-source", required=True)
    parser.add_argument("--orb-source", required=True)
    parser.add_argument("--kotlin-output")
    parser.add_argument("--asset-output")
    parser.add_argument("--prompt-output")
    parser.add_argument("--authority-output")
    parser.add_argument("--orb-contract-output")
    parser.add_argument("--orb-output")
    parser.add_argument("--validate-only", action="store_true")
    args = parser.parse_args()
    outputs = (
        args.kotlin_output,
        args.asset_output,
        args.prompt_output,
        args.authority_output,
        args.orb_contract_output,
        args.orb_output,
    )
    if not args.validate_only and not all(outputs):
        raise SystemExit("all contract outputs are required")

    catalog = load_catalog(Path(args.catalog_source))
    prompt = load_prompt(Path(args.prompt_source))
    authority_matrix = load_authority_matrix(Path(args.authority_source))
    orb_contract, orb_renderer = load_orb_contract(
        Path(args.orb_contract_source),
        Path(args.orb_source),
    )
    if not args.validate_only:
        generate(
            catalog,
            prompt,
            Path(args.kotlin_output),
            Path(args.asset_output),
            Path(args.prompt_output),
            authority_matrix,
            Path(args.authority_output),
            orb_contract,
            orb_renderer,
            Path(args.orb_contract_output),
            Path(args.orb_output),
        )


if __name__ == "__main__":
    main()
