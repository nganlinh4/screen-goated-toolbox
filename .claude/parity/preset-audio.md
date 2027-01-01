# Preset Audio Parity

## Canonical Source
- Windows audio preset defaults: [catalog/presets.json](../../catalog/presets.json)
- Windows audio preset hotkey/runtime entry: [src/hotkey/processor.rs](../../src/hotkey/processor.rs)
- Windows recording overlay shell: [src/overlay/recording/mod.rs](../../src/overlay/recording/mod.rs)
- Windows recording window/messages: [src/overlay/recording/window.rs](../../src/overlay/recording/window.rs), [src/overlay/recording/messages.rs](../../src/overlay/recording/messages.rs)
- Windows recording WebView template: [src/overlay/recording/ui.rs](../../src/overlay/recording/ui.rs)
- Windows record-then-process runtime: [src/api/audio/recording.rs](../../src/api/audio/recording.rs)
- Windows audio provider routing: [src/api/audio/transcription.rs](../../src/api/audio/transcription.rs), [src/api/audio/gemini_live.rs](../../src/api/audio/gemini_live.rs)
- Windows audio result/media templates: [src/overlay/process/pipeline.rs](../../src/overlay/process/pipeline.rs), [src/overlay/process/chain/templates.rs](../../src/overlay/process/chain/templates.rs)
- Windows automatic insertion owner: [streaming_paste.rs](../../src/overlay/utils/streaming_paste.rs), [policy.rs](../../src/overlay/utils/streaming_paste/policy.rs), [editor.rs](../../src/overlay/utils/streaming_paste/editor.rs)
- Android ownership reducer and platform shim: [ProvisionalPasteSession.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/preset/ProvisionalPasteSession.kt), [AccessibilityProvisionalPasteTarget.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/preset/AccessibilityProvisionalPasteTarget.kt)

## Behavior Contract
- Upload a finished recording as lossless FLAC (`audio.flac`, `audio/flac`), to Groq
  as the multipart file and to Gemini inline. Both platforms write the same bytes,
  fixed by [flac-encoding.json](../../parity-fixtures/preset-system/flac-encoding.json).
  Sound that FLAC cannot make smaller is sent as its WAV.
  Requests must keep every sample and the language routing without
  creating an extra disk copy. The Android capture spool belongs to the
  session and is deleted on close, including on process exit.
- Gemini REST completion accepts both ordinary `parts[].text` and structured
  `parts[].audioTranscription.text`, in part order. Both platforms validate a
  successful completion before accepting a unary result; truncated, blocked,
  malformed or empty output remains a failure. The shared cases live in
  `parity-fixtures/preset-system/gemini-completion.json`. Dedicated batch input
  keeps `audioTranscriptionConfig` on the unary endpoint rather than forcing SSE,
  and does not attach ordinary text-generation thinking controls.
- Input transcription, translation to the selected language, and custom-prompt
  audio remain distinct operations even when their catalog rows share an endpoint.
  A translation endpoint alone cannot identify the requested operation: its
  input-transcription row must not acquire a translation target. The catalog's
  speech-output capability distinguishes that endpoint's translation row.
- Windows input-only recording streaming admits only prompt-free transcription.
  Translation records the complete audio before using the target-aware request;
  custom-prompt audio retains its resolved prompt. The routing cases are in
  [live-audio-routing.json](../../parity-fixtures/preset-system/live-audio-routing.json).
  Android's finite request parity and real capture/provider acceptance for this
  contract remain unverified; do not infer them from Windows routing tests.
- Recorded native Live audio uses manual activity boundaries around the complete
  recording, independent of upload speed. Continuous capture keeps its existing
  automatic/hybrid VAD. Dedicated transcription and translation protocols retain
  their own session rules.
- A finished recording is sent to a Live model as fast as the connection takes
  it; Android keeps at most 1 MiB waiting, because OkHttp closes a socket that
  has 16 MiB queued. The endpoint's protocol decides when the reply is complete:
  a `native-audio` endpoint hears everything first, so its first answer marks
  the end; a `live-translate` endpoint, also when it only transcribes, answers
  while it listens and is done two seconds after its last transcript or usage
  report. Both stop at 15 seconds plus one and a half times the recording.
  Models stay quiet through pauses, so silence never marks the end. Shared
  cases: [live-recording-end.json](../../parity-fixtures/preset-system/live-recording-end.json).
