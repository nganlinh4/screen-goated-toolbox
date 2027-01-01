# Catalogs

- `model_catalog.json`: every built-in model; see below.
- `presets.json`: every built-in preset; see [Built-in presets](#built-in-presets).
- `whisper-languages.json`: the source languages Whisper accepts.

# Model Catalog Contract

`model_catalog.json` is the single source of truth for built-in model identity,
endpoint presentation profiles, provider routing, defaults, retry chains,
capabilities, ordinary reasoning policy, ordinary vision request policy, and
display performance metadata.
Windows and Android generated catalogs must consume it; feature code must not
create a second model registry.

`realtime_transcription_labels` owns the versioned names in Live Translate's
transcription selectors. Generators and overlays consume these labels directly;
they do not substitute preset nicknames or locale-specific model abbreviations.
`realtime_s2s_model_ids` owns which selectors run direct speech translation.
Those choices use their catalog endpoint independently of the TTS model setting;
their ordinary preset audio rows retain their existing modality behavior.
`realtime_transcription_requires_source_language` lists the selectors that
transcribe only an explicitly chosen source language; Windows Live Translate
offers its transcription-language choice for exactly those selectors.
`realtime_transcription_engines` describes every canonical selector (each
alias target and listed option): `on_device_engine` names the local engine
family (see `PLATFORM_ENGINES` in `scripts/model_catalog_realtime.py`; Windows
currently implements none) or is null for a cloud selector, and `platforms` lists where it runs. Android routes offline
engines, the Gemini-key gate, and "unavailable on Android" from these fields,
never from id prefixes; the validator rejects a platform that does not
implement the named engine.

## Endpoint Profiles

`input_language_set` optionally selects the supported input-language catalog
for a transcription endpoint. `whisper` uses `whisper-languages.json`, shared
by preset controls and recorder subtitles. Auto omits the API language field;
explicit choices send catalog codes. Input hints are independent of translation
targets. The language inventory follows the upstream Whisper tokenizer:
https://github.com/openai/whisper/blob/main/whisper/tokenizer.py.

`model_profiles` is keyed by `<provider>:<exact API full_name>`. Localized name,
daily request quota, search support, default search-tool behavior, intelligence
tier, and ordinary reasoning policy live there once. Modality rows resolve the
profile from their provider and `full_name`.

This guarantees that the same provider endpoint has the same base user-facing
name and policy in text, vision, and audio lists while allowing two providers
to serve an identically named upstream model under different quotas or
policies. A model row may reference a catalog-owned `presentation_variant`
only to distinguish two behavioral rows that share the same endpoint; the
variant appends its localized suffix to the endpoint's base name. Never copy
profile-owned fields back into a model row or infer a built-in capability from
substrings in its ID/name.

## Internal ID Namespace

Built-in IDs use lowercase ASCII kebab-case:

`<provider>-<family>-<version-or-variant>-<capability>`

- Provider is first: `google`, `groq`, `openrouter`, `taalas`,
  `qrserver`, or `local`.
- Capability is last: `text`, `vision`, `audio`, or `search`.
- The API endpoint belongs only in `full_name`; never copy slashes or provider
  aliases into the internal ID.
- Omit mutable lifecycle words such as `preview`, `latest`, `experimental`,
  `stable`, and `deprecated`.
- Use numeric version components separated by hyphens (`3-5`, `1-7b`).
- IDs are immutable and never reused. An intentional namespace rewrite is a
  breaking catalog revision. Preserve saved IDs that are not currently known,
  including blank or whitespace-only IDs:
  an unresolved or wrong-modality pinned model is unavailable until it can be
  resolved or the user changes it, and must not silently dispatch to a default.
  Unresolved authored retry rows remain saved and are skipped for the current
  attempt; normal retry after a known model failure uses the configured chain.
- Do not add an in-process migration table. A future persisted-data migration,
  if genuinely required, must be a bounded versioned config upgrade with a
  removal date rather than permanent lookup aliases.

Examples:

- `google-gemini-3-5-flash-lite-vision`
- `groq-qwen-3-6-27b-vision`
- `groq-gpt-oss-120b-text`

## Localized Display Names

Every built-in localized base name is a short provider prefix plus a neutral
performance specialty. Rendered names must be unique within the provider-prefix
group in each locale, and one API `full_name` must have exactly one localized
base-name triplet across all modalities.

| Provider group | Prefix |
| --- | --- |
| Google, Gemini Live, Google GTX | `GG` |
| Groq | `G` |
| OpenRouter | `O` |
| Taalas | `T` |
| Runs on this PC (`local`; Windows only, see `docs/OFFLINE-ENGINES.md`) | `L` |
| QRServer | `QR` |

Prefer the shortest useful description, for example `GG Chuẩn`, `G Gọn`, or
`G Gọn`. A raw API/model version is not a user-facing
specialty.

Do not put modality/capability words (`Ảnh`, `Chữ`, OCR, positioning), quota or
lifecycle words (`Giới hạn`, `sắp dừng`, `thử nghiệm`), or implementation terms
such as `suy luận` in a base name. Use `Kỹ`, not `dài dòng`. Keep `Live cũ`,
`Live`, and `Dịch` as neutral specialties instead of error/OCR/machine wording.
The explicit input-transcription behavior is the narrow exception: its
catalog-owned suffix is `(Chép)`, with equivalent Korean and English suffixes.
Apply equivalent restrictions in every locale.

## Quota Labels

Built-in quota text describes daily request count only:

- Vietnamese: `<N> lượt/ngày` or `Không giới hạn`
- Korean: `<N>회/일` or `무제한`
- English: `<N> requests/day` or `Unlimited`

All three locales must carry the same count. `Unlimited` means the provider
does not publish or enforce a daily request-count ceiling for that endpoint; it
does not claim the absence of RPM, TPM, daily token, file-size, concurrency, or
account-tier limits.

The 2026-08-18 audit re-verified every built-in quota label against the active
project's signed-in AI Studio rate-limit page, Groq's official free-plan
rate-limit table, and Groq's live `x-ratelimit-*` response headers. All twenty
labels matched and none were changed. Paid-only endpoints are excluded from the
built-in catalog. Recheck the exact active project/account before changing labels
because provider tiers and project-specific limits can change.

Quota is a distinct axis from latency and accuracy, and it can disqualify an
endpoint from leading a chain on its own: a token-per-minute ceiling low enough to
throttle normal bursts makes an otherwise excellent model a poor first choice.
Worked example: at 8K tokens per minute and about 2,450 tokens per image, a model
serves roughly three images a minute, yet a round-by-round benchmark spaces its
calls about 40 seconds apart and shows 10/10. Check a chain leader with a burst.

## Performance Metadata

Every enabled built-in has:

- `intelligence_tier`: integer 1–6, rendered as one Material stat icon from
  `stat_minus_3` through `stat_3`.
- `typical_latency_ms`: positive integer, rendered in seconds.
- `performance_source`: benchmark/result identifier or a dated curated source.

Text and vision values come from `tests/catalog-benchmark/`; non-comparable
audio/local utilities use conservative dated curation. Custom/discovered models
show aligned em dashes until measured. Quality measures successful-output
capability; reliability, quota behavior, variance, and lifecycle still affect
the localized specialty and retry priority.

Catalog performance changes require a catalog-ready row in the local latest-run
report described by `tests/catalog-benchmark/README.md`. The selector uses only
the newest complete protocol-compatible run for each model, suite, endpoint,
and reasoning policy. Older runs remain auditable history but never contribute
to current values. Rewrite `typical_latency_ms` only when the new median differs by
at least the policy's `minimum_timing_change_ratio`; smaller moves are day-to-day
noise, and rewriting them hides real changes.

Text latency is the latest run's median end-to-end completion time across all
ten levels, with the app's own 30-second limit for the first text. Vision uses the
OCR row's successful inputs whose effective longest edge is at most 1024 px. This representative small-image OCR cohort owns
`typical_latency_ms`; all ten OCR levels still own accuracy and reliability,
while all-case median/P95 remain large-image stress diagnostics. Coordinate
rows are separate Computer/Phone Control evidence and never enter the general
image-to-text latency. A vision row needs at least four successful
representative cases. Reliability counts every attempt in the selected run,
including errors. Diagnose surprising results with full-result completion time,
output length, recorded image dimensions, provider retries, and quota evidence;
never substitute a different provider's result for a same-family endpoint.

Latency labels round to one decimal second and omit `.0`: `800` → `0.8s`,
`1050` → `1.1s`, `20000` → `20s`.

Expanded model lists sort globally by `typical_latency_ms` regardless of
provider, with durable model ID as the final tie-breaker. The latency column is
fixed-width, end-aligned, and uses tabular numerals. This is presentation order
only; it must never reorder runtime retry chains.

## Reasoning Policy

Every endpoint profile declares `reasoning_policy`; it is generated into both
platforms and must not be reimplemented with model-name heuristics.

- Ordinary Gemini 2.5/Robotics calls use a zero thinking budget where supported.
- Ordinary Gemini 3/Gemma calls use the provider's minimum thinking level.
- Ordinary OpenAI-compatible reasoning models use `none` where supported and
  otherwise the lowest supported level (`low`).
- OpenRouter encodes that policy as nested
  `reasoning: { effort: "<level>" }`; Groq uses `reasoning_effort`.
- Gemini Live uses its exact endpoint profile.
- Provider-managed search behavior is explicit for every supported endpoint.
- Help Assistant and Computer/Phone Control are correctness-sensitive
  exceptions and use bounded `LOW` thinking. Thought output is exposed only to
  the control runtime, never to ordinary model calls.

Live endpoint metadata explicitly owns setup thinking and finite completion.
`live_thinking: null` omits unsupported thinking configuration; it differs from a
zero budget. `live_completion: interaction-idle` requires the structural server
idle status before returning a finite response, even after a turn boundary or
partial output. The default `turn-or-generation` retains ordinary completion.
Both platforms generate these settings from the same endpoint profile.

## Vision Request Policy

`vision_request_profiles` is keyed by `<provider>:<exact API full_name>` and
must cover every enabled ordinary Google, Groq, OpenRouter, and NVIDIA vision
endpoint. It can retain reviewed request policies for disabled catalog rows
so temporarily unavailable endpoints keep their transport metadata.
It owns input-part order, media-resolution policy, fast sampling profile,
optional output-token ceiling, and structured-output wire policy. Windows and
Android generate these facts from the catalog; do not infer them from a
family-name substring.

The current policies come from production-path transport probes:

- Google vision endpoints use image-first ordering. Groq Qwen uses
  text-first ordering.
  With the image first, Gemini 3.5 Flash-Lite reads a little better (0.988 against
  0.975 on an invoice) but follows a loose instruction less well: "translate the
  text in this image" left the text untranslated in one of three answers. A prompt
  for an image therefore names the output language in its first and last line.
- Media resolution remains provider-default. Lower resolution reduced Gemini
  input-token accounting but did not produce a durable end-to-end latency win.
- Groq Qwen 3.8 uses the shared Groq-accepted subset of its documented non-thinking
  sampling profile (`temperature: 0.7`, `top_p: 0.8`,
  `presence_penalty: 1.5`) together with the separate catalog-owned
  `reasoning_effort: none`. The shared path omits `top_k` and `min_p`;
  a future per-endpoint sampling extension requires its own production-path probe.
- Ordinary vision endpoints use provider-native output limits (`max_output_tokens: null`).
  A finite ceiling is an optional endpoint contract, never a guess based on image
  area or expected OCR length. Reaching a provider limit is a failed completion,
  not a successful partial result and not evidence of endpoint ill health.
- Optional `minimum_dimension` declares an endpoint's minimum width and height.
  Proportional resampling satisfies it while retaining the selected fast model.
  Already supported image dimensions remain unchanged; an impossible aspect ratio
  fails only the current attempt. No image-size reliability heuristic reorders models.
- Admission uses actual quota feedback, not guessed image-token costs or an
  output reservation treated as consumed tokens. Provider-reported quota failures
  retain their retry hints. No fixed account-tier TPM assumption rejects a prompt.
- A model profile's optional `text_structured_output` uses the same values
  for structured text requests to that endpoint. Groq selects strict JSON
  schema when either this or the vision profile declares `strict-json-schema`,
  and otherwise keeps `json_object`.
- A model profile's optional `quality_retry_model_id` names, by model ID, the
  enabled same-provider model that one suspicious transcript chunk is retried
  on. Groq subtitle generation retries Whisper Turbo chunks this way; the build
  rejects an unknown, disabled, cross-provider or self-referencing target.
- `structured_output` is a wire policy, not a default. `prompt-only` means a
  model is asked for structure in the prompt without attaching a schema;
  `json-object` and `strict-json-schema` select documented constrained modes.
  Plain OCR normally requests plain text. The one exception is a `json-object`
  endpoint serving a non-streaming plain-text caller: those requests carry a
  `{"text": ...}` envelope and are unwrapped on the way out. The
  envelope is a wire detail; callers still receive plain text. A structural caller must provide a schema, and
  the provider adapter may attach it only when the exact profile allows it.
  Qwen 3.8 uses its documented strict JSON Schema mode for structural callers
  and keeps ordinary OCR as unconstrained plain text. Its ordinary OCR profile
  uses the catalog-selected restatement guard.

OCR catalog timing measures full-answer completion through the preset's shared
transport policy and interactive deadlines. Presentation settings do not change
the provider transport. The ten-case suite includes compact and thin text crops.
Unprofiled vision endpoints use nullable `constants.default_vision_max_output_tokens`;
reviewed specialized endpoints with unsupported ordinary-chat contracts belong
in `withdrawn_models` so signed-feed offers cannot reintroduce them.
Time-to-first-token is not benchmark evidence.

Dedicated transcription endpoints remain Audio models, not generic language
models. Gemini 3.5 Transcribe therefore has separate catalog rows for unary
audio-file processing (`google`, `gemini-3.5-transcribe`) and continuous Live
capture (`gemini-live`, `gemini-3.5-transcribe-live`). The latter may own the
continuous-audio preset default because it natively supplies corrected interim
and authoritative final events. A one-shot default change still requires a
reviewed comparable audio benchmark against the current transcription model.
Increment the benchmark protocol before registering runs after any request
profile changes.

## Search Capability

`supports_search` means the exact provider-qualified endpoint really searches
through SGT's preset request path with a free key. It preserves capability when
an explicitly search-enabled retry chain falls back, and it controls the
search-capability marker in model lists. The marker does not mean that ordinary
requests invoke search. Gemini Live endpoints may support search at the
provider but remain unmarked until SGT's Live adapter carries the opt-in search
request.

`search_tool_enabled_by_default` is the separate behavioral fact for normal
request routing. It is true only when selecting that endpoint in the normal
model path actually enables or invokes provider search. Models that search only
on request set this field to false: their quota-bearing tool is reserved for a
dedicated explicit feature path. Retired search-specialized endpoints are
removed from the model rows and recorded in `withdrawn_models` so saved IDs
cannot expose them again.

A provider's capability page is not enough for a true value: a free plan can refuse
the tool on a model that supports it, and a refused search costs the user about 4 s
before the next model is tried. Set it only for a model that answers
`catalog_benchmark_search_probe` correctly, which sends the built-in Internet Search
prompt. Remove it when a later probe is refused or keeps giving outdated facts; a
quota that is used up for the day proves neither. A user with a paid key can add the
endpoint as a custom model with search turned on.
Ordinary requests omit search tools so grounding billing/quota cannot turn a
normal model call into a quota error. Search-specialized models and explicitly
requested Computer/Phone Control turns may attach the tool through their
dedicated path.

Groq GPT-OSS 120B supports explicit browser search. That request
uses the provider's lowest compatible reasoning level; ordinary calls retain
their catalog reasoning policy. Browser search cannot combine with structured
output on Groq.

Preset processing blocks opt in with `search_enabled`. The flag follows retry
dispatch, and an enabled block fails before the provider call if the selected
endpoint lacks search capability. Retry compatibility uses the request flag,
not the failed model's capabilities: ordinary requests can fall back to any
compatible non-search-only endpoint, while explicit search remains required at
every retry. An endpoint that enables search by default also requires explicit
opt-in when it is initially selected. Selection and dispatch must agree on whether a custom endpoint's
provider adapter can actually carry its search request. Image-block search is
unavailable until the image adapter supports it and fails before provider calls.

When adding or changing an endpoint, inspect the actual production payload and
decide both fields independently. The validator rejects a default-enabled
search tool without provider support, and the shared presentation fixture locks
the exact built-in rows that may display the marker.

## Priority Policy

Default retry chains optimize interactive completion: latency is weighted more
heavily than small intelligence differences once a model clears the task's
accuracy floor. Availability and consistency are hard gates, followed by
latency, accuracy, provider diversity, quota, and endpoint lifecycle. The text
accuracy floor is a rubric share of 0.75 in the newest run. A model below it may only
close the chain, where a weak answer is still better than none. Compare availability
per try, not after recovery. A translation-only service, search-specialized model,
soon-retired endpoint, or model with nonrepresentative sparse evidence must not lead a
general chain.

Signed-feed adaptation starts after four configured text leaders or two configured
image leaders. This keeps the authored leading choices ahead of availability-only
changes without hardcoding model identities; user-pinned live rows may retain a
manually authored anchor. Adaptive priority rows display the same current feed
p50 used by the ranking formula, while Live-off and ordinary catalog surfaces
continue to show durable benchmark latency.

For NVIDIA, a verified feed is the runtime authority for endpoint availability,
accepted request control, and current latency. Clients consume the publisher's
offered set directly and must not apply a second reliability threshold. A valid
feed removes absent NVIDIA rows from Live routing and adds newly offered rows
without an app release. The reviewed withdrawn-endpoint registry remains the
separate human-quality veto; catalog benchmark tiers remain the quality input to
adaptive ordering.

Record a reviewed dated decision from the newest complete protocol-compatible
run before changing intelligence tier, latency, or default priority. Focused
quota/error recoveries may be merged into that one logical run before it is
registered; recovery fragments must never be registered as separate results.
Automatic text accuracy remains only an aid for rubric-based direct review.

## Default Adoption

`constants`, `preset_defaults`, `provider_defaults`, and `priority_chains` are
one recommendation set. Rust and Android defaults must be generated from these
sections; do not repeat provider booleans or model IDs in platform config code.

Before replacing the Windows executable, the updater snapshots the old
recommendations. After restart, it offers the one-time prompt only when preset
model slots, priority chains, or recommended providers changed. Applying it
updates changed built-in model slots, restores both priority chains, and
enables every currently recommended provider. Provider activation is additive:
never disable another provider the user already enabled. Skipping consumes the
marker and preserves all current settings.

Android has no equivalent self-update staging hook. Clean or explicitly reset
runtime settings consume the generated recommendations; persisted Android
choices remain unchanged.

# Built-in presets

`presets.json` is the single source of truth for the built-in presets of Windows
(`src/config/preset/defaults/`) and Android (`scripts/preset_catalog.py`): their
order, names, steps, prompts and starting languages. A new installation gets
them as they are here, and so does "restore defaults".

| Field of a preset | Meaning |
| --- | --- |
| `kind` | What starts it: `image`, `text_select`, `text_input`, `mic`, `device_audio` |
| `platforms` | Left out: `windows` and `android`. Android leaves out a preset without it, and its build stops at a model it does not have |
| `paste` | Types the result into the app that was in front |
| `stop_on_silence` | Recording ends by itself |
| `stay_open` | The text input stays for the next text |
| `ask_first` | The user types what to do; it is added to the prompt of the first step |
| `master` | Opens the wheel of presets instead of doing something itself |
| `connections` | `[from, to]` pairs of steps; without them each step continues with the next |

| Field of a step | Meaning |
| --- | --- |
| `type` | `input` passes the input on; `image`, `text` and `audio` call a model |
| `model` | A constant of the model catalog by name, or a model id |
| `prompt` | A key of `prompts`; `{language1}` becomes the language of the step |
| `language` | `own`, `foreign`, or a language by name; `own` when left out |
| `render` | `markdown` shows the finished result only; left out, it is formatted while it arrives |
| `stream`, `show` | Left out: only text steps stream, and all but input steps have a window |
| `copy`, `speak`, `search` | Copies or reads out the result; lets the model search the web |

Rules:

- Write each prompt once, under `prompts`, and refer to it. A long one may be a
  list of lines.
- Settings hold copies of the prompts, so when one changes, add its new
  fingerprint to `shipped_prompts` and keep the old ones; the test that fails
  prints it. A saved prompt with a known fingerprint follows the current one.
- The steps of a released preset stay as they are, because saved copies would
  not follow. For other steps, make a new preset and retire the old id in
  `src/config/io_retired_presets.rs`, which hands its hotkeys and favorite to the
  replacement.
- After a change, regenerate the shared vector with `SGT_WRITE_PARITY_FIXTURES=1`
  and the `default_presets_match_the_shared_vector` test.
