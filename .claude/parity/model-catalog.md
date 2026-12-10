# Model Catalog Presentation Parity

## Canonical Source

- Windows identity/data owner: [catalog/model_catalog.json](../../catalog/model_catalog.json)
- Naming and performance contract: [catalog/README.md](../../catalog/README.md)
- Windows presentation helper: [src/gui/model_performance.rs](../../src/gui/model_performance.rs)
- Android descriptor/presentation: [PresetModelCatalog.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/preset/PresetModelCatalog.kt), [ModelPerformancePrefix.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/ui/ModelPerformancePrefix.kt)
- Screen Recorder model transport/presentation: [subtitle types](../../src/overlay/screen_record/ipc/subtitles/types.rs), [PanelSelect](../../screen-record/src/components/ui/PanelSelect.tsx)

## Behavior Contract

- Candidate evaluation uses exact provider-qualified production profiles from
  the shared catalog on both platforms. Historical rejection does not substitute
  for a current evaluation; provisional candidates do not enter recommended
  defaults or chains until their complete benchmark is reviewed.
- The 2026-11-18 protocol-17 decisions updated the shared image default, both
  recommendation chains, and measured performance metadata. See the
  [decision record](../../tests/catalog-benchmark/RESULTS-2026-11-18-PROTOCOL17.md).
- On 2026-11-23 both Dots 3 Note free rows were disabled after OpenRouter
  reported zero serving endpoints. The catalog retains their IDs and request
  profiles and omits them from both shipped retry chains.
- Groq Qwen 3.8 returns to the image default and first image retry position
  after completing all ten protocol-17 OCR levels at the interactive deadline.
  Gemini 3.5 Flash Lite and Gemini 3 Flash follow it after same-policy recovery.
  GPT-OSS 120B leads the GPT-OSS retry pair, and Particle-1 joins the text
  catalog and chain. The
  [November 23 decision record](../../tests/catalog-benchmark/RESULTS-2026-11-23-PROTOCOL17.md)
  contains the evidence for both recommendations.
- Built-in model IDs, endpoint profiles, localized names, quotas, search
  capability, default search-tool behavior, reasoning policy, intelligence
  tiers, and typical latency come only from the shared catalog.
- Saved model IDs, including blank or whitespace-only IDs, are durable
  selections even when discovery is incomplete.
  Selectors retain and display unresolved IDs; model execution must not route
  an unresolved or wrong-modality pin to another endpoint. Authored chain rows
  survive temporary lookup failure and are skipped only for the current attempt.
  The shared persistence and discovery cases are in
  [saved-model-resolution.json](../../parity-fixtures/preset-system/saved-model-resolution.json).
- Every expanded built-in model row and every authored priority-chain row
  starts with fixed-width intelligence-stat and latency columns, followed by
  its provider icon and model text. The latency column uses tabular numerals
  and end alignment, so `3s`, `3.3s`, and `20s` share the same right edge. The
  intelligence and latency columns are one compact prefix widget with only the
  fixture-owned inter-column gap; platform default item spacing must not be
  inserted between them.
- One of six stat icons represents `intelligence_tier`. Typical latency follows the
  shared one-decimal/trimmed-zero seconds format.
- Custom and discovered models retain aligned columns and show em dashes because
  no benchmark metadata exists.
- General collapsed selectors may use the short localized name only. Priority
  rows remain visible comparison surfaces even while their selector is
  collapsed, so they always show the aligned performance prefix. The same
  prefix is required in lists, menus, locked catalog rows, usage rows, and
  recorder model options.
- Localized names preserve the provider prefix and remain unique within that
  provider-prefix group.
- OpenRouter uses the durable `openrouter-` ID namespace and the localized
  `O` prefix. Its upstream model slug stays only in `full_name`.
- The same provider + API `full_name` has the same localized base name in every
  modality. A catalog-owned presentation variant may append a localized suffix
  only to distinguish behavioral rows sharing that endpoint. The native-Live
  input-transcription rows append `(Chép)` in Vietnamese; their custom-prompt
  siblings retain the base name. Identically named models served by different
  providers retain provider-specific names, quotas, and request policy.
