# Live Translate Parity

## Canonical Source
- Windows footer launcher and egui preflight modal: [src/gui/settings_ui/footer.rs](../../src/gui/settings_ui/footer.rs), [src/gui/app/rendering/live_translate.rs](../../src/gui/app/rendering/live_translate.rs)
- Windows entry UI shell: [src/overlay/realtime_html.rs](../../src/overlay/realtime_html.rs)
- Windows realtime HTML styling: [src/overlay/html_components/css_main.rs](../../src/overlay/html_components/css_main.rs)
- Windows realtime HTML behavior: [src/overlay/html_components/js_main.rs](../../src/overlay/html_components/js_main.rs)
- Windows shared realtime state: [src/api/realtime_audio/state.rs](../../src/api/realtime_audio/state.rs)
- Windows transcription loop: [src/api/realtime_audio/transcription.rs](../../src/api/realtime_audio/transcription.rs)
- Windows translation loop: [src/api/realtime_audio/translation.rs](../../src/api/realtime_audio/translation.rs)
- Windows realtime model config: [src/model_config.rs](../../src/model_config.rs)
- Windows realtime overlay state: [src/overlay/realtime_webview/state.rs](../../src/overlay/realtime_webview/state.rs)
- Windows realtime overlay IPC + controls: [src/overlay/realtime_webview/webview.rs](../../src/overlay/realtime_webview/webview.rs)
- Windows app selection popup: [src/overlay/realtime_webview/app_selection/mod.rs](../../src/overlay/realtime_webview/app_selection/mod.rs)
- Windows text chunk UI behavior: [src/overlay/html_components/js_logic.rs](../../src/overlay/html_components/js_logic.rs)
- Windows Gemini Translate stream adapter: [src/api/realtime_audio/s2s/live/continuous.rs](../../src/api/realtime_audio/s2s/live/continuous.rs), [src/api/realtime_audio/s2s/live/lifecycle_adapter.rs](../../src/api/realtime_audio/s2s/live/lifecycle_adapter.rs)
- Android Gemini Translate stream adapter: [GeminiS2sLiveTranslate.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/GeminiS2sLiveTranslate.kt), [GeminiS2sLiveLifecycleAdapter.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/GeminiS2sLiveLifecycleAdapter.kt)
- Cross-platform Gemini Live lifecycle contract: [gemini-live-session.md](gemini-live-session.md)

## Behavior Contract
- Host-driven translation model changes update the current model selector without sending a user-selection event. Cancelling a transcription-model download restores the selected model and its mode-dependent controls from current settings. Shared cases are in `parity-fixtures/live-translate/model-selector-updates.json`.
- A renderer-originated download cancellation is admitted only for its current
  session and renderer at the mutation boundary. A retired session or renderer
  cannot cancel or replace the model of a later session. Shared cases are in
  `parity-fixtures/live-translate/download-cancellation-ownership.json`.
- A session stop or download-cancellation completion belongs to the session
  that initiated it. A delayed completion cannot clear, stop, hide or otherwise
  retire a replacement session. Shared cases are in
  `parity-fixtures/live-translate/session-stop-ownership.json`.
- A native-runtime install and its cancellation retain their own operation
  identity until settlement. Late progress, completion and cancellation results
  cannot alter or release a newer install. Cancelling before an install session
  identifier arrives still cancels that session when it becomes available.
  An already-installed platform result settles without waiting for a session
  event, while preserving any newer operation.
  A later cancellation also withdraws any retry queued during cancellation;
  removal rejects new install requests until removal settles.
  A retry awaiting a platform session reconciliation remains in a waiting state
  until the reconciliation succeeds or reports a new error.
  If the platform start outcome is unknown and no session ID is available,
  cancellation preserves the visible error and the runtime lease.
  A Play status-query result must not overwrite a later listener observation or
  a newer query for the same install session.
  A cancellation failure from an older attempt must not replace the state of a
  newer cancellation attempt for the same session.
  Install requests have independent owners: cancelling a live session releases
  that session's requests without cancelling unrelated or independently requested
  installs; an install may be cancelled when its final requester releases it.
  Shared cases are in `parity-fixtures/live-translate/native-install-ownership.json`.
- Live overlay word-diff tokenization preserves every character and groups
  contiguous whitespace separately from non-whitespace on both platforms. The
  shared cases are in `parity-fixtures/live-translate/word-diff.json`.
