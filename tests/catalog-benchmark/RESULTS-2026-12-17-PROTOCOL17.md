# Benchmark day — 2026-12-17, protocol 17

[Discovery and route eligibility](DISCOVERY-2026-12-17.md)

## Catalog decisions

- Disable both OpenRouter Particle-1 free rows (`openrouter-particle-1-text`,
  `openrouter-particle-1-vision`) and remove them from both shipped retry
  chains. OpenRouter withdrew `particle-ai/particle-1:free` (empty serving
  endpoints, HTTP 404 pointing to paid `particle-ai/particle-1`). The IDs and
  request profiles remain in the catalog, matching Dots 3 Note and Ling 3.2
  Flash. No current OpenRouter free route qualifies to replace it in shipped
  chains; `provider_defaults.use_openrouter` remains enabled for custom models.
- Mark `gemini-3.7-flash` deprecated with replacement `gemini-3.8-flash` and
  disable `google-gemini-3-7-flash-text` and `google-gemini-3-7-flash-vision`.
  Google deprecated `gemini-3.7-flash`, removed it from AI Studio, and routes
  its API calls to `gemini-3.8-flash`. Neither row was in a retry chain; the
  vision request profile stays for the disabled rows, matching `gemini-3.5-flash`.
- Update all five Groq Free Plan model profiles (`qwen/qwen3.8-27b`,
  `openai/gpt-oss-120b`, `openai/gpt-oss-20b`, `whisper-large-v3`, and
  `whisper-large-v3-turbo`) to `100 requests/day` (`100 lượt/ngày`, `100회/일`),
  verified against Groq's official Free Plan rate-limit table and live
  `x-ratelimit-limit-requests: 100` headers across both configured accounts.
- Keep all remaining defaults and retry-chain orders. Qwen 3.8 stays first for
  text (10/10, 4.20/5, 651 ms) and images (10/10 OCR, 0.966 mean character
  similarity, 1.02 s small-image median). Its new 100 RPD / 10 RPM Free Plan
  limit still serves normal single-user interactive bursts with immediate
  fallback to GPT-OSS 120B (10/10, 4.00/5, 819 ms), GPT-OSS 20B (10/10, 3.70/5,
  772 ms, wrong `APPROVE` on unsigned DPA in `text-10`), and 500 RPD Gemini 3.5
  Flash Lite (10/10 text, 4.50/5, 1.39 s; 9/10 OCR after same-policy recovery,
  1.27 s small-image median). Gemini 3 Flash Preview (8/10 OCR after recovery,
  1.75 s), Gemini 3.1 Flash Lite (10/10 OCR after recovery, 2.29 s), Robotics-ER
  2 (8/10 OCR, 2.21 s; 10/10 strict coordinates; 10/10 text, 4.80/5 at 855 ms,
  20 RPD), and Gemini 3.8 Live (10/10 text, 4.40/5, 2.16 s; 10/10 OCR, 4.39 s)
  keep their relative chain order. Lower mean OCR similarity on Gemini models
  (0.897–0.921 vs 0.997 on 3.6 Flash) was driven by Markdown table/underline
  rendering of the blank Russian receipt form (`ocr-02-table`); the other nine
  cases scored 0.905–1.000.
- Refresh latency for all 23 decision-ready enabled rows from complete rows
  with eight or more returned answers, complete direct text review, and at
  least four representative small-image OCR inputs. `google-gemini-3-6-flash`
  refreshes to 4.09 s text (10/10, 4.40/5) and 2.14 s OCR (8/10, 0.997).
  `google-gemma-4-31b` (7/10 text, 1/10 OCR) and `google-gemini-3-8-flash`
  (6/10 text, 3/10 OCR) keep prior catalog timing due to 503/429/timeout losses.

## Candidate decisions

- OpenRouter `z-ai/glm-5.3:free` is deferred. Its returned answers were strong
  and fast (5.00/5 across 6/6 returned text at 1.40 s; 4.00/5 on 2/6
  localization), with no confidential-data banner, but 4/10 text and 4/6
  localization calls failed with upstream HTTP 429 on Decart (64.62% reported
  OpenRouter uptime, status `-2`). Revisit when uptime stabilizes.
