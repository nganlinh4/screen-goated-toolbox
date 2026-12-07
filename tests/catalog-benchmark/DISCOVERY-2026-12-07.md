# Model discovery — 2026-12-07

The API-first inventory, exact-route probes and quota counters are under
`target/catalog-benchmark/day-2026-12-07/`. Routine discovery was browserless.
The Windows benchmark used protocol 17 from this checkout. The Live adapter
changes since November 23 only affect audio transcription delivery, not
ordinary Live text or vision requests.

## Google

All 20 configured credentials listed the same 67 exact IDs. The pricing parser
still produced no model-level matches, so Google's published model, pricing,
rate-limit and deprecation pages supplied the classifications.
[Pricing](https://aistudio.google.com/docs/pricing) ·
[Rate limits](https://aistudio.google.com/docs/rate-limits) ·
[Deprecations](https://aistudio.google.com/docs/deprecations)

| Endpoint change or candidate | Disposition |
| --- | --- |
| `gemini-4-live` | New stable Live endpoint, released December 2. Free tier, text/image/audio/video input, text output, minimum thinking level `MINIMAL`. Free tier publishes 65,000 TPM and no RPD. Benchmarked through the Live adapter with a provisional profile. [Model](https://aistudio.google.com/docs/models/gemini-4-live) |
| `gemini-4-live-translate` | New stable speech-to-speech translation contract: audio input only, no text input, thinking, tools or search. Excluded from the general suite. Its own Live Translate acceptance is required before it can replace `gemini-3.5-live-translate-preview`. [Model](https://aistudio.google.com/docs/models/gemini-4-live-translate) |
| `gemini-3.8-live`, `gemini-3.1-flash-live-preview` | Deprecation page names `gemini-4-live` as replacement. No shutdown date. |
| `gemini-2.5-flash-native-audio-preview-12-2025` | Shutdown March 31, 2027. Replacement `gemini-4-live`. |
| `gemini-3.1-flash-lite` | Shutdown May 7, 2027. Replacement `gemini-3.5-flash-lite`. |
| `gemini-2.5-flash-lite` | Google now states it is not deprecated. Catalog rows stay disabled after November's project-access 404s; not retested. |

The [November 23](DISCOVERY-2026-11-23.md) and earlier ledgers cover the
remaining paid, generation, embedding, managed-agent and dedicated endpoints.
Every enabled ordinary model was retested through its catalog profile.

## Groq, NVIDIA and Taalas

- Both Groq credentials returned the same 11 IDs. The three documented general
  Free Plan models were retested. `allam-2-7b` remains API-visible without
  published Free Plan eligibility.
  [Free Plan limits](https://console.groq.com/docs/rate-limits)
- The verified NVIDIA feed generated `2026-12-06T21:55:22Z` offered eight
  endpoints. New since November 23: `mistralai/mistral-large-4-1t-a52b`,
  `thinkingmachines/inkling-2-small` and `z-ai/glm-5.3-flash`. The runner
  exercised all eight at their signed reasoning controls.
- Taalas `taalas/llama-3.1-8b` ran its text grid.

## OpenRouter

Sixteen IDs had zero prompt and completion prices. `openrouter/free` and
`~recursive/flint-latest` are floating routers, both Lyria IDs generate music,
and `scaledown/toolcall:free` only returns tool calls. Three free accounts
began with 50 requests each.
[Model inventory](https://openrouter.ai/api/v1/models)

| Route | Disposition |
| --- | --- |
| `inclusionai/ling-3.2-flash:free` | Removed. The exact route lists no serving endpoints, and a request returned HTTP 404: "no provider serves this model anymore". Both catalog rows disabled. |
| `recursive/flint-v1.1:free` | Replaces v1.0. Reasoning is mandatory (`effort: none` returns HTTP 400), so the provisional profile used `low`. |
| `stealth/tinsel-alpha` | Zero-price stealth alpha with mandatory reasoning; benchmarked at `low`. An unidentified preview route is not eligible for shipped chains. |
| `particle-ai/particle-1:free` | Route now advertises `structured_outputs`; vision retested with strict JSON schema. |
| `google/gemma-4-26b-a4b-it:free`, `google/gemma-4-31b-it:free` | Every request returned upstream HTTP 429 ("Provider returned error") while account counters still had requests. |
| `nvidia/nemotron-3.5-super-vl:free`, `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free` | Not retested. Super VL's route terms still restrict confidential and personal data. Nano Omni lacks the structured-vision schema capability. |

The free accounts ended at 8, 19 and 2 remaining requests.