- Transcription selector labels come from catalog `realtime_transcription_labels`
  on both platforms, including overlay tooltips and native pickers. Names expose
  model versions without Preview, Streaming, or language suffixes. The S2S mode
  retains `S2S` immediately after `Gemini`.
  Android may append its existing unavailable status to unsupported entries.
- Selector order expresses recommendations: Live Translate 4, older Live
  Translate 3.5, Transcribe Live, S2S 3.8, S2S 3.1, Native Audio 2.5, then any
  on-device choices. Stable `gemini-4-live-translate` became the default on
  2026-12-08; the 3.5 preview rows stay selectable because saved presets keep
  row IDs. Windows ships
  no on-device ASR engine (Qwen3-ASR, Parakeet and Zipformer were removed on
  2026-11-12; see `docs/OFFLINE-ENGINES.md`). Consumers preserve catalog order.
- Catalog `realtime_s2s_model_ids` owns direct speech routing on both platforms
  and their overlays. Gemini S2S 3.1 Flash Live and Gemini S2S 3.8 Live use the
  selected entry's endpoint, independently of the global TTS model. Source text
  comes from input transcription; translated text and speech come from output.
  Existing default selections remain unchanged. Preset input-transcription rows
  retain their transcription-only behavior outside this mini app.
- Native S2S segments are already bounded by local VAD. Their setup disables
  automatic activity detection and each segment sends activityStart, PCM, then
  activityEnd. Dedicated Live Translate retains its own continuous protocol.
- Dedicated transcription uses the same SMART document model as presets; see [preset-audio.md](preset-audio.md) and `parity-fixtures/gemini-transcribe-stream/document.json`. Each final replaces the provider session document, so both panes and the translation source show it once; an edit to earlier text is a transcript rewrite, which resets dependent translation state as any other divergence does. A reconnect keeps earlier text as an immutable base.
- Live Translate is an official mini app, not a preset. Its Windows footer launcher opens an egui preflight modal and its Android launcher remains an app-carousel entry. Neither platform publishes the mini app itself in the unified preset catalog, preset editor, preset wheel, or preset favorites. Dedicated transcription endpoints may also appear independently as Audio models in ordinary presets.
- The preflight surface owns the persistent session choices: audio source, transcription provider/language, target language, translation provider, font size, and global hotkeys. Start/Stop acts on the one Live Translate session identity and never resolves a mutable preset index.
- Windows global app config is the single source of truth for persistent controls shared by the preflight modal and a running overlay. Overlay changes to audio source, transcription provider/language, target language, translation provider, or font size must persist, wake egui, and appear in an already-open or later-reopened preflight modal before that modal can save. Hotkeys remain preflight-owned; pane visibility and TTS runtime controls remain session-only.
- Legacy Windows `preset_realtime_audio_translate` rows are removed from every profile during config migration. Their unique hotkeys are promoted to the global Live Translate hotkey list; obsolete interface values are ignored.
- Transcript is append-only. Incoming Gemini Live transcription chunks are appended to `full_transcript`; they are not treated as full replacements.
- Translation never retranslates the whole transcript. It only works on the untranslated tail starting at `last_committed_pos`.
- Translation request dispatch is interval-gated like Windows. The runtime checks for new translation work on a `1500ms` cadence rather than opening a new provider request on every transcript delta.
- Each translation request snapshots the full untranslated tail with absolute source positions:
  - `source_start = last_committed_pos`
  - `source_end = transcript length at request time`
  - `finalized_source_end = last delimiter within that snapshot, or the same value as source_start when there is no delimiter`
- If the untranslated tail contains a finished sentence delimiter, the provider receives both:
  - a finalized source span that can be committed immediately on success
  - a trailing draft source span that stays provisional