- Lists sort globally by latency regardless of provider, with durable model ID
  as the tie-breaker. Runtime priority/retry chains retain the relative order of
  authored rows. Eligible unpinned live-feed rows may enter before a slower
  authored fallback without truncating user-authored rows, but only from position
  5 onward for Text-to-Text and position 3 onward for Image-to-Text. The first
  four authored text rows and first two authored image rows stay ahead of
  automatic remote offers. Shorter chains do not acquire automatic offers above
  that boundary. An explicit user pin may retain its authored anchor.
- Windows and Android expose one persisted adaptive-model toggle beside each priority-chain
  title. While enabled, its formula-ranked live-feed entries render as ordinary
  selectable, draggable, removable chain rows. Moving a live row pins that row at
  its authored anchor; removing it records a chain-local exclusion. These narrow
  overrides and edits to other rows preserve Live, so every unpinned, non-excluded
  offer continues to receive availability and formula-order updates. Changing a
  live row excludes its old identity and pins its live replacement. Restoring the
  chain defaults clears its pins and exclusions. A manual edit that leaves no
  live-feed row in the chain disables Live; Add stays available. Live-off chains
  retain their authored manual order. Both platforms consume the same signed
  availability document, apply the same endpoint controls, and reject invalid,
  stale, incompatible, or unsigned documents without replacing the last valid
  cached feed.
- Feed freshness: `generatedAt` must be an RFC 3339 time or the whole feed is
  rejected. A feed steers routing only while at most 24 hours have passed since
  `generatedAt`; both platforms check this on every read, so an aged-out cache
  behaves exactly like no feed. A verified refresh that is already past that
  limit, or older than the cached feed, is refused and leaves the cache and its
  file time untouched. `parity-fixtures/model-catalog/feed-freshness.json` holds
  the shared timestamp, age and refresh cases, replayed by
  `src/model_feed/store_tests.rs` and Android `ModelFeedFreshnessTest`.
- While Live owns a priority row, its latency prefix shows the current signed-feed
  p50 used by the adaptive formula. Turning Live off restores the durable catalog
  benchmark label; ranking and its visible explanation must never use different
  latency sources.
- While Live is enabled and a verified feed plus usable credential are present,
  that signed offer set owns NVIDIA operational availability. Feed-absent NVIDIA
  rows are removed from the effective chain and generic fallback search; newly
  offered rows become immediately selectable and routable. Reviewed withdrawn
  endpoints remain the only catalog-level veto, including reviewed specialized
  endpoints whose input/output contract is unsupported by ordinary chat adapters.
- Unprofiled vision endpoints use the catalog's nullable default output ceiling
  on both platforms; null delegates to the provider's native limit. Explicit
  ceilings use `max_tokens` for NVIDIA and `max_completion_tokens` for Groq.
  Optional `minimum_dimension` is an endpoint compatibility contract, satisfied
  by proportional resampling. Image area never predicts model reliability or
  changes retry order; the benchmark includes compact and thin crops.
- Every selector projects NVIDIA inventory from the newest verified feed whether
  adaptive ordering is on or off. The Live toggle controls formula ownership of
  priority order; it never makes a stale compiled NVIDIA endpoint look available.
- Signed-feed endpoint identity includes provider, exact endpoint, and modality.
  A cataloged text row must not capture a vision offer for the same endpoint (or
  vice versa); the unmatched capability is projected as a compactly named
  discovered row with its feed latency on both platforms.
- The image `9` and text `12` counts are shipped-default preparation targets,
  never UI, persistence, or runtime limits. Users may add any number of rows.
- The chosen-model row shares the numbered drag order with concrete models.
  Existing settings and Restore Defaults place it first. A row placed above it
  can run first for any eligible preset block that uses that global chain.
  The preset retains its saved model ID and attempts that model at the chosen
  row, skipping concrete duplicates. Automatic fallback stays last.
- Live never moves an automatic offer ahead of the chosen-model row. Models
  explicitly placed above it retain their relative order while available.
  The shared cases are in
  [preset-attempt-order.json](../../parity-fixtures/preset-system/preset-attempt-order.json).
- A benchmark-qualified built-in endpoint becomes selectable
  on Windows and Android from the same catalog revision; neither platform may
  hide it behind a platform-local allowlist or duplicate its fallback placement.
