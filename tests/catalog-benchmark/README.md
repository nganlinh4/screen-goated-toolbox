# Catalog benchmark

An opt-in Rust benchmark that sends real requests through the app's own provider
code, so its numbers describe what a user gets. It owns the evidence behind
`catalog/model_catalog.json`: quality, reliability, and full-result latency.

- Current decisions: [`RESULTS-2026-12-22-PROTOCOL18.md`](RESULTS-2026-12-22-PROTOCOL18.md)
  and the endpoint ledger [`DISCOVERY-2026-12-22.md`](DISCOVERY-2026-12-22.md).
- Feature-specific model choices (Live Translate, TTS, control, subtitles, help):
  [`FEATURE-AUDIT-2026-12-08.md`](FEATURE-AUDIT-2026-12-08.md).
- Other diagnostics: [`CAPABILITY-DIAGNOSTICS.md`](CAPABILITY-DIAGNOSTICS.md).
- Fixture origins and licenses: [`SOURCES.md`](SOURCES.md).

Keep the current decision record and the one before it. Delete older ones: git
history keeps them, and a rule that still matters belongs here or in
`catalog/README.md`, not in a dated file.

## Benchmark day

```powershell
$day = "$env:LOCALAPPDATA/SGT-Development/checkpoints/catalog-benchmark/day-2026-01-31"
py -3 scripts/catalog_model_discovery.py --output "$day/catalog-model-discovery.json"
py -3 scripts/catalog_benchmark_day.py build   $day
py -3 scripts/catalog_benchmark_day.py run     $day
py -3 scripts/catalog_benchmark_day.py recover $day
py -3 scripts/catalog_benchmark_day.py packets $day
py -3 scripts/catalog_benchmark_day.py finish  $day --reviewer "Claude agent"
```

The day contains durable evidence. Its debug executable lives under
`SGT-Development/cache/evidence/catalog-tests-<key>` and expires after 14
inactive days. Run the build command again if it expires. On this checkout the
default history reader also includes compatible legacy runs under
`target/catalog-benchmark` without moving them.

1. **Candidates.** To test uncataloged endpoints, save a superset of the catalog
   as `candidate-catalog.json` in the day folder before `build`. That debug binary
   is compiled from it; the tracked catalog never changes for a test.
   Leave out an endpoint whose terms already rule it out (paid only, dedicated
   contract, no confidentiality). Retest an earlier rejection only when its
   endpoint, price, terms, or our request changed.
2. **`run`** starts one process per independent quota: per model for Google,
   Gemini Live and Groq, one for all of OpenRouter, one for NVIDIA. It uses every
   indexed credential in `.env` (`GEMINI_API_KEY_2`, ...).
3. **`recover`** repeats only cells without a successful answer. Use it for quota
   and access failures. An overload that remains after a retry is a real result.
4. **`packets`** writes one file per case with every distinct answer and no model
   names. Judge a whole case at a time. Save `judgments-<name>.tsv` lines as
   `answer key <tab> rubric bits <tab> note`, for example `3fa9c1d2e4b7	1101	kept
   the Korean laughter`.
5. **`finish`** refuses missing or malformed judgments, then merges and registers
   the day as one logical run. It prints the scoreboard, case health, and which
   catalog timings moved enough to rewrite.

`status` shows coverage at any time. `.github/workflows/catalog-benchmark-day.yml`
runs the same shards on hosted runners when local hardware or keys are the limit.

## What is measured

| Suite | Cases | Quality score | Runs for |
| --- | --- | --- | --- |
| Text | 10 | Share of rubric checks met, judged directly | Every general text model |
| OCR | 10 | Best character similarity to a reviewed reference | Every general vision model |
| Coordinate | 10 | Point inside the reviewed box **and** accepted by the production verifier | The computer-control grounding chain, or models named with `--models` |
| Screen Translate | 7 | Share of rubric checks met | Structured-output text models; diagnostic only |

All cases go round by round, so every model meets each level under similar
conditions. Suites and rules are validated by the normal `cargo test`, which never
calls a provider. Open `review.html` before a first run to check the image inputs.

**Text.** Six of ten cases are translations into Vietnamese, the app's main text
job, from English, Korean, Japanese, and Simplified Chinese. Four cases send a
built-in preset prompt word for word, and a test fails if the preset changes.

**OCR.** Each case declares its real input origin: `screen-crop-png` for a screen
selection, `original-file` for a dropped file. Similarity ignores whitespace,
quote style, blank-form rules (`____`), and Markdown table marks, because those are
layout choices, not recognition errors. Case, punctuation, and diacritics count.

**Coordinates.** Two calls per case and never a reason to change the text or image
chains. Locator hits and verifier results stay in the attempt details.

### Reading the numbers

- **Reliability** is successes divided by every try, including overload, quota and
  malformed answers. The scoreboard prints `tries` next to the recovered count,
  because recovery hides an unreliable endpoint: 10/10 after 13 tries is not 10/10.
  A quota failure says nothing about quality.
- **Latency** is the time to the complete result, never to the first token. Text
  uses the median of the run; vision uses the OCR median over inputs of at most
  1024 px on the longest edge, which is how screen selections usually arrive.