- If no delimiter exists, the request contains only the draft span and translation output stays uncommitted until the force-commit path runs.
- Translation output is split into `committed_translation` and `uncommitted_translation`. Display output is `committed + uncommitted`, mirroring the Windows old/new text split.
- The current draft translation carries its own source range (`uncommitted_source_start`, `uncommitted_source_end`). Force commit applies only to that exact source snapshot; it must not silently consume newer transcript text that arrived after the draft request started.
- Translation requests are pure snapshots. The runtime must not advance `last_processed_len`, clear the previous draft, or move `last_committed_pos` until a validated provider response has been applied successfully.
- Normal finished-span commit records the `(source, translation)` pair in `translation_history`, advances `last_committed_pos` to `finalized_source_end`, and replaces the draft translation with the returned draft patch for the remaining source span.
- Force commit appends the current uncommitted translation to committed output, advances `last_committed_pos` to `uncommitted_source_end`, and records the `(source, translation)` pair in `translation_history`.
- Target-language changes clear `translation_history` and keep the rest of the state aligned with the Windows runtime.
- Target-language changes restart active Gemini S2S sessions so the new target language is applied to the Live setup prompt immediately. Non-S2S text translation can keep running because each request reads the current target language.
- Launcher UI is intentionally minimal on Android, but overlay UI is not. Overlay controls, control placement, text animation, waveform behavior, and per-pane layout must follow the Windows realtime overlay contract rather than a mobile-specific redesign.
- Canonical defaults match Windows config:
  - `audio_source=device`
  - `target_language=Vietnamese`
  - `translation_model=text-llm`
  - `transcription_model=google-gemini-4-live-translate-audio`
  - `font_size=16`
- Realtime overlay contract:
  - Windows has one runtime presentation: the WebView2 compositor. The native egui realtime overlay and its Standard/Minimal selector do not exist; egui remains only the launcher preflight surface.
  - transcription pane header shows the live waveform canvas, not a fake activity stub
  - translation pane has no title text in the header
  - Google Sans Flex, blur/backdrop treatment, chunked text rendering, and bottom-follow autoscroll match the Windows web overlay
  - Android overlay text rendering follows the same Windows `js_logic.rs` contract:
    - `fullText = committed + draft`
    - `previousFullText` is the comparison baseline
    - commit promotion rebuilds `prefix / promoted / suffix` from exact source slices
    - translation-only inline diff animation is allowed, but transcription must not use that path
  - `+` and `-` operate independently per pane at runtime
  - the chevron/header collapse affordance overlays content chrome and must not reserve layout width
  - on Android mobile, pane resizing is done with pinch gestures and there is no visible resize button
  - translation pane exposes Read/TTS, translation model, and language controls
  - transcription pane exposes mic/device source and transcription model controls
  - `device` source remains visible even when Android fulfills it through MediaProjection playback capture internally
  - when realtime Read auto-speed is enabled, the visible speed value reflects the current effective playback speed while realtime TTS is actively speaking, not only the saved base slider setting
  - on Android mobile, the transcription and translation panes are separate top-level overlay windows with independent drag and resize behavior
  - Android pane WebViews follow `parity-fixtures/android-webview-overlays/rendering-contract.json`: their windows own hardware acceleration and the WebViews do not retain continuously invalidated offscreen hardware layers
  - Android mobile keeps the portrait default of transcription on top and translation below, but the panes stay detached after launch
  - dragging either pane into the dismiss bubble must not persist the near-dismiss geometry; reopening should use the last non-dismiss bounds captured during that drag instead of the drag-to-dismiss position
  - on Android mobile, header controls must remain horizontally swipeable when they overflow instead of being truncated
  - runtime header actions (`+/-`, mic/device, language, translation model, transcription model, TTS toggle/modal) must preserve the current horizontal header scroll position instead of snapping back to the start
  - runtime header actions must update the already-loaded WebView through discrete JS bridge calls; they must not trigger a full HTML reload just to reflect changed source/model/language/font settings
  - overlay placeholder text, TTS labels, download modal labels, and overlay control tooltips must come from the active mobile UI language bundle rather than fixed English strings
  - TTS modal labels and download modal button labels must refresh through the live locale bridge without reloading pane HTML
  - Gemini S2S-specific translation-model, target-language, direct-speech, and locked-TTS tooltips must come from the active mobile UI language bundle and update without HTML reload
  - when the mobile UI language changes, the overlay chrome must refresh to the new locale on the current session through discrete JS locale updates instead of waiting for a full app restart
  - mobile UI language changes must not force a full pane HTML reload just to swap strings
  - if the translation pane is hidden, mobile must skip opening new translation requests just like Windows skips work when translation visibility is off
