# Gemini S2S (Gemini Translate) Client-VAD Parity

## Canonical Source
- Windows (canonical): [src/api/realtime_audio/s2s.rs](../../src/api/realtime_audio/s2s.rs) (constants + `is_segment_worth_sending`), [src/api/realtime_audio/s2s/utils.rs](../../src/api/realtime_audio/s2s/utils.rs) (accept rule + ratios)
- Windows segmenter (canonical): [src/api/realtime_audio/s2s/vad.rs](../../src/api/realtime_audio/s2s/vad.rs) `VadSegmenter`, shared by live capture and batch input; noise floor in `update_noise_floor` (s2s/utils.rs)
- Android: [mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/GeminiS2sVad.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/GeminiS2sVad.kt), segmenter port [S2sVadSegmenter.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/S2sVadSegmenter.kt), driven by `collectSegments` in GeminiS2sSegments.kt

## Behavior Contract
The client-side voice-activity / segmentation / send-gating logic for Gemini S2S
(Gemini Translate live audio) is hand-ported between Windows and Android. Windows
is canonical. The tuning constants and the accept rule must stay in lock-step.

**Constants (locked by fixture).** The ~24 VAD/segmentation/timeout constants
(`FRAME_SAMPLES`, `PREROLL_SAMPLES`, `MIN/TARGET/MAX_SEGMENT_SAMPLES`,
`END_SILENCE_FRAMES`, the speech-threshold + noise-learn floats, the
`MIN_SPEECH_LIKE_RATIO`/`STRICT_*` gates, the first-audio retry + hedge timeouts,
`SESSION_COUNT`) are asserted equal on both platforms via the shared fixture.

**Segmentation.** Each 1600-sample frame's RMS (normalized by `i16::MAX`) is
speech when it reaches the threshold `clamp(noiseFloor * 2.2, 0.012, 0.035)` or
the absolute 0.045. The noise floor starts at 0.004 and learns only from
non-speech frames: at or below `min(0.018, threshold * 0.60)` it blends
0.98/0.02 toward the frame; above that it decays by 0.995 (capped at
`0.035 / 2.2`). So the threshold rises with a steady ambient level instead of
staying pinned at its minimum. While idle, the preroll keeps the newest
`PREROLL_SAMPLES` ending with the current frame; a speech frame opens a
segment with that preroll, so the opening frame appears exactly once. An open
segment cuts after `END_SILENCE_FRAMES` silent frames only once it holds
`TARGET_SEGMENT_SAMPLES` (3 s), or at `MAX_SEGMENT_SAMPLES`; pauses before the
target do not cut. At stream end the open segment (plus a partial tail frame,
in batch) is kept when it holds `MIN_SEGMENT_SAMPLES`. After a cut the preroll
starts empty.

**Accept rule.** `is_segment_worth_sending` / `isSegmentWorthSending` gates whether
a captured segment is worth sending. The strict-path confidence branch requires a
`speech_like_ratio >= 0.08` floor *in addition to* the confidence threshold,
because high blended confidence can come only from energy terms in loud
flat/tonal/DC noise. The shared `accept-rule.json` fixture includes this boundary.

## Fixtures
- Constants fixture: [parity-fixtures/gemini-s2s-vad/constants.json](../../parity-fixtures/gemini-s2s-vad/constants.json).
- Rust assertion: `s2s_vad_constants_match_parity_fixture` in [src/api/realtime_audio/s2s.rs](../../src/api/realtime_audio/s2s.rs).
- Android assertion: [mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/GeminiS2sVadConstantsParityTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/GeminiS2sVadConstantsParityTest.kt).

**Segmentation** (locked by fixture):
[parity-fixtures/gemini-s2s-vad/segmentation.json](../../parity-fixtures/gemini-s2s-vad/segmentation.json) — square-wave frame sequences with expected speech starts, segment boundaries (start sample, length, speech frames; content must equal the source slice), and the learned noise floor and threshold. Rust: `segmenter_matches_parity_fixture` in [s2s/vad_tests.rs](../../src/api/realtime_audio/s2s/vad_tests.rs). Android: [S2sVadSegmenterParityTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/S2sVadSegmenterParityTest.kt).

