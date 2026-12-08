# Feature model audit — 2026-12-08

This audit covers model choices outside the generic preset chains. Probe
scripts, synthetic speech fixtures and raw JSONL are under
`target/feature-audit-2026-12-08/`. Speech inputs were synthesized locally with
Windows SAPI; no microphone or private audio was used. Lifecycle facts come from
Google's [deprecations](https://aistudio.google.com/docs/deprecations),
[pricing](https://aistudio.google.com/docs/pricing) and model pages read on this
date. The voice probes mirror the production setup builders over the raw Live
WebSocket; Computer Control grounding used the Rust
`native_live_grounding_probe`.

## Inventory

| Feature | Endpoint before | Google status | Decision |
| --- | --- | --- | --- |
| Live Translate, screen-record narration translation | `gemini-3.5-live-translate-preview` | Preview; replacement `gemini-4-live-translate` | Default to stable 4; keep 3.5 selectable |
| TTS, Translation Gummy, S2S batch default | `gemini-3.1-flash-live-preview` | Legacy preview; replacement `gemini-4-live` | Default to stable `gemini-3.8-live` |
| Computer Control, Phone Control | `gemini-3.1-flash-live-preview` | Legacy preview | Moved to stable `gemini-3.8-live` on 2026-12-09 (owner decision) ahead of golden-suite acceptance |
| Help assistant fallback | `gemini-3.5-flash` | Deprecated; calls route to `gemini-3.6-flash` | Use the canonical 3.6 row |
| Gemini 3.5 Flash preset rows | `gemini-3.5-flash` | Deprecated; calls route to `gemini-3.6-flash` | Endpoint marked deprecated; text, vision and audio rows disabled |
| Live audio presets (unresolved model) | `gemini-2.5-flash-native-audio-preview-12-2025` fallback | Preview | Report `MODEL_UNAVAILABLE` instead of a silent default |
| Subtitles (Gemini methods) | `gemini-3.1-flash-lite`, `gemini-3-flash-preview` | Shutdown 2027-05-07; preview | Unchanged: no candidate beat them on the retest |
| Computer Control grounding chain | `gemini-3-flash-preview`, Robotics-ER 2 | Preview | Unchanged |
| Embeddings | `gemini-embedding-2` | Stable | Unchanged |

`gemini-3.1-flash-tts-preview` shuts down on 2026-12-18; no code path uses it.

## Evidence

**TTS** (production `build_tts_setup`, Fast speed, 45-word notice, 3 runs).
All four endpoints read the text verbatim. Medians:

| Endpoint | First audio | Generation complete | Audio |
| --- | ---: | ---: | ---: |
| `gemini-3.8-live` | 391 ms | 1.8 s | 9.3–10.2 s |
| `gemini-4-live` | 484 ms | 9.4 s | 8.6–9.0 s |
| `gemini-3.1-flash-live-preview` | 609 ms | 2.5 s | 6.6–8.6 s |
| `gemini-2.5-flash-native-audio-preview-12-2025` | 1,953 ms | 8.7 s | 9.3–10.0 s |

Gemini 4 Live streams audio and its transcript at speaking pace, so WAV
rendering for narration takes as long as the speech. 3.8 Live delivers faster
than real time and is stable, so it became the default. Saved selections are
unchanged.

**Live Translate** (exact `live-translate` setup fixture, 12.3 s English
speech to Korean, 2 runs). Gemini 4 started translated audio at 1.55 s against
2.82 s and kept "write down the current time", which 3.5 dropped. An 11-minute
continuous stream on each ran without errors; 4 produced 659 s of translated
audio with no goAway, while 3.5 received the normal goAway at 9 minutes. The
documented 16,384-token input limit of 4 did not interrupt the session.

**Translation Gummy** (production setup, 2 runs). All three endpoints dropped
or truncated the first sentence of a two-sentence utterance. The clip pauses
0.87 s between sentences; the client sent `audioStreamEnd` after 420 ms of
local silence and the server ended the turn after 320 ms, so the second
sentence started a new activity that interrupted the first translation. The
probe then mirrored the local stream end (`gummy-fix-local.jsonl`, 3.8 and 3.1
Live, 2 runs each):

| Server silence | Local stream end | Activity handling | Both sentences |
| ---: | ---: | --- | ---: |
| 320 ms | 420 ms | interrupts | 1/4 |
| 800 ms | 420 ms | interrupts | 2/4 (3.8 only) |
| 800 ms | 900 ms | interrupts | 4/4 |
| 800 ms | 420 ms | no interruption | 2/4 (3.1 drops sentence 2) |

Both platforms now use 800 ms and 900 ms. First audio arrived 0.34–0.64 s
after speech ended, close to the previous 0.41–0.44 s.

**Computer Control grounding** (10 coordinate cases, HIGH media, LOW thinking
where configurable). 3.1 Flash Live and 3.8 Live both hit 9/10 with 10/10
tool calls; 3.8 reached its first call in 674 ms against 1,035 ms. Every
Gemini 4 Live session closed at setup: with `LOW` thinking it accepts only
`NON_BLOCKING` functions. Switching control requires per-endpoint thinking
(3.8 takes no `thinkingLevel`) and the visible-runtime acceptance in
`docs/COMPUTER_CONTROL_DEVELOPMENT.md`; the role constant
`control_live_api_model` makes that a catalog change.

**Subtitles** (production schema request, synthetic English and Korean clips
with known timings). The first pass hit a 503 overload. The retest
(`subtitles-retest.jsonl`, 3 runs per language):

| Endpoint | Complete | Text similarity | Median start error | Latency |
| --- | ---: | ---: | ---: | ---: |
| `gemini-3.1-flash-lite` (current fast method) | 6/6 | 0.99–1.00 | 45–348 ms | 2.4–4.9 s |
| `gemini-3.5-flash-lite` | 6/6 | 0.99–1.00 | 85–488 ms | 2.5–4.6 s |
| `gemini-3-flash-preview` (current quality method) | 4/6 | 0.99–1.00 | 785–1,385 ms | 3.6–41 s |
| `gemini-3.6-flash` | 4/6 | 0.99–1.00 | 405–1,225 ms | 20–81 s |

Neither replacement beats the current methods, so the mapping is unchanged.
3.5 Flash Lite is the ready replacement before 3.1 Flash Lite shuts down on
2027-05-07. Clean synthetic speech does not test the quality method's case
(noisy or overlapping speech), so its row stays until such a fixture exists.

## Code changes

- Catalog: TTS default, Live Translate rows and default, help-assistant
  fallback, and the `control_live_api_model` role constant (generator schema 12;
  constants only some builds use are emitted behind `#[cfg]`).
- Windows S2S sends the selected Live Translate row's endpoint instead of the
  single constant; S2S batch resolves blank models through the catalog default.
- Both realtime overlays receive `liveTranslateModelIds` instead of comparing
  against a literal row ID.
- The credential pool no longer panics when empty, and both Live probes stop
  with a clear error when no Gemini credential loads.
- Translation Gummy: server silence 800 ms, local stream end 900 ms.
- Both platforms' Live setup builders apply a feature's thinking level only to
  endpoints whose catalog profile takes a level, so Computer/Phone Control can
  move to 3.8 Live (no thinking control) by editing `control_live_api_model`.
- `gemini-3.5-flash` is recorded as deprecated with replacement
  `gemini-3.6-flash`; its rows are disabled. Saved presets pinned to them show
  the model as unavailable, per catalog policy, instead of dispatching
  elsewhere.
- Live audio presets report an unresolved model instead of using 2.5.

## Open

- Computer/Phone Control moved to 3.8 Live on the owner's decision, on the
  grounding evidence above (equal 9/10, faster first call). The 3.8 session
  sends no `thinkingConfig`, so it has no silent thought parts. The golden
  suite (`tests/COMPUTER_CONTROL_GOLDEN_SUITE.md`: long real-desktop runs, an
  independent oracle, security cases in a disposable VM) has not run on it.

All provider reviews here are agent analysis, not human sign-off.