- Realtime control contract:
  - translation providers must expose exactly two ids: `text-llm` and `google-gtx`
  - `text-llm` walks the effective centralized `text_to_text` priority chain at
    translate time, including signed Live-feed interleaving when enabled. Gemini,
    Gemini Live, Groq, and NVIDIA are supported HTTP backends; each uses its
    shared provider toggle, key, API model name, reasoning policy, request timing,
    usage accounting, and structured patch validation rather than realtime-only
    constants or a provider-local priority list.
  - each non-streaming `text-llm` attempt uses the shared structural whole-call
    budget derived from encoded request size and endpoint output allowance,
    clamped to one through fifteen minutes. Benchmark latency never defines that
    budget. Attempts retain shared circuit/provider preflight and usage-header
    accounting. Cancellation propagates immediately; it is never converted into
    another model attempt.
  - Android `text-llm` must reuse the same provider enabled/key availability checks as the preset retry chain before attempting a provider in the priority chain
  - `google-gtx` keeps the unofficial Google Translate endpoint and stays available without a key
  - Windows transcription providers are the catalog's `realtime_transcription_options.windows` list, in catalog order; every entry is a cloud selector
  - Android transcription providers are the catalog's `realtime_transcription_options.android` list. Android ships no on-device ASR engine (Moonshine, Zipformer and Parakeet were removed on 2026-11-12; see `docs/OFFLINE-ENGINES.md`), so any listed selector with an `on_device_engine` stays visible as unavailable
  - Legacy `gemini-live-s2s` remains a persisted-setting compatibility alias for the default Live Translate row; it is not a visible picker entry.
  - Every row whose endpoint uses the `live-translate` protocol is a Live Translate selector. Both overlays receive that list as `liveTranslateModelIds` (catalog default first) and never compare against a literal row ID; the S2S runtime sends the selected row's own endpoint.
  - Android may mark a selector it cannot run unavailable, but must not hide it, enable it in the picker, or pretend it is active
  - Offline-engine routing, the Gemini-key gate, and the unavailable state come from `realtime_transcription_engines` in `catalog/model_catalog.json` (`on_device_engine`, `platforms`), never from id prefixes; an engine a platform does not implement reports unavailable instead of asking for a key
- Gemini S2S hides the translation model selector and read-locks TTS on both platforms; the controller/state boundary still rejects translation-model changes while S2S is active.
- Transcription language controls that are disabled because the active transcription model owns or auto-detects the source language are hidden rather than shown as grayed-out chrome.
- While Gemini S2S is active, translation model changes are rejected at the controller/state boundary, not only hidden in the visible UI.
- While Gemini S2S is active, TTS disable requests are rejected at the controller/state boundary, not only hidden in the visible UI.
- Gemini S2S segmenting uses adaptive VAD on both platforms: Gemini empty-audio feedback increases VAD strictness, healthy segments relax it, and backlog pressure can raise the minimum speech confidence to avoid queuing non-speech audio.
- Gemini S2S ordered playback skips stale pending segments that block later ready audio, using a longer grace period when input/output text has already arrived for that segment.
- Gemini S2S first-audio retry and hard hedge timeouts scale with source audio length on both platforms, using the Windows grouped timeout formulas.
- Gemini S2S display preserves the full accumulated source and target transcript on both platforms; it must not trim the committed display to only a recent window.
- Gemini Translate continuous sockets execute the shared Gemini Live lifecycle reducer on both platforms: setup acknowledgement gates media and replay, recoverable socket failures schedule one generation-safe reconnect, bounded jitter/backoff resets only after meaningful server activity, server-idle recovery requires both elapsed silence and outbound chunk count, and long-lived sockets rotate only during a quiet safe gap. Health logs retain socket age / server idle / input idle / reconnect attempt counters.
- Gemini Transcribe uses the dedicated `gemini-3.5-transcribe-live` endpoint on both platforms. Its setup requests text responses, automatic language detection, `SMART` transcription, session resumption, and the current normalized custom vocabulary, then continuously sends 16 kHz PCM in approximately 100 ms chunks only after setup acknowledgement. Healthy dedicated sessions must not inherit the legacy periodic silence injection or accelerated replay cycle. Its hybrid VAD keeps server automatic activity detection enabled while local speech-end detection sends exactly one `audioStreamEnd` after the shared trailing-audio/end-silence boundary, then rearms on the next speech turn. `interimInputTranscription` replaces the current draft hypothesis for immediate display; only authoritative `inputTranscription` finalizes and appends a transcription segment. Interim revisions must never be appended as duplicate transcript history. Translation segmentation may commit through the latest of the authoritative server-final boundary or a complete sentence delimiter in the current hypothesis, and the normal bounded silence fallback may flush a stable translated draft. The transcription pane's committed styling follows the furthest server-final or successfully translated source boundary and must not reset to all-draft styling when a later non-diverging interim arrives. A later interim correction before an already translated boundary must use the shared rollback path for both translation state and transcription styling. Dedicated sockets rotate before the endpoint's ten-minute limit and react to `goAway`; reconnects replay captured audio, retain the local transcript, and use the latest resumable handle when available. The transcription-pane vocabulary button uses the downloaded `dictionary` Material Symbol and is visible only for Gemini Transcribe. It opens a nonblocking, compact single-row pill editor; Enter/comma/multiline paste or the Material add pill immediately saves deduplicated terms, while Backspace or a pill's Material close button immediately removes and saves a term. Overflow scrolls horizontally rather than increasing the window height. The persisted normalized list is restored across app and Live Translate sessions. Each real list change performs a controlled reconnect because setup configuration cannot change on an open socket; backdrop/Escape only close the editor and never discard already-saved changes.
- Ordinary continuous-audio presets that select the same endpoint reuse its
  dedicated setup and transcript semantics. Provisional corrections may update
  visible progress; history and continuous auto-paste share bounded delivered
  segments, including at finalization. Presets reuse the shared hybrid speech-end reducer, finalizing successive
  turns while recording remains open as specified in [preset-audio.md](preset-audio.md).
  The remembered dictionary is shared with Live Translate and is read
  before each preset session. The unary `gemini-3.5-transcribe` sibling uses
  audio-only `generateContent` with automatic language detection, Smart mode,
  and the same dictionary; it does not pretend its completed response is a Live
  stream.