**Accept rule + grouped-timeout formulas** (locked by fixture):
- Rule cases: [parity-fixtures/gemini-s2s-vad/accept-rule.json](../../parity-fixtures/gemini-s2s-vad/accept-rule.json) — `(frameCount, speechFrames, speechLikeFrames, energeticFrames, peakRms, meanRms, strictness) -> expectAccept`, including a case that directly exercises the 0.08 speech-like floor. Asserts the baseline gate, strict/lenient paths, AND the ratio/confidence math.
- Timeout cases: [parity-fixtures/gemini-s2s-vad/timeouts.json](../../parity-fixtures/gemini-s2s-vad/timeouts.json) — `grouped_first_audio_timeout_ms` (clamp 5500/30000, ×2) and `grouped_hard_timeout_ms` (min 180000, ×4).
- Rust: `s2s_accept_rule_matches_parity_fixture` + `s2s_grouped_timeouts_match_parity_fixture` in s2s.rs. Android: [GeminiS2sVadRuleParityTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/GeminiS2sVadRuleParityTest.kt).

**Target-language BCP-47 mapping** (explicit special cases locked by fixture):
[parity-fixtures/gemini-s2s-language/target-language-codes.json](../../parity-fixtures/gemini-s2s-language/target-language-codes.json) — `input -> expect` for the Chinese/Portuguese/Filipino/Norwegian special cases + empty. Rust: `target_language_codes_match_parity_fixture` in websocket.rs. Android: [GeminiS2sTargetLanguageParityTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/GeminiS2sTargetLanguageParityTest.kt). The general name->code fallback (Windows `isolang` vs Android `LanguageCatalog`) is a documented deviation and not locked. Its resolution ORDER is shared: after the special cases, an exact English language name resolves first (Windows `isolang::Language::from_name`, Android `LanguageCatalog.exactCodeForName`), then the BCP-47 code-shape test, then `en`. Names that are also 2-3 letter shapes (Lao, Ewe, Twi, Ido) therefore map to `lo`/`ee`/`tw`/`io`, never `lao`/`ewe`/`twi`/`ido`, and an unknown name maps to `en` (Android no longer takes its first two letters). Rust: `short_language_names_use_their_shortest_bcp47_code` in websocket.rs. Android: `short language names use their shortest bcp47 code` in GeminiS2sProtocolTest.kt.

**Live-translate setup payload** (locked by fixture):
[parity-fixtures/gemini-s2s-setup/live-translate.json](../../parity-fixtures/gemini-s2s-setup/live-translate.json) — the `{model, targetLanguage} -> setup payload` wire format (responseModalities/translationConfig/echo + the two transcription objects), compared structurally. Rust: `live_translate_setup_payload_matches_parity_fixture` in websocket.rs. Android: [GeminiS2sSetupPayloadParityTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/parity/GeminiS2sSetupPayloadParityTest.kt) (needs the real `org.json` test dep, since the Android builder uses org.json which the android.jar stub doesn't mock).

## Deliberate Deviation (not locked)
- The LEGACY interpreter setup payload's `systemInstruction` PROSE differs by design
  between platforms (Windows: "You are a low-latency live interpreter…"; Android:
  "Translate the user's speech directly into…") — both achieve translation; the
  exact wording is not a contract, so it is intentionally not fixture-locked.

- Playback-epoch attribution around the segmenter is platform glue: Windows
  clears the preroll when the realtime TTS epoch changes and stamps a segment
  with the capture's playback epoch at speech start; Android stamps a segment
  with the epoch shared by every captured frame in it (none when they differ).

## Changing this behavior
Edit the Windows canonical, mirror onto Android, and update the relevant fixture so
both suites assert the new values. Behavioral VAD changes should also be validated
on-device before relying on them.