- A `live-translate` endpoint trails a few seconds behind the sound. Five
  seconds of silence follow the last sound of a finished recording and of a
  stopped dictation; without them the last words never arrive.
- `gemini-3.5-transcribe-live` listens to live speech only. A finished recording
  goes to its batch sibling `gemini-3.5-transcribe` without the prompt.
- `live-translate` and `live-transcribe` endpoints refuse the whole setup over
  `mediaResolution`; both setup builders leave it out for them.
- Dedicated SMART transcription follows the provider's document model (`gemini-3.5-transcribe-live`, verified against captured frames in `parity-fixtures/gemini-transcribe-stream/document.json`): every final is the complete, possibly edited text of the provider session so far (self-corrections, disfluency cleanup and voice edits such as "change park to beach" are applied by the provider), and interims preview only the phrase being spoken. Delivery keeps that session document plus the current phrase as one revisable draft; destinations replace it as a whole until stop commits it once. No client overlap, carryover or replay heuristics and no revision budget remain: the provider owns corrections. A reconnect or rotation starts an empty provider document (no resumable handle is issued for this model); the text so far becomes an immutable base and is committed to the destination, and only an exact carried-over prefix is treated as a resumed document. Destination routing confines provider edits to text still owned by the current destination; text already left in an earlier destination or frozen by the user's own input is never rewritten.
- Dedicated live transcription uses `SMART` across presets and Live Translate on Windows and Android. It requests readable cleanup and formatting; interim hypotheses can still change. File transcription remains unchanged.
- The device-audio preset with stable ID `preset_transcribe_english_offline` is named `Chép liên tục` / `Continuous transcription` / `연속 받아쓰기`. It uses the catalog-owned continuous audio model, automatic paste, automatic input language, and manual stop. The stable ID preserves existing shortcuts and favorites; saved custom model choices remain overrides.
- Windows verified replacement accepts any text-range provider with positive writable capability, including document controls. Revisions preserve the common scalar prefix and select only the changed suffix using actual provider endpoints. The provider must confirm the exact range and resulting text; no control-type or application-name rule determines editability.
- Shared microphone activity uses a bounded noise-relative RMS threshold (0.001–0.015), not a fixed minimum loudness. Canonical reducer: `src/api/audio/activity.rs`; shared cases: `parity-fixtures/preset-system/microphone-activity.json`. It estimates activity, not linguistic speech, and never modifies sample gain. Auto-stop timing remains unchanged. Streaming audio attachments are omitted completely after ten minutes; transcription continues without a misleading partial audio attachment. Pending capture audio retains at most sixty seconds and reports discarded samples.
- Android audio presets launch from the bubble runtime, not from the main inspector screen.
- The shared text-input `mic` button and result-canvas `mic` action both launch the canonical `preset_transcribe` preset, matching Windows.
- Record-then-process audio presets use a dedicated recording session with Windows-style toggle semantics:
  - first launch starts capture
  - launching the same preset again while recording stops and submits
  - launching it again while processing aborts/closes
- Record sessions respect the Windows RMS/auto-stop thresholds:
  - warmup threshold `0.001`
  - auto-stop activity strictly above RMS `0.015`, independent of permissive live-transcription activity; steady quieter background cannot reset the silence timer. Audio below this threshold is still captured, but cannot arm auto-stop by itself.
  - silence cutoff `800ms`
  - minimum speech window `2000ms`
