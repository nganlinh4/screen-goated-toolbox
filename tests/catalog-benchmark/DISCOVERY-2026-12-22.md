# Model discovery — 2026-12-22

Browserless discovery with `scripts/catalog_model_discovery.py`, first-party pages,
and single exact-route probes. Raw inventories and page snapshots are in
`target/catalog-benchmark/day-2026-12-22/`. Endpoints not listed here are unchanged
since the [December 17 ledger](DISCOVERY-2026-12-17.md). Benchmark outcomes are in
[`RESULTS-2026-12-22-PROTOCOL18.md`](RESULTS-2026-12-22-PROTOCOL18.md).

## Google

All 20 credentials returned the same 75 IDs
(`sha256:b08fe6e09cf3b5fb0681038040c5e020115ca52fb96345e4af3c87ad3213fff7`): four
added since December 17, none removed.
[Models](https://aistudio.google.com/docs/models) ·
[Pricing](https://aistudio.google.com/docs/pricing) ·
[Deprecations](https://aistudio.google.com/docs/deprecations)

| Endpoint | Disposition |
| --- | --- |
| `gemini-helium` | New, stable since December 18, free tier, successor to `gemini-4-hydrogen`. Text, image, video, and audio input; thinking from `minimal`; strict structured output. Search grounding is not available on the free tier. Temperature and top-p are ignored. Benchmarked with `gemini-minimal`. |
| `gemini-4-helium` | New ID without its own documentation; its page redirects to `gemini-helium`. Treated as an alias and not benchmarked separately. |
| `gemini-live-1` | New, stable since December 16, free tier. Works on the existing Live WebSocket; `minimal` is the fast default and `turnComplete` ends a turn as on 3.8 Live. No structured output. Benchmarked as text and vision. |
| `gemini-live-duplex-1` | New. Uses only the Live Interactions API and has no separate text turns, so it does not fit the app's Live contract. Excluded. |
| `gemini-4-hydrogen` | Free tier, minimum thinking `low` (`minimal` returns HTTP 400). Retested because the previous run lacked OCR evidence. |
| `gemini-4-live`, `gemini-3.8-live-extended-thinking` | Nothing changed since they were deferred on December 17. Not retested. |
| `gemini-2.5-flash-lite` | Still limited to earlier Gemini 2.5 projects. Remains disabled. |
| `gemini-transcribe-1`, `gemini-transcribe-live-1` | Dedicated audio contracts. Still need their own acceptance test before replacing the 3.5 transcription models. |

### Standing exclusions

Every other listed Google ID stays outside the general suite for a fixed reason. Copy
this table forward and change it only when a contract, price, or lifecycle changes.

| Reason | Endpoints |
| --- | --- |
| Paid only | `gemini-4-argon` (deprecated), `gemini-4-carbon`, `gemini-4-neon`, `gemini-3.1-pro-preview`, `gemini-3.1-pro-preview-customtools` |
| Shut down or rerouted to a tested model | `gemini-2.5-flash`, `gemini-2.5-pro`, `gemini-2.5-computer-use-preview-10-2025`, `gemini-3.1-flash-lite-preview`, `gemini-3.5-flash`, `gemini-3.7-flash` |
| Floating alias | `gemini-flash-latest`, `gemini-flash-lite-latest`, `gemini-pro-latest`, `gemini-2.5-flash-native-audio-latest` |
| Image, video, music, or world generation | `gemini-2.5-flash-image`, `gemini-3-pro-image`, `gemini-3-pro-image-preview`, `gemini-3.1-flash-image`, `gemini-3.1-flash-image-preview`, `gemini-3.1-flash-lite-image`, `gemini-nano-banana-2.1`, `gemini-nano-banana-3`, `nano-banana-pro-preview`, `gemini-omni-1.1-flash`, `gemini-omni-1.2-flash`, `gemini-omni-flash-preview`, `genie-4`, `lyria-3-clip-preview`, `lyria-3-pro-preview`, `lyria-3.5`, `lyria-4` |
| Speech, transcription, or live translation | `gemini-2.5-flash-preview-tts`, `gemini-2.5-pro-preview-tts`, `gemini-3.1-flash-tts-preview`, `gemini-3.8-flash-tts`, `gemini-3.8-flash-lite-tts`, `gemini-3.5-transcribe`, `gemini-3.5-transcribe-live`, `gemini-3.5-live-translate-preview`, `gemini-4-live-translate` |
| Embedding, question answering, or decisions | `gemini-embedding-001`, `gemini-embedding-2`, `gemini-embedding-2-preview`, `aqa`, `gemini-decision-1`, `gemini-decision-2` |
| Managed agent | `antigravity-preview-05-2026`, `antigravity-preview-09-2026`, `antigravity-preview-latest`, `deep-research-preview-04-2026`, `deep-research-max-preview-04-2026` |
| Session contract the app does not use | `gemini-2.5-flash-native-audio-preview-09-2025`, `gemini-robotics-er-2-streaming-preview` |

## Groq, NVIDIA, and Taalas

- Both Groq credentials returned the same 11 IDs. The Free Plan limits are unchanged
  at 10 requests a minute and 100 a day for each general model. `allam-2-7b` stays
  API-visible without Free Plan eligibility.
  [Rate limits](https://console.groq.com/docs/rate-limits)
- The verified NVIDIA feed generated `2026-12-22T06:48:27Z` offers four endpoints:
  `nvidia/nemotron-3.5-lightning-30b-a3b`, `nvidia/nemotron-3.5-super-vl-120b-a12b`,
  `thinkingmachines/inkling-2-mini`, and new `qwen/qwen4-35b-a3b`. No longer offered:
  `poolside/laguna-xs-2.1`, `nvidia/nemotron-3-ultra-550b-a55b`, and
  `thinkingmachines/inkling-2-small`.
- Taalas `taalas/llama-3.1-8b` is unchanged.

## OpenRouter

Eighteen IDs have zero prompt and completion prices in the
[models API](https://openrouter.ai/api/v1/models): one added, none removed.

| Route | Disposition |
| --- | --- |
| `prime-intellect/intellect-4:free` | New, text only. Reasoning is mandatory (`none` returns HTTP 400), so it ran at `openai-low`. |
| `z-ai/glm-5.3:free` | Retested because its reported uptime recovered from 65 % to about 99.9 %. |
| `nvidia/nemotron-3-ultra-550b-a55b:free`, `nvidia/nemotron-3.5-lightning:free`, `nvidia/nemotron-3.5-super-vl:free` | Route terms still forbid confidential and personal data. A route that cannot carry a user's screenshots or text cannot be recommended, so no quota was spent. |
| `recursive/flint-v1.1:free`, `liquid/lfm-3-1.7b:free`, `google/gemma-4-26b-a4b-it:free`, `google/gemma-4-31b-it:free`, `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free` | Nothing changed since their December 17 dispositions. Not retested. |
| Floating routers, music generators, and tool-call-only routes | Excluded as before. |