- OpenRouter `nvidia/nemotron-3-ultra-550b-a55b:free` (10/10 text, 4.30/5 at
  1.81 s; 6/6 localization, 3.00/5) and `nvidia/nemotron-3.5-lightning:free`
  (10/10 text, 3.40/5 at 822 ms; 6/6 localization, 1.33/5, echoed raw Japanese
  and mistranslated Firefox) are excluded from shipped chains because both
  route pages carry NVIDIA's confidential and personal-data prohibition banner.
- OpenRouter `recursive/flint-v1.1:free` (8/10 text, 4.75/5, 13.03 s median,
  two 120 s receive timeouts, 0/6 localization) and `liquid/lfm-3-1.7b:free`
  (10/10 text, 3.90/5 at 4.13 s, leaked Chinese across every line of `text-09`,
  0/6 localization) are not admitted. Both OpenRouter Gemma 4 routes failed
  most cells with upstream HTTP 429 (2/10 and 1/10 text, 0/6 localization).
- Google `gemini-4-hydrogen` (`gemini-low`) is deferred. Its returned outputs
  were high quality (7/10 text, 4.86/5 at 7.14 s with 76.8 s P95 and two 120 s
  timeouts; 6/6 localization, 4.67/5 at 5.02 s; 8/10 strict coordinates), but
  only 4/10 OCR cells completed (2 small-image) amid timeouts, 503 high demand,
  and 429 errors.
- Gemini 4 Live (10/10 text, 4.00/5 at 7.20 s; 10/10 OCR, 0.973 at 7.00 s
  small-image median / 49.9 s P95; 2/10 coordinates with eight parser failures)
  and Gemini 3.8 Live Extended Thinking (10/10 text, 3.20/5 at 10.09 s; 10/10
  OCR, 0.969 at 4.02 s; 8/10 coordinates, 6 strict) remain deferred behind
  faster, cleaner `gemini-3.8-live`.
- Disabled Google rows `gemma-4-26b-a4b-vision` (2/10 OCR amid timeouts, 503s,
  and `PROHIBITED_CONTENT`; 6/10 coordinates, 1 strict) and `gemini-2.5-flash-lite`
  (1/10 text, 1/10 OCR, 0/10 coordinates due to project-access HTTP 404s) remain
  disabled.
- All six verified NVIDIA signed-feed offers stay under feed authority with no
  new withdrawals. Newly offered `thinkingmachines/inkling-2-mini` returned
  10/10 text at 830 ms and 4.70/5 (9/10 pass; 0/6 localization due to provider
  completion token limits). `poolside/laguna-xs-2.1` scored 4.20/5 at 718 ms,
  `nvidia/nemotron-3-ultra-550b-a55b` 4.10/5 at 2.02 s, `nvidia/nemotron-3.5-lightning-30b-a3b`
  3.80/5 at 753 ms, `thinkingmachines/inkling-2-small` 4.56/5 (9/10) at 10.12 s,
  and `nvidia/nemotron-3.5-super-vl-120b-a12b` 9/10 OCR (0.895, 1.31 s small-image)
  with 5/10 strict coordinates.

## Coverage and review

The merged run `import-20261216T1801520059923000000-9ef038178aa9` contains 836
cells across 33 provider-qualified endpoints, including localization
diagnostics. Text returned 269/320, OCR 122/180, coordinates 119/180, and
localization 106/156. Antigravity agents directly reviewed all 375 successful
text and localization responses against their rubrics: 269 text and 106
localization responses, deduplicated to 280 unique outputs. This is agent
review, not human sign-off.