- Built-in mic presets intended for one-shot speech capture keep `auto_stop_recording` aligned with the Windows defaults. This includes `preset_transcribe`, `preset_fix_pronunciation`, `preset_transcribe_retranslate`, `preset_quick_ai_question`, `preset_voice_search`, and `preset_quick_record`.
- Android recording UI uses the generated Windows recording WebView template from `src/overlay/recording/ui.rs`; Android-only code is limited to the bridge prelude, touch-drag shim, and runtime token substitution.
- The recording window is 280×70 CSS pixels on every screen, on Windows and Android (`src/overlay/recording/layout.rs`, `css_size` in `parity-fixtures/preset-system/audio-runtime.json`). It never follows the shape or resolution of the screen. Long text gets narrower letters, and only then slightly smaller ones. On a display too small for it, Windows scales the whole window down; Android, whose screens are all wide enough, only limits its width.
- The recording page posts its messages as objects. The Android bridge passes objects on as JSON text, and the session reads `cancel`, `pause_toggle`, `ready` and `dragAudioWindow` by their `type`.
- Audio-only input-adapter presets such as `preset_quick_record` and `preset_record_device` open the Windows-style audio-player result document rather than a text placeholder.
- Audio result/media documents stay under the normal result-window runtime and preserve the Windows media markers and raw-html bridge contract.
- The canonical `preset_transcribe` audio block should keep a generic transcription prompt in the default graph so alternate supported audio models inherit an instruction even though Whisper remains the default model.
- `gemini-live-audio` streams partial transcript updates during capture and hand the final transcript into the first Android `AUDIO` block without forcing a second full transcription pass.
- When a streamed audio preset has `autoPaste = true`, Android incrementally injects transcript deltas into the currently focused editable target during capture and suppresses the final preset-level auto-paste to avoid double insertion.
- `autoPaste` is the sole automatic insertion switch, independent of preset name. Non-streaming models retain completed-result paste. Append-only streams append deltas; revisable streams can replace a session-owned provisional tail only in a verified editable destination. This policy does not change Live Translate's owned preview surface.
- Provisional replacement requires a bound focused non-password target, a collapsed caret, and exact expected surrounding text. Before and after every mutation, verify identity, focus, text and caret. Never erase by an unverified backspace count, force focus, overwrite a user selection, or use the clipboard. Finalized text replaces the current provisional tail once and becomes immutable. A frame containing both interim and final consumes the final only. Unsupported replacement capabilities use committed-only insertion if a safe append target exists; an unidentifiable or protected target receives no automatic output.
- Ownership loss or uncertain insertion suspends all further writes for that session, including final fallback; replaying a full result could duplicate or corrupt existing text. Pending interim updates may coalesce, but final segments retain order. Streaming control characters become spaces; no streaming output injects Enter or execution controls. Normal stop drains authoritative finals, then removes only a still-verifiably-owned provisional remainder. Abort discards queued output and attempts only verified provisional cleanup. Stale generations cannot write into a newer session. History/result handoff must not paste streamed output again.
- Dedicated live-transcription presets retain the shared hybrid speech-boundary lifecycle: after a real speech turn and the shared silence boundary, send one `audioStreamEnd` without stopping capture or closing the socket, then rearm on the next speech. This is separate from provisional destination rendering.
- Windows preset dictation follows the realtime dedicated-session rotation in `src/api/gemini_transcribe.rs`: a dedicated live-transcription session reconnects at once on `goAway` and, at a speech gap, after `ROTATE_AT`; the newest resumable handle is offered only on the first reconnect attempt, and a rejected handle falls back to a fresh session instead of ending dictation. Other Live models keep their connection until it fails. Connection setup (DNS, TCP, TLS and upgrade) is bounded by one deadline and stops on Stop/Abort.
- Pending delivery is bounded to 128 events / 128 KiB UTF-8. Editable snapshots are bounded to 262,144 UTF-16 units and one insertion to 16,384 UTF-16 units. Exceeding a safety bound never triggers an unverified full-result paste.
- Realtime audio is not a preset operation. Live Translate is launched only through its official mini-app entry, while audio presets remain record-then-process workflows.
- Device-audio presets use inline permission/MediaProjection handoff through the app, then resume the pending preset launch automatically.
- The bubble host must temporarily promote itself into `microphone` or `mediaProjection` foreground-service mode before starting preset audio capture, then restore normal bubble mode after stop/cancel/failure.

## Failure And Recovery
- Missing `RECORD_AUDIO` permission or missing MediaProjection consent must route through the app permission flow instead of leaving the preset on a placeholder toast.
- Missing provider keys should surface as execution errors on the preset result path rather than crashing the bubble runtime.
- Capture failures must retain the concrete error detail for logging instead of collapsing everything into a generic preset toast.
- Preset auto-speak uses the dedicated auto-speak TTS consumer and retries one first-use playback failure before surfacing a user-visible error.
- Gemma 4 is not currently an audio-input model family in this app; do not expose it in audio transcription pickers or routing paths.

## Fixtures
- Shared fixture: [parity-fixtures/preset-system/audio-runtime.json](../../parity-fixtures/preset-system/audio-runtime.json)
- Streaming typing examples (SMART session draft, committed once at stop): [parity-fixtures/preset-system/streaming-typing.json](../../parity-fixtures/preset-system/streaming-typing.json)
- Owned provisional insertion examples: [parity-fixtures/preset-system/provisional-paste.json](../../parity-fixtures/preset-system/provisional-paste.json)

