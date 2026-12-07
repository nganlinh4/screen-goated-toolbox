# Benchmark day — 2026-12-07, protocol 17

[Discovery and route eligibility](DISCOVERY-2026-12-07.md)

## Catalog decisions

- Disable both OpenRouter Ling 3.2 Flash rows and remove them from the
  retry chains. OpenRouter withdrew the free route. The IDs and request
  profiles are kept, as for Dots 3 Note on November 23.
- Admit OpenRouter Particle-1 for ordinary vision and place it at the end of
  the image chain, replacing Ling. It returned all ten OCR cases with 0.916
  mean character similarity and a 2.14 s median across seven representative
  inputs. Direct inspection found form-blank underline rendering and one
  Hiragana reading for a Hangul name. Coordinates returned 10/10, with 5/10
  strict successes. Its route now uses strict JSON schema for structural
  callers.
- Keep the remaining defaults and chain order. Qwen 3.8 stays first for text
  at a 563 ms median and 4.10/5. GPT-OSS 120B scored 4.50/5 at 861 ms. Qwen's
  misses were one leaked Korean character and three format slips. That gap is
  within one run's variation, and Qwen scored 4.70/5 on November 23. Qwen
  stays first for images at 0.990 OCR similarity and a 1.28 s median.
- Refresh latency for 25 enabled rows from complete rows with eight or more
  returned answers. Text rows have direct structured review and OCR rows have
  four or more representative inputs. Gemini 3.8 Flash text moves to 86.5 s.
  Both 3.7 and 3.8 Flash took 64–130 s for most answers at their catalog `low`
  level, even for a nine-character classification, alongside 503 high-demand
  retries. Neither row is in a chain.

## Candidate decisions

- Gemini 4 Live is deferred. It returned 10/10 text at a 7.93 s median and
  4.00/5, and 10/10 OCR at 0.945 and a 6.13 s small-image median. That is
  slower and weaker than Gemini 3.8 Live, which scored 2.50 s and 4.40/5 for
  text and 3.77 s and 0.976 for OCR. Coordinates returned 1/10: the
  prompt-only Live grounding output dropped `y` or renamed `id`. Gemini 3.8
  Live passed that contract 10/10. The latency is the endpoint's contract, not
  our request or thinking level: Gemini 4 Live has no TEXT modality and
  delivers text only as the transcription of audio it streams at speaking
  pace, while the documented MINIMAL thinking equals omitting it. Revisit when
  3.8 Live has a shutdown date, after the audio and session paths have their
  own acceptance.
- Flint v1.1 returned 8/10 text at a 5.57 s median and 4.62/5, with two
  receive timeouts. Tinsel Alpha returned 10/10 text at 5.19 s and 4.80/5,
  6/10 OCR and 9/10 strict coordinates. It is an unidentified stealth preview
  and ineligible for shipped chains. Neither is admitted.
- ERNIE 5.5 Flash scored 4.50/5 at 1.09 s and LFM 3 scored 4.33/5 (9/10). The
  OpenRouter Nemotron Ultra and Lightning routes scored 4.80/5 at 5.25 s and
  3.60/5 at 0.53 s. None displaces Particle-1, which scored 4.90/5 at 1.78 s.
  ERNIE, Flint, Tinsel and LFM hit the provider completion limit on
  structured localization.
- The new NVIDIA feed offers stay under feed authority. Inkling 2 Small
  scored 4.50/5 at 2.81 s. GLM 5.3 Flash returned 9/10 OCR at 0.912 with no
  strict coordinate success. Mistral Large 4 returned 4/10 text at a 68 s
  median with six receive timeouts. Its returned answers were correct, so no
  quality veto applies.

## Coverage and review

The merged run `import-20261206T2257173414784000000-c79c3e9207af` contains
858 cells across 35 provider-qualified endpoints, including localization
diagnostics. Text returned 285/330, OCR 128/180, coordinates 135/180 and
localization 103/168. Claude agents directly reviewed all 388 successful
text and localization responses against their rubrics: 285 text and 103
localization responses, deduplicated to 285 unique outputs. This is agent
review, not human sign-off.