- Continuous Live Translate delivers content before applying an interruption from the same server frame. Playback admission is interruption-generation-safe: once stop completes, a previously dequeued stale audio chunk cannot restart output. Gemini Live tool effects are unsupported and must fail the session clearly rather than log and continue.
- TTS Read behavior is part of the canonical overlay surface and must not be omitted from the control model
- The enabled Read state belongs to the runtime, not to button styling or playback-job status. Selecting or starting a direct-speech model forces that runtime state on; switching back to a text-transcription model preserves it. Transcript, translation, speed, and renderer-recovery updates must render the same state without turning Read off. A new non-direct session starts with the normal platform preference. The shared [Read-state fixture](../../parity-fixtures/live-translate/read-state.json) covers these transitions.
- Android mobile uses a native overlay language picker window instead of relying on the embedded WebView `<select>` popup, because the control must remain usable inside detached overlay windows.

## Failure And Recovery
- Missing BYOK key blocks session start.
- Stop preserves the latest display state in memory until the next session start resets it.
- Source/model/S2S-language restarts freeze the current transcript as visible prefix text and start the new capture with fresh translation state; the frozen prefix remains visible/copyable but is never reprocessed for translation.
- Overlay lifetime is not tied to a transient provider failure. Recoverable transcription, translation, TTS, or capture failures must not silently close the floating overlay.
- On Windows, an active microphone capture follows a change to the concrete endpoint selected by the communications-default policy and its general-default fallback. A failed endpoint lookup alone does not imply a change; a retired capture cannot restart a replacement session. Android microphone routing remains controlled by Android's audio platform and does not yet implement this Windows endpoint-monitor contract.
- On Windows, `device` source plus realtime Read/TTS requires per-app capture when TTS is enabled. If no app is selected, the app selector must reopen instead of starting Gemini Live with no capture stream; cancelling selection exits that capture attempt cleanly rather than running a dead zero-audio session.
- Translation failure must follow the Windows model fallback contract:
  - `text-llm -> google-gtx` (after the LLM chain has been exhausted internally)
  - `google-gtx -> text-llm`