## Deviations
- An empty Android editable field with both selection endpoints unavailable has the unique collapsed caret at zero. Nonempty fields with unknown selection remain ineligible; all writes still require exact postcondition verification.
- Android routes ongoing dictation across verified editable destinations with the shared destination-routing fixture. Each destination owns only its provisional suffix. A replacement target must retain its identity and snapshot through 500 ms of settling. Pending hypotheses coalesce, finals retain order, uncertain effects are never replayed, and cancellation closes the generation before another recording can bind.
- Whisper input language is selected from `catalog/whisper-languages.json` on both platforms. Endpoint metadata opts into that catalog. `input_language` persists on the audio block; automatic, blank, or unsupported values omit the multipart language field. Android generates its choices from the same source and passes the normalized hint through audio execution.
- Windows verified replacement requires a reversible collapsed-caret selection probe when a neighboring position exists. Display-only text ranges use keyboard delivery instead; uncertain restoration excludes fallback. Text state that cannot be verified in place (a user selection, multiple selections, a non-caret empty selection, or provider ranges that do not compose the document, as in Chrome's address bar) also uses keyboard delivery, as do terminal screen buffers (Windows Terminal `TermControl`, console `ConsoleWindowClass`), whose accessibility text is the redrawn screen rather than the shell or TUI input line, which types over a selection like ordinary typing. Only a wrong or protected target (foreground or focus identity change, disabled control, password field) receives no output. Replacement ranges are resolved backwards from the caret and must match the exact owned suffix, including when widening across a provider character boundary.
- Windows destination ownership is shorter-lived than the recording session. Actual focus changes or verified text/caret mismatches abandon the old provisional tail without cleanup. After 250 ms of stable foreground, a captured destination must remain valid for another 250 ms before binding resumes, without waiting for a provider final. If identity, enabled state, or ownership changes during this candidate check, pending speech remains queued for the next candidate. Pending interims coalesce and finals retain order through rebinding. The last accepted source prefix stays in the old destination; only the continuing tail is routed to the new destination. The split follows the last surviving word or symbol before it (shared prefix/suffix plus a longest common subsequence of the changed words; whitespace never anchors), so rewording earlier speech while the tail grows never replays delivered text. Only words replaced right at the split are delivered again in the new destination, which may leave an older fragment in the old editor. A normal drain can deliver queued finals to the current destination within its existing deadline. Abort, expired workers, and superseded sessions never rebind. A pre-mutation target change retains the unwritten update for rebinding. An uncertain mutation is never replayed or claimed delivered; its attempted source span becomes the routing boundary, and later speech continues without waiting for final. Shared Windows routing examples: `parity-fixtures/preset-system/destination-routing.json`. Android follows the same destination-scoped ownership with a 500 ms stable-target check.
- Windows verified (UIA) targets have no global keyboard/mouse input watcher or input-epoch cancellation. Ordinary input, scrolling and zooming do not suspend dictation. Held shortcut modifiers defer dispatch until release, retaining queued speech and ownership without waiting for a provider final. This prevents modified Backspace from becoming word deletion.
- Windows supports best-effort keyboard provisional revisions when accessibility cannot describe the destination. Missing detection does not block streaming; native foreground/focus identity remains bound to the invocation. Corrections preserve the common Unicode-scalar prefix and backspace the changed suffix before inserting its replacement in one tagged input batch. Output is NFC-composed so one Backspace removes one letter (including Vietnamese tone marks). While a keyboard target is active, low-level hooks watch for the user's own non-injected keys and clicks (bare modifiers, this app's configured hotkeys, and clicks on this app's windows excluded); any such input ends ownership of everything typed so far, and revisions continue only on text typed after it at the new caret. Application transformations (autocomplete, autocorrect, auto-pairing) and grapheme-cluster deletion cannot be verified. It never retries uncertain delivery or replays the complete result. Explicit password/disabled controls remain excluded. Android retains its Accessibility-based insertion capability requirement.
- Accessibility selection and input are separate platform operations, not an atomic compare-and-set. Both platforms validate immediately before and after effects and suspend on uncertainty. Windows uses a dedicated bounded worker; Android serializes native Accessibility actions on its service's Main dispatcher. A Windows worker that misses its finish deadline or is superseded cannot perform later cleanup, so an unverified provisional remainder may remain visible rather than risking user text.
- Android has no on-device preset audio runtime. The catalog generator omits on-device audio models from the Android preset catalog, so no Android preset can select one and fail at execution time.