- Default retry-chain heads use the newest reviewed complete-result evidence.
  Once a model clears the general-task quality and reliability floor, lower
  end-to-end latency wins; a newer endpoint may replace its predecessor at the
  head only after the production request path shows no output-restatement defect.
  A clean but less-proven successor occupies the second slot until that evidence
  is complete.
- The 2026-09-16 protocol-15 checkpoint keeps Qwen 3.8 as both generic heads.
  Flash Lite 3.1 leads the Google text fallbacks; Flash Lite 3.5 is the immediate
  image fallback. Gemini 3.8 Live is a text fallback. Quality, reliability and
  representative OCR completion latency own these choices; coordinate evidence
  remains separate and does not change the control chain.
- The 2026-09-21 protocol-16 checkpoint keeps Qwen 3.8 as both generic heads
  and keeps Gemini 3.5 Flash Lite as the immediate image fallback. Gemini 3
  Flash now precedes 3.1 Flash Lite for image fallback after returning 9/10 OCR
  results with higher reviewed similarity and lower representative latency.
  Gemini 3.8 Flash moves ahead of 3.8 Live and 3.5 Flash in the late text stack.
  Shared project/account quota exhaustion does not retire established rows.
- The 2026-09-21 lifecycle checkpoint withdraws Groq Compound and Compound Mini
  at their provider shutdown. The Search preset falls back to Gemini 3.1 Flash
  Lite through the existing explicit-search path; retired provider-managed
  search endpoints do not remain selectable on either platform. It also vetoes
  NVIDIA Nemotron 3 Nano Omni reasoning after a complete protocol-16 ordinary
  vision row produced no usable OCR result and no strict coordinate success.
- The 2026-10-18 protocol-16 checkpoint retains Qwen 3.8 as both generic heads
  and Gemini 3.5 Flash Lite as the immediate image fallback. Flash Lite 3.5
  becomes the first Google text fallback; the canonical 3.6 Flash replaces
  its 3.5 alias in the text chain. The complete dots 3 Note text row replaces
  the less reliable OpenRouter Nemotron tail. Gemini 3.8 Live precedes 3.8
  Flash for text, and 3.1 Flash Lite moves to the image tail after four OCR
  timeouts. Gemma 4 26B's vision row is disabled after ten OCR timeouts;
  its text row and endpoint profile remain available. NVIDIA Step 5's current
  ordinary profile is withdrawn for reasoning leakage in all ten text outputs.
  Feed availability cannot override that reviewed veto. Existing tiers remain
  curated; automatic OCR similarity does not assign intelligence tiers. Control,
  audio, explicit-search defaults and persisted user choices remain separate.
- The 2026-10-29 protocol-16 checkpoint keeps every head and leading fallback.
  Gemini 3.8 Flash moves to the tail of both generic chains after a complete
  run returned 5/10 text and 0/10 OCR answers under provider overload, and
  dots 3 Note now precedes it for text. The OpenRouter Nemotron 3 Super free
  route is withdrawn because the provider retired it; the NVIDIA-hosted
  Nemotron row is unaffected. Latency metadata, and therefore interactive
  deadlines, refresh from rows with at least eight of ten successful cells.
- Every model-selection surface, including the Android node editor, observes
  live-feed revisions and applies the shared provider-enabled predicate. A
  newly offered NVIDIA endpoint therefore appears without reopening the editor,
  while disabling NVIDIA removes it from selectors without deleting persisted
  chain choices.
- Architecture never implies general capability. Translation-only, search-only,
  embedding, and other dedicated endpoints remain outside generic Text-to-Text
  priority chains even when implemented as LLMs and even when they pass their
  dedicated task suite.
- Gemini 3.5 Transcribe owns two distinct Audio rows: the `gemini-live` row uses
  the dedicated WebSocket endpoint for continuous capture, while the `google`
  row uses unary audio-file transcription. The continuous-audio preset defaults
  to the dedicated Live row. One-shot transcription remains on Whisper until a
  comparable reviewed audio benchmark supports a default change.
- Lifecycle-disabled modality rows retain their durable catalog identity but
  are excluded from selectable generated catalogs and retry chains on both
  platforms. Ordinary vision request profiles cover enabled rows only.
- A provider-qualified withdrawal removes every modality row and request
  profile for that endpoint. Windows and Android consume the same withdrawal
  set, so neither platform may expose a stale modality through a local allowlist.