| Provider | Exact endpoint | Text | OCR | Coordinate |
| --- | --- | ---: | ---: | ---: |
| gemini-live | `gemini-2.5-flash-native-audio-preview-12-2025` | 10/10 | 9/10 | 0/10 |
| gemini-live | `gemini-3.1-flash-live-preview` | 10/10 | 9/10 | 8/10 |
| gemini-live | `gemini-3.8-live` | 10/10 | 10/10 | 10/10 |
| gemini-live | `gemini-3.8-live-extended-thinking` | 10/10 | 10/10 | 8/10 |
| gemini-live | `gemini-4-live` | 10/10 | 10/10 | 2/10 |
| google | `gemini-2.5-flash-lite` | 1/10 | 1/10 | 0/10 |
| google | `gemini-3-flash-preview` | 9/10 | 8/10 | 6/10 |
| google | `gemini-3.1-flash-lite` | 9/10 | 10/10 | 10/10 |
| google | `gemini-3.5-flash-lite` | 10/10 | 9/10 | 10/10 |
| google | `gemini-3.6-flash` | 10/10 | 8/10 | 7/10 |
| google | `gemini-3.7-flash` | 6/10 | 1/10 | 5/10 |
| google | `gemini-3.8-flash` | 6/10 | 3/10 | 7/10 |
| google | `gemini-4-hydrogen` | 7/10 | 4/10 | 8/10 |
| google | `gemini-robotics-er-2-preview` | 10/10 | 8/10 | 10/10 |
| google | `gemma-4-26b-a4b-it` | 8/10 | 2/10 | 6/10 |
| google | `gemma-4-31b-it` | 7/10 | 1/10 | 7/10 |
| groq | `openai/gpt-oss-120b` | 10/10 | — | — |
| groq | `openai/gpt-oss-20b` | 10/10 | — | — |
| groq | `qwen/qwen3.8-27b` | 10/10 | 10/10 | 10/10 |
| nvidia | `nvidia/nemotron-3-ultra-550b-a55b` | 10/10 | — | — |
| nvidia | `nvidia/nemotron-3.5-lightning-30b-a3b` | 10/10 | — | — |
| nvidia | `nvidia/nemotron-3.5-super-vl-120b-a12b` | — | 9/10 | 5/10 |
| nvidia | `poolside/laguna-xs-2.1` | 10/10 | — | — |
| nvidia | `thinkingmachines/inkling-2-mini` | 10/10 | — | — |
| nvidia | `thinkingmachines/inkling-2-small` | 9/10 | — | — |
| openrouter | `google/gemma-4-26b-a4b-it:free` | 2/10 | — | — |
| openrouter | `google/gemma-4-31b-it:free` | 1/10 | — | — |
| openrouter | `liquid/lfm-3-1.7b:free` | 10/10 | — | — |
| openrouter | `nvidia/nemotron-3-ultra-550b-a55b:free` | 10/10 | — | — |
| openrouter | `nvidia/nemotron-3.5-lightning:free` | 10/10 | — | — |
| openrouter | `recursive/flint-v1.1:free` | 8/10 | — | — |
| openrouter | `z-ai/glm-5.3:free` | 6/10 | — | — |
| taalas | `taalas/llama-3.1-8b` | 10/10 | — | — |

Coordinate counts include responses that missed the target or confidence
threshold; strict pass rates remain in the run summary.

### Gaps

- Focused same-policy OCR recovery was run for the four Google image-chain /
  help-assistant models (`3.5 Flash Lite`, `3 Flash Preview`, `3.1 Flash Lite`,
  `3.6 Flash`) after initial contention caused 429/timeout losses; all four
  reached 8–10/10. No recovery was run for `3.7 Flash` (deprecated), `3.8 Flash`,
  `Gemma 4 31B`, or provisional `4 Hydrogen`, none of which are in shipped
  chains.
- Groq `qwen/qwen3.8-27b` returned 10/10 coordinate responses with 0/10 strict
  successes (control evidence only; does not affect the general image chain).
- OpenRouter Gemma vision routes, Super VL, and Nano Omni were not run to
  preserve the 150-request free daily pool; Super VL and Nano Omni remain
  excluded by route terms and missing structured-output capability.
- Signed-in AI Studio per-project limits were not browser-inspected; Google
  quota labels remain unchanged, while Groq Free Plan quota labels were
  verified via official docs and live `x-ratelimit-*` headers.
- Newly released `gemini-transcribe-1` and `gemini-transcribe-live-1` require a
  dedicated audio / Live transcription acceptance pass before replacing
  `gemini-3.5-transcribe` / `gemini-3.5-transcribe-live` or Whisper.

## Validation

- All 23 refreshed timing rows match decision-ready rows in the registered
  latest-run report.
- Catalog validation (`generate_android_preset_model_catalog.py --validate-only`),
  171 Python unit tests (`scripts/tests`), managed `cargo check`,
  `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
  `git diff --check` passed. `cargo test` reported 4,174 passing unit tests,
  60 ignored, and five passing integration tests.
- Android Full and Play unit test suites passed (`:androidApp:testFullDebugUnitTest`,
  `:androidApp:testPlayDebugUnitTest`).