| Provider | Exact endpoint | Text | OCR | Coordinate |
| --- | --- | ---: | ---: | ---: |
| gemini-live | `gemini-2.5-flash-native-audio-preview-12-2025` | 10/10 | 9/10 | 3/10 |
| gemini-live | `gemini-3.1-flash-live-preview` | 9/10 | 10/10 | 10/10 |
| gemini-live | `gemini-3.8-live` | 10/10 | 10/10 | 10/10 |
| gemini-live | `gemini-4-live` | 10/10 | 10/10 | 1/10 |
| google | `gemini-3-flash-preview` | 10/10 | 10/10 | 10/10 |
| google | `gemini-3.1-flash-lite` | 10/10 | 9/10 | 10/10 |
| google | `gemini-3.5-flash` | 5/10 | 2/10 | 5/10 |
| google | `gemini-3.5-flash-lite` | 10/10 | 10/10 | 10/10 |
| google | `gemini-3.6-flash` | 7/10 | 1/10 | 7/10 |
| google | `gemini-3.7-flash` | 6/10 | 2/10 | 6/10 |
| google | `gemini-3.8-flash` | 8/10 | 2/10 | 4/10 |
| google | `gemini-robotics-er-2-preview` | 10/10 | 9/10 | 10/10 |
| google | `gemma-4-26b-a4b-it` | 10/10 | — | — |
| google | `gemma-4-31b-it` | 9/10 | 1/10 | 5/10 |
| groq | `openai/gpt-oss-120b` | 10/10 | — | — |
| groq | `openai/gpt-oss-20b` | 10/10 | — | — |
| groq | `qwen/qwen3.8-27b` | 10/10 | 9/10 | 10/10 |
| nvidia | `mistralai/mistral-large-4-1t-a52b` | 4/10 | — | — |
| nvidia | `nvidia/nemotron-3-ultra-550b-a55b` | 10/10 | — | — |
| nvidia | `nvidia/nemotron-3.5-bolt-e4b` | 10/10 | — | — |
| nvidia | `nvidia/nemotron-3.5-lightning-30b-a3b` | 10/10 | — | — |
| nvidia | `nvidia/nemotron-3.5-super-vl-120b-a12b` | — | 9/10 | 6/10 |
| nvidia | `poolside/laguna-xs-2.1` | 10/10 | — | — |
| nvidia | `thinkingmachines/inkling-2-small` | 10/10 | — | — |
| nvidia | `z-ai/glm-5.3-flash` | — | 9/10 | 8/10 |
| openrouter | `baidu/ernie-5.5-flash-preview:free` | 10/10 | — | — |
| openrouter | `google/gemma-4-26b-a4b-it:free` | 0/10 | — | — |
| openrouter | `google/gemma-4-31b-it:free` | 0/10 | — | — |
| openrouter | `liquid/lfm-3-1.7b:free` | 9/10 | — | — |
| openrouter | `nvidia/nemotron-3-ultra-550b-a55b:free` | 10/10 | — | — |
| openrouter | `nvidia/nemotron-3.5-lightning:free` | 10/10 | — | — |
| openrouter | `particle-ai/particle-1:free` | 10/10 | 10/10 | 10/10 |
| openrouter | `recursive/flint-v1.1:free` | 8/10 | — | — |
| openrouter | `stealth/tinsel-alpha` | 10/10 | 6/10 | 10/10 |
| taalas | `taalas/llama-3.1-8b` | 10/10 | — | — |

Coordinate counts include responses that missed the target or the
confidence threshold. Strict pass rates are in the run summary.

### Gaps

- Gemini 3.5, 3.6, 3.7 and 3.8 Flash and Gemma 4 31B lost most vision cells
  to 503 overloads, 429 exhaustion and receive timeouts. No recovery was run
  because none is in a chain. Their prior catalog values stand, except the
  refreshed 3.8 Flash text row.
- Groq Qwen 3.8 returned all ten coordinate responses with no strict
  successes. This is Computer Control evidence only and does not affect the
  general image chain.
- The free OpenRouter allowance did not cover Super VL, Nano Omni or the Gemma
  vision routes. Two Groq Qwen localization cells hit Groq's per-model rate
  limit.
- Signed-in AI Studio project limits were not inspected. Quota labels are
  unchanged.

## Validation

- All 25 refreshed timing rows match decision-ready rows in the registered
  latest-run report.
- Catalog validation passed. Managed `cargo check`, `cargo fmt --check`,
  Clippy with warnings denied, and `git diff --check` passed.
  `cargo test` reported 3,952 passing unit tests, 60 ignored, and five
  passing integration tests.
- Android Full and Play unit test suites passed.
