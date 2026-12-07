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
| Computer Control, Phone Control | `gemini-3.1-flash-live-preview` | Legacy preview | Keep pending runtime acceptance; now a catalog role constant |
| Help assistant fallback | `gemini-3.5-flash` | Deprecated; calls route to `gemini-3.6-flash` | Use the canonical 3.6 row |
| Subtitles (Gemini methods) | `gemini-3.1-flash-lite`, `gemini-3-flash-preview` | Shutdown 2027-05-07; preview | Deferred: 503 overload blocked comparison |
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
or truncated the first sentence of a two-sentence utterance: the 320 ms
silence boundary plus `START_OF_ACTIVITY_INTERRUPTS` let the second sentence
interrupt the first translation. This is a setup issue, not a model choice, and
is left for a separate change.

**Computer Control grounding** (10 coordinate cases, HIGH media, LOW thinking
where configurable). 3.1 Flash Live and 3.8 Live both hit 9/10 with 10/10
tool calls; 3.8 reached its first call in 674 ms against 1,035 ms. Every
Gemini 4 Live session closed at setup: with `LOW` thinking it accepts only
`NON_BLOCKING` functions. Switching control requires per-endpoint thinking
(3.8 takes no `thinkingLevel`) and the visible-runtime acceptance in
`docs/COMPUTER_CONTROL_DEVELOPMENT.md`; the role constant
`control_live_api_model` makes that a catalog change.

**Subtitles** (production schema request, synthetic English and Korean clips
with known timings). Gemini 3.5 Flash Lite matched 0.99–1.00 text similarity
with about 200 ms median start error in 9 of 12 runs; three streams ended
mid-JSON during the overload. 3.1 Flash Lite completed one run (1.00, 145 ms);
3 Flash Preview and 3.6 Flash returned only 503 or timeouts. Method IDs encode
model versions in persisted settings, Rust and TypeScript; replacing them with
role IDs plus legacy aliases should follow a successful comparison.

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

All provider reviews here are agent analysis, not human sign-off.