- Quota labels mean daily request count and use only the localized daily-count
  form or localized Unlimited form.
- `supports_search` marks endpoints whose search tool is usable through SGT's
  explicit preset path. The model-list search marker follows this capability on
  both platforms; it does not mean ordinary requests invoke search.
  `search_tool_enabled_by_default` separately controls normal request behavior.
  Quota-bearing Google grounding remains explicit-feature-only. Provider Live
  search support stays unmarked while SGT's Live adapter cannot carry the
  opt-in search request. Retired search-specialized endpoints do not leave a
  marker-bearing catalog row.
- Groq GPT-OSS 20B and 120B use the provider's browser-search tool only on
  explicit search blocks. Search requests require low reasoning and cannot
  combine with structured output; ordinary calls keep their fast policy.
- Search presets mark the exact processing block with `search_enabled`. Both
  platforms carry that flag through retry and provider dispatch, enable Google
  Search only on the explicit Gemini request path, and reject an enabled search
  request if the selected endpoint lacks search capability. Ordinary blocks
  continue to omit provider tools even when they use the same endpoint.
- Retry compatibility follows the request's search flag on every attempt, not
  the previous model's capabilities. An ordinary request may use any compatible
  non-search-only candidate; an explicit search request may use only a candidate
  whose adapter can carry the search request. If no such candidate is available,
  stop without dispatching a request that omits the requested tool. Image-block
  search is unavailable until its adapter supports it and fails before dispatch.
  Custom endpoint overrides must agree with the actual adapter and request
  validation rather than promising an unsupported tool.

## Failure And Recovery

- Invalid built-in tiers, missing latency, invalid ID grammar, wrong localized
  prefix, forbidden category/lifecycle naming, duplicate rendered names,
  malformed or unreferenced presentation variants, malformed quota triplets, a
  default search tool without provider support, or provider-incompatible
  reasoning policies fail catalog generation.
- Unknown persisted IDs do not alias or migrate. They remain saved, and an
  unresolved or incompatible pinned model stops before dispatch until it is
  discovered or the user changes the selection.
- A verified feed cache is replaced atomically when the filesystem supports it;
  a same-directory replace is the compatibility fallback. Lack of atomic-move
  support must not prevent a valid signed refresh from becoming active.
- Removing an unavailable endpoint removes its profile and model rows atomically;
  recommended chains may replace it only with another enabled, benchmarked row
  already owned by the shared catalog.
- A model without successful benchmark evidence may remain selectable, but its
  reliability warning and retry position must not imply measured stability.
- Catalog decisions use only the newest complete protocol-compatible benchmark
  row for each model, suite, endpoint, and reasoning policy. Older runs remain
  auditable history but never contribute to current latency, accuracy, or
  reliability values.

## Fixtures

- Shared fixture: [parity-fixtures/model-catalog/presentation.json](../../parity-fixtures/model-catalog/presentation.json)
- Windows tests: [model_config/tests.rs](../../src/model_config/tests.rs),
  [model_feed/tests.rs](../../src/model_feed/tests.rs) and
  [model_performance.rs](../../src/gui/model_performance.rs).
- Android tests: [PresetRepositoryTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/preset/PresetRepositoryTest.kt),
  [TextApiClientTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/preset/TextApiClientTest.kt) and
  [ModelPerformancePrefixTest.kt](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/ui/ModelPerformancePrefixTest.kt).
- Screen Recorder tests: [modelPerformance.test.ts](../../screen-record/tests/unit/modelPerformance.test.ts).

## Deviations

- Screen Recorder uses fixed flex columns inside its shared select component.
- Windows uses egui fixed-size labels and Android uses fixed-width Compose text.
  The visual primitives differ; ordering, values, and formatting do not.
- Android uses native Compose controls while Windows uses egui controls; the
  signed feed, adaptive merge, pins, exclusions, and persistence semantics are
  shared behavior.
- A signed feed names both its wire schema and the operational-availability
  contract that admitted its candidates. Windows rejects feeds using obsolete
  availability semantics; signature validity alone does not make stale evidence
  current. Preset samples may exercise the monitor, but no preset-specific
  result can admit or remove a model from a whole Text-to-Text or Image-to-Text
  catalog. Durable quality remains owned by the catalog benchmark.