- The alternate provider is chosen only for the current request. Success or failure never changes the saved provider or selector; the next request starts with the user's selected provider. Only an explicit user selection changes that preference. Shared cases are in `parity-fixtures/live-translate/translation-request-identity.json`.
- LLM chain iteration inside `text-llm` is the first-line fallback; the top-level `text-llm <-> google-gtx` toggle is only used when the LLM chain produces no usable result at all.
- When every translation provider fails one current request (the selected provider, including its whole LLM chain, and the alternate), both platforms show the most actionable cause any of them met, worded by the shared failure classifier and titled with the localized Live Translate name, once per failure kind per session. A model passed over only because it has no key is not a failure. A failure the alternate recovers stays quiet, a provider that answers with a patch the state rejects leaves nothing to report, and a stale or cancelled request reports nothing. While Windows cools down a repeatedly failing selected provider, that provider's last failure stands for the selected route. Windows: `translation/unrecovered.rs`, `user_failure::OncePerCause`; Android: `TranslationProvidersFailed`, `OncePerCause`.
- Provider IDs are stable, but the backing API model names always resolve through the shared model catalog rather than scattered raw strings.
- Translation failure must not silently fall back to whole-transcript translation.
- Translation failure or empty/no-op output must leave `last_processed_len` unchanged so the same source snapshot is retried on the next interval.
- A provider response only counts as successful after the current state accepts the exact source snapshot. Rejected/stale responses must not update metrics, commit fallback model switches, or advance the adaptive success cadence.
- If the selected provider returns a response that the exact source-snapshot state rejects while the request remains current, the runtime may try the alternate top-level provider for that same snapshot; it is still a failure unless one provider response is accepted by state. A stale or canceled request is discarded without trying the alternate or increasing the failure cadence.
- Translation cadence is latency-adaptive on top of the `1500ms` base interval. Slower providers stretch the next request interval upward, but success/failure must never skip source ranges.
- Timeout gating matches the Windows Gemini path:
  - user silence threshold: `800ms`
  - AI silence threshold: `1000ms`
  - minimum pending source length for force commit: `10` characters
- Force commit primes the next translation pass immediately by rewinding the adaptive interval timer, so newly committed draft text does not wait for the previous provider latency window.

## Fixtures
- Windows microphone endpoint monitoring cases: [parity-fixtures/live-translate/microphone-endpoint.json](../../parity-fixtures/live-translate/microphone-endpoint.json).
- Translation responses and provider fallback remain bound to the source text captured by their request. Appending later source is allowed; correcting or removing any requested text invalidates the old response. A correction to previously processed source schedules another translation even when its length is unchanged.
- Shared translation request identity fixture: [parity-fixtures/live-translate/translation-request-identity.json](../../parity-fixtures/live-translate/translation-request-identity.json)
- Transcript correction boundaries preserve complete Unicode scalar values on both platforms.
- Read tracks committed text by identity as well as position. A clear or replacement retires old queued speech and starts reading the new committed text; append-only updates read only the added suffix. A translation revision preserves reset identity when a clear and its replacement are observed together.
- Hiding or disabling Read retires its own speech without stopping other speech owners. An explicit global Stop still stops all speech.
- Translation responses must match both the exact requested source range and its request revision; a reset or a change to source, transcription setup, target language, or translation model retires in-flight requests even when identical text reappears. A stale or canceled request must not trigger a fallback provider call, and fallback must not overwrite a later user model choice.
- A target-language or text translation-model change retries any already-processed untranslated tail using the new choice, without retranslating the committed source history. Non-S2S transcription continues without restarting.
- Shared target-change fixture: [parity-fixtures/live-translate/target-change.json](../../parity-fixtures/live-translate/target-change.json)
- When authoritative transcription finality advances within a requested source range, a response based on the earlier boundary is stale. Previously processed draft text is translated again when it becomes final; finality beyond an already finalized request does not invalidate that request.
- The normal silence-driven force-commit threshold measures the pending source in UTF-8 bytes, matching the Windows source boundary contract.
- Direct speech discards audio produced for an earlier visibility or session generation. Hiding stops its buffered playback; showing resumes with current speech only.
- Windows and Android reconnect continuous direct speech after a hidden interval to prevent delayed provider audio from the prior connection from playing. Segmented speech retires stale audio independently of its transcript.
- Shared direct-speech generation fixture: [parity-fixtures/live-translate/direct-speech-generation.json](../../parity-fixtures/live-translate/direct-speech-generation.json)
- Shared Read cursor fixture: [parity-fixtures/live-translate/read-cursor.json](../../parity-fixtures/live-translate/read-cursor.json)
- Shared fixtures: [parity-fixtures/live-translate/state-machine.json](../../parity-fixtures/live-translate/state-machine.json)
- Shared overlay fixture: [parity-fixtures/live-translate/overlay-bootstrap.json](../../parity-fixtures/live-translate/overlay-bootstrap.json)
- Shared Android WebView rendering fixture: [parity-fixtures/android-webview-overlays/rendering-contract.json](../../parity-fixtures/android-webview-overlays/rendering-contract.json)
- Shared Gemini Live connection/recovery fixture: [parity-fixtures/gemini-live-session/lifecycle.json](../../parity-fixtures/gemini-live-session/lifecycle.json)
- Shared Gemini Transcribe setup fixture: [parity-fixtures/gemini-transcribe-setup/live-transcribe.json](../../parity-fixtures/gemini-transcribe-setup/live-transcribe.json)
- Shared Gemini Transcribe interim/final stream fixture: [parity-fixtures/gemini-transcribe-stream/events.json](../../parity-fixtures/gemini-transcribe-stream/events.json)
- Shared Gemini Transcribe lifecycle fixture: [parity-fixtures/gemini-transcribe-lifecycle/contract.json](../../parity-fixtures/gemini-transcribe-lifecycle/contract.json)
- Kotlin parity tests must consume the shared fixture file.
- Rust parity tests must consume the same shared fixture file or validate the same state transitions against `RealtimeState`.