- **Deadline.** A call must show its first text within 30 seconds, the longest the
  app waits for any attempt; no user would have seen a later one. As in the app, a
  stream may then continue while text keeps arriving. The benchmark stops an answer
  after 90 seconds and records it as a runaway failure.
- **Dead-band.** Medians of an unchanged endpoint typically differ by about 20 %
  between days. Catalog timing is rewritten only when it moves by a factor of 1.25
  or more (`minimum_timing_change_ratio`).
- **Newest run only.** Older days are never averaged in. That was tested: the last
  run predicts the next day about as well as any pooled value, and it follows a
  provider's changes sooner.
- **Two days for order.** Chain order changes only when two benchmark days agree. If
  they disagree about a chain leader, repeat that suite for the models in question in
  a separate folder instead of deciding from the newer number.
- Automatic text metrics only order the review queue.

### Keeping the cases useful

`status` and `finish` print case health. Replace a case when, on two days,

- its **spread** stays near zero: every model passes or fails it, so it costs quota
  and separates nothing; or
- its **discrimination** is negative: better models score worse, which points at a
  wrong reference or scoring rule. Fix that before trusting the suite.

Keep at least half of a suite unchanged when replacing cases. Draw new ones with
[`draw_cases.py`](draw_cases.py): each page in `scenes/` becomes an image with exact
text and boxes, and its comment says what the case tries to catch. Any change to cases,
scoring, or request shape needs a higher `benchmark_protocol_version` in
[`history-policy.json`](history-policy.json); only runs of the current protocol,
fixtures, and reasoning policy are compared.

## Request parity

Every call uses the same `translate_text_streaming` or `translate_image_streaming`
entry point as the app, with its retries, reasoning policy, vision profile, parsing
and repetition guard. If a provider's best practice changes, fix that shared code
first and then benchmark; never rebuild a payload inside the benchmark.

A run starts by refreshing the signed NVIDIA feed, so feed models are tested as the
app would offer them. Dedicated non-LLM and search-by-default services are left out.

Provider pacing is excluded from latency: at least 3.1 s between OpenRouter calls,
and per-credential minute limits for Groq. Set `CATALOG_BENCH_MIN_INTERVAL_MS` to
slow a run further.

## Focused diagnostics

These never enter catalog history. Each is an ignored test, run with
`cargo test <name> -- --ignored --nocapture`.

Diagnostics spend the same daily allowance as the app on the same keys. Before a
comparison, multiply cases, variants, and tries per model, and keep the total under
half of the daily limit in the latest discovery record. Models with a small allowance
get only the final wording, not every variant.

| Test | Purpose | Inputs |
| --- | --- | --- |
| `catalog_benchmark_live` | One filtered run without the day script | `CATALOG_BENCH_LIVE=1`, `CATALOG_BENCH_MODELS`, `_PROVIDERS`, `_SUITES`, `_OUTPUT`, `_RESUME_INPUTS` |
| `catalog_benchmark_localization_probe` | Screen Translate output with overlay images | `CATALOG_BENCH_LOCALIZATION_PROBE=1`, `_LOCALIZATION_MODELS`, `_LEVELS`, `_CASES` |
| `catalog_benchmark_search_probe` | Which models really search with these keys, using the Internet Search preset. Models named in `CATALOG_BENCH_MODELS` are tried even without `supports_search` | `CATALOG_BENCH_SEARCH_PROBE=1`, `CATALOG_BENCH_MODELS` |
| `catalog_benchmark_text_probe` | Compare prompt wording or a text request change on many models | `CATALOG_BENCH_TEXT_PROBE_INPUT` (JSON list of `id`, `instruction`, `text`, and optional `expects_json`, which sends the text unmarked), `_OUTPUT` (JSON lines), `CATALOG_BENCH_MODELS` |
| `catalog_benchmark_transport_probe` | Compare vision request shapes before changing a profile | `CATALOG_BENCH_TRANSPORT_PROBE=1`, `CATALOG_BENCH_PROBE_MODELS`, `_CASES`, `_VARIANTS`, `_OUTPUT` |
| `ocr_paired_diagnostic` | Streaming against unary for identical images | `OCR_DIAGNOSTIC_PLAN` (JSON), `OCR_DIAGNOSTIC_OUTPUT` (new file) |
| `preset_image_chain_diagnostic` | The OCR preset with its real fallback chain | `OCR_CHAIN_PLAN` (JSON) |

`OCR_DIAGNOSTIC_PLAN` holds `models` (`provider`, `model`), `cases` (`id`, absolute
`image`, `prompt`, `reference`), `variants` (`interactive-stream`, `relaxed-stream`,
`relaxed-unary`, `raw-stream`, `raw-unary`), `repetitions`, and `spacing_ms`.
`OCR_CHAIN_PLAN` holds `models` (catalog IDs in order), `image`, `prompt`, and
`reference`.

## Timing a slow call in the app

Each Windows vision call writes one `[VisionPerf]` line to the session log, without
prompt, image, key, or answer:

```powershell
Get-Content "$env:LOCALAPPDATA\SGT\logs\session.log" |
    Select-String '\[VisionPerf\]' | Select-Object -Last 50
```

A large `prepare_ms` means local image conversion; a large `provider_ms` means the
network or provider. Consecutive error and success lines with different models show
fallback delay, and `[PresetExecution]` lines give the total and the final model.
