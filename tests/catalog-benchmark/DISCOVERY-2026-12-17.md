# Model discovery — 2026-12-17

The API-first inventory, exact-route probes, official documentation snapshots,
and merged benchmark artifacts are under
`target/catalog-benchmark/day-2026-12-17/`. Routine discovery was browserless.
The Windows benchmark used protocol 17 from this checkout (`baseline` and
provisional `candidate` binaries built and hash-verified from the shared Rust
entry points; commits since December 7 did not change ordinary text/vision
request or parsing semantics).

## Google

All 20 configured credentials returned the same 71 exact IDs
(`sha256:4c7dce2f63887042c86d723136e2793709e4091383acc2ae89088c5a781af9ae`),
up from 67 on December 7 (five added, one removed). The automated pricing HTML
parser still produced no model-level matches, so Google's published model,
pricing, rate-limit, and deprecation pages supplied the classifications.
[Pricing](https://aistudio.google.com/docs/pricing) ·
[Rate limits](https://aistudio.google.com/docs/rate-limits) ·
[Deprecations](https://aistudio.google.com/docs/deprecations)

| Endpoint change or candidate | Disposition |
| --- | --- |
| `gemini-3.7-flash` | Newly deprecated. Google removed it from AI Studio and automatically routes API calls to `gemini-3.8-flash`. Marked deprecated with replacement `gemini-3.8-flash`; text and vision rows disabled while retaining IDs and vision profile. [Model](https://aistudio.google.com/docs/models/gemini-3.7-flash) |
| `gemini-transcribe-1` | New stable dedicated unary audio-transcription model (released December 10; free tier; drop-in replacement for `gemini-3.5-transcribe`, no shutdown date announced for 3.5). Excluded from the general text/vision suite; requires dedicated audio acceptance. [Model](https://aistudio.google.com/docs/models/gemini-transcribe-1) |
| `gemini-transcribe-live-1` | New stable dedicated Live WebSocket transcription model (released December 10; free tier; drop-in replacement for `gemini-3.5-transcribe-live`, no shutdown date announced for 3.5). Excluded from the general suite; requires dedicated Live transcription acceptance. [Model](https://aistudio.google.com/docs/models/gemini-transcribe-live-1) |
| `gemini-nano-banana-3`, `lyria-4` | New image-generation and music-generation endpoints, both paid-only. Excluded. |
| `gemini-decision-2` | New dedicated `createDecision` endpoint (released December 15; does not support `generateContent`). Excluded. |
| `lyria-realtime-exp` | Shut down December 15 and absent from the inventory. Never cataloged. |
| `gemini-4-argon`, `gemini-omni-1.1-flash` | Newly deprecated and routed to paid-only `gemini-4-carbon` and `gemini-omni-1.2-flash`. Never cataloged. |
| `gemini-4-hydrogen` | Free tier, stable, minimum thinking level `LOW` (`MINIMAL` returns HTTP 400). Retested via provisional text and vision profiles (`gemini-low`). [Model](https://aistudio.google.com/docs/models/gemini-4-hydrogen) |
| `gemini-4-live` | Free tier, stable, Live API, minimum thinking `MINIMAL`. Retested via provisional Live text and vision profiles. [Model](https://aistudio.google.com/docs/models/gemini-4-live) |
| `gemini-3.8-live-extended-thinking` | Free tier, stable, Live API (`LOW` + `interaction-idle`). Retested via provisional Live text and vision profiles. |
| `gemma-4-26b-a4b-it` (vision) | Disabled catalog vision row retested via provisional vision profile. |
| `gemini-2.5-flash-lite` | Not deprecated, but Google documents that access requires prior Gemini 2.5 usage. Retested disabled text and vision rows across the 20-key pool; 9/10 text, 9/10 OCR, and 10/10 coordinate calls returned project-access HTTP 404. Remains disabled. |
| `gemini-4-carbon`, `gemini-4-neon`, `gemini-3.1-pro-preview`, `gemini-3.1-pro-preview-customtools` | Remain paid-only (`Free Tier: Not available`). Excluded. |
| `gemini-3.1-flash-tts-preview`, `gemini-2.5-flash-preview-tts`, `gemini-2.5-pro-preview-tts` | Shutdown December 18, 2026; replacements `gemini-3.8-flash-tts` / `gemini-3.8-flash-lite-tts`. None are used in SGT. |

The [December 22 ledger](DISCOVERY-2026-12-22.md#standing-exclusions) lists the
remaining aliases, embedding, robotics-streaming, managed-agent, and dedicated
endpoints. Every enabled ordinary Google and Gemini Live model was retested
through its catalog profile.

## Groq, NVIDIA and Taalas

- Both Groq credentials returned the same 11 IDs as December 7. The official
  [Free Plan rate-limit table](https://console.groq.com/docs/rate-limits) now
  publishes **10 RPM / 100 RPD** across all three general Free Plan models
  (`qwen/qwen3.8-27b`, `openai/gpt-oss-120b`, `openai/gpt-oss-20b`; 8K TPM /
  200K TPD unchanged) and both Whisper models (`whisper-large-v3`,
  `whisper-large-v3-turbo`; ASH 7.2K → 1.8K, ASD 28.8K → 7.2K). Live API probes
  on both keys confirmed `x-ratelimit-limit-requests: 100`
  (`x-ratelimit-reset-requests: 14m24s`). All five Groq catalog quota labels
  were updated to 100 requests/day. The benchmark ran Groq shards at 3,500 ms
  pacing across the two keys (~8.5 RPM/key) so pacing stayed within the new
  10 RPM ceiling. `allam-2-7b` remains API-visible without Free Plan
  eligibility.
- The verified signed NVIDIA feed generated `2026-12-16T06:59:28Z` (schema 3)
  offered six endpoints: `poolside/laguna-xs-2.1`,
  `nvidia/nemotron-3.5-lightning-30b-a3b`,
  `nvidia/nemotron-3.5-super-vl-120b-a12b`, `nvidia/nemotron-3-ultra-550b-a55b`,
  `thinkingmachines/inkling-2-small`, and newly offered
  `thinkingmachines/inkling-2-mini` (`plain`, text). `mistralai/mistral-large-4-1t-a52b`,
  `nvidia/nemotron-3.5-bolt-e4b`, and `z-ai/glm-5.3-flash` were absent from
  today's feed. All six offered endpoints ran at their signed controls.
  [NVIDIA hosted LLM API](https://docs.api.nvidia.com/nim/reference/llm-apis)
- Taalas `taalas/llama-3.1-8b` ran its full text grid.

## OpenRouter

The [OpenRouter FAQ](https://openrouter.ai/docs/faq) still documents 50 free
requests/day per no-billing account (1,000/day with ≥10 purchased credits).
Seventeen IDs had zero prompt and completion token prices in
[the models API](https://openrouter.ai/api/v1/models):

- Excluded (8): `openrouter/free`, `~recursive/flint-latest:free`, and
  `~z-ai/glm-latest:free` are floating routers; `google/lyria-3-clip-preview`
  ($0.04/req), `google/lyria-3-pro-preview` ($0.08/req), and `google/lyria-4`
  ($0.10/req) are paid-per-request music generators; `scaledown/toolcall:free`
  and `scaledown/toolcall-fast:free` are toolcall-only constrained decoding
  models.
- Removed since December 7: `baidu/ernie-5.5-flash-preview:free`,
  `stealth/tinsel-alpha`, and cataloged `particle-ai/particle-1:free`.

| Route | Disposition |
| --- | --- |
| `particle-ai/particle-1:free` | Withdrawn by OpenRouter. Absent from `/api/v1/models`, `/endpoints` returns `[]`, and a live probe returned HTTP 404 (`"This model is unavailable for free. The paid version is available now - use this slug instead: particle-ai/particle-1"`). Both catalog rows disabled and removed from shipped chains. |
| `inclusionai/ling-3.2-flash:free`, `dots-studio/dots-3-note-preview:free` | `/endpoints` still returns `[]`. Both remain disabled. |
| `z-ai/glm-5.3:free` | New free text route (hosted by Decart; OpenRouter page shows 64.62% uptime, `/endpoints` status `-2`, no confidential/personal-data restriction banner). Reasoning is mandatory (`effort: none` returns HTTP 400); benchmarked at `openai-low`. |
| `recursive/flint-v1.1:free`, `liquid/lfm-3-1.7b:free` | Reasoning is mandatory (`effort: none` returns HTTP 400); retested at `openai-low`. |
| `nvidia/nemotron-3-ultra-550b-a55b:free`, `nvidia/nemotron-3.5-lightning:free` | Retested at `openai-none`. Both route pages display the same NVIDIA free-endpoint notice prohibiting confidential and personal data as `nemotron-3.5-super-vl:free`, disqualifying them from shipped default chains. |
| `google/gemma-4-26b-a4b-it:free`, `google/gemma-4-31b-it:free` | Retested text at `openai-none`. Most calls still returned upstream HTTP 429 (`upstream_provider_shared_pool`). |
| `nvidia/nemotron-3.5-super-vl:free`, `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free` | Not retested to preserve the 150-request free daily pool. Super VL's route terms still prohibit confidential and personal data, and Nano Omni still lacks `response_format` and `structured_outputs`. |