## Deviations
- None for the live-translate state machine.
- Android launcher UI surfaces BYOK entry, a session power button, and a Windows-style global TTS settings modal trigger. Android uses its existing app-carousel presentation instead of the Windows egui preflight modal, and must not duplicate Live Translate in the preset catalog. The launcher should not replace the TTS modal with a simplified realtime Read settings card.
- The Android launcher `Voice Settings` modal follows the Windows global TTS settings structure:
  - method radio row for Gemini Live, Edge TTS, and Google Translate
  - Gemini section with reading speed, per-language accent conditions, and the Gemini voice grid
  - Google Translate section with the simplified speed-only controls
  - Edge section with pitch, rate, volume, and per-language voice routing entries
- Android target-language choices must use the same ISO-639-1-backed full language list contract as Windows.
- Android launcher does not expose overlay/source/language controls; those live in the overlay itself.
- Android surfaces any catalog selector it cannot run as unavailable; it remains visible and never fakes active transcription. Android has no on-device ASR runtime, model download, or download-progress modal in the overlay.
- Android keeps the Windows glass/tint look and animated blur/mask text appearance. Mobile-specific performance work must preserve the same visible effect rather than swapping in a different animation.
- Android uses a native overlay language picker window for the target-language control while keeping the same ISO-639-1-backed language list and selected-language semantics as Windows.
- Android native overlay pickers used by live translate must use the active mobile UI language bundle for visible picker chrome such as search hints.
- Android overlay windows stay non-focusable during normal operation. The transcription pane temporarily enters a focusable, IME-capable text-entry state while the custom-vocabulary editor is open, then restores the non-focusable flags as soon as backdrop/Escape closes it or the pane hides.
- Android routes its own TTS through non-capturable audio attributes and disables playback capture for the app in the manifest, so mobile does not expose the Windows app-selection/per-app-capture UI or the Windows no-selected-app selector recovery path. This is the approved mobile deviation for avoiding TTS feedback in `device` mode.
- Android realtime Read setting changes must apply to the remaining unread committed text without dropping it. Volume/speed changes must not stay stuck behind already queued stale utterances.
- Android requests transient ducking audio focus while realtime Read is actively speaking so competing app audio is pushed down under TTS. This improves audibility but still depends on the foreground app honoring audio focus.

## Playback stream finalization

The shared cases in `parity-fixtures/live-translate/wsola-finalization.json` cover
the Windows and Android pitch-preserving audio stretcher. Finishing a stream
emits its buffered tail exactly once, including audio shorter than a frame;
canceling discards the buffer. Switching to normal speed preserves buffered
audio before new samples. Audio playback must enqueue the tail before a normal
drain, and cancellation must discard it.
Grouped playback finishes the current tail before waiting for a following
segment that has no audio ready. Android admits bounded nonblocking writes under
session ownership, so cancellation waits for an already admitted effect and
rejects later effects. Write and drain failures terminate playback as failures.
