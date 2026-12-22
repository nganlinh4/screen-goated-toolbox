---
name: benchmark-model-catalog
description: Run one unified model-discovery and production-path benchmark day, review model quality with explicit reviewer provenance, and apply verified catalog decisions for Screen Goated Toolbox.
---

# Benchmark Model Catalog

Discovery is the first phase of a benchmark day, never a separate workflow. The
same session verifies current provider state, benchmarks every runnable general
model, performs direct quality review, audits production request parity, and then
applies evidence-supported decisions to the shared catalog.

## Start

1. From the repository root, read `.claude/commands/manage-model-catalog.md`, `catalog/README.md`, `tests/catalog-benchmark/README.md`, and `tests/catalog-benchmark/history-policy.json` completely.
2. Inspect `git status --short`; preserve unrelated work.
3. Invoking this skill, including a request to do benchmark-day, authorizes the complete discovery, provisional-profile, benchmark, review, and catalog-update workflow. Apply evidence-supported performance metadata, admission/withdrawal, default, and retry-order changes without asking for separate confirmation. Honor an explicit report-only or no-changes request.
4. For cross-platform catalog changes, read `.claude/skills/enforce-mobile-parity/SKILL.md`, `.claude/parity/model-catalog.md`, and the affected feature parity spec before editing.

## Unified discovery phase

- Run `py -3 scripts/catalog_model_discovery.py --output <report.json>` first.
  It queries authenticated list-model APIs across every configured credential,
  verifies cross-key inventory consistency, reconciles machine-readable
  first-party free-tier pages, and records exact endpoint IDs and observation
  time without exposing credentials or changing the catalog.
- Routine discovery is browserless. Use browser control only when an API and
  machine-readable first-party page disagree, a page cannot be parsed, lifecycle
  or general-purpose capability remains ambiguous, or exact authenticated project
  limits are required. API visibility alone is never free-tier or general-purpose
  proof.
- Use only current first-party documentation, provider list-model APIs, and the
  authenticated console fallback. Record the observation date and exact endpoint ID.
- Google: inspect the signed-in AI Studio project limits and official
  [rate-limit](https://ai.google.dev/gemini-api/docs/rate-limits), model,
  lifecycle, API-version, and capability pages. Rate limits are project- and
  model-specific.
- Groq: inspect official
  [supported-model](https://console.groq.com/docs/models) and
  [rate-limit](https://console.groq.com/docs/rate-limits) pages plus account-visible
  list-models and structural response headers. Limits are enforced at organization
  and project/model scopes; adding keys in one project does not invent quota.
  Intersect `GET /openai/v1/models` with the official Free Plan table; keep
  API-only IDs as review findings instead of silently qualifying them.
- OpenRouter: define free only from parseable zero prompt and completion pricing;
  confirm the current [shared free allowance](https://openrouter.ai/docs/faq).
  Its free request allowance is account-wide, so keep one provider-wide shard.
  Read each candidate's route page: a route that forbids confidential or personal
  data cannot carry screenshots or selected text, so do not spend quota on it.
- NVIDIA: verify the current
  [hosted LLM API](https://docs.api.nvidia.com/nim/reference/llm-apis), then refresh
  the signed availability feed before selection. Benchmark every
  currently offered curated or discovered general endpoint with the feed's verified
  reasoning control. Do not turn a narrow preset sample into catalog-wide quality.
- Treat missing access, quota exhaustion, lifecycle removal, and malformed request
  policy as different findings. Never expose credentials or authenticated URLs.
- Reconcile every discovered endpoint with prior decision records and the current
  disabled/withdrawn catalog state by exact provider and API identity. Record the
  prior reason, any later reversal, and this run's disposition. A rejection is not
  permanent, but retest it only when something changed: the endpoint, its price or
  terms, its upstream health, or our request. When the user asks for all candidates,
  retest every eligible endpoint. Keep paid-only and incompatible dedicated
  contracts explicitly accounted for instead of silently dropping them.

Generate the current OpenRouter inventory with:

```powershell
py -3 .claude/skills/update-model-catalog/scripts/openrouter_free_models.py
```

Provider rankings shortlist candidates; only the production-path benchmark owns
SGT performance evidence.

## Verify request parity before judging output

1. Compare discovery with `catalog/model_catalog.json` by provider plus exact `full_name`.
2. Check endpoint URL, modality, input part order, MIME handling, streaming mode,
   output ceiling, schema mode, sampling, search tools, and the provider's lowest
   supported reasoning control against current first-party docs.
3. Trace the benchmark call through the same Rust `translate_text_streaming` or
   `translate_image_streaming` entry point as the application. The benchmark must
   inherit production retries, feed/catalog reasoning controls, vision profiles,
   parsing, and repetition protection; never reproduce the payload separately.
4. If current best practice changes, repair the shared production adapter/profile
   first so operation and benchmark change together, then bump the protocol.
5. Exclude paid-only, dedicated non-LLM, and search-by-default services from the
   general suite; test dedicated capabilities only through their own contract.

Do not infer sibling capabilities from a family name. Capability and default behavior are separate catalog facts.

## Capability coverage and feature-specific reasoning

For each evaluated endpoint, record documented capabilities separately from
tested SGT uses. For the general catalog baseline, retain the lowest supported
reasoning setting while checking applicable text, vision, audio, native tool
calling, and session behavior. An
untested capability remains untested; an ordinary text/OCR rejection does not
reject the endpoint for every feature. Dedicated contracts need their own
feature-path evidence before admission or rejection.

Before attributing a failure to model quality, inspect actual wire image
dimensions and resolution, tool declarations, output parsing, completion signals,
and deadlines. Distinguish service-error output from an incorrect task answer.
Use paired diagnostics to separate adapter limitations from endpoint behavior;
do not silently replace the preserved baseline. Higher reasoning is a separate
experiment, never a substitute for evaluating the general catalog's supported
fast mode. Feature-specific evaluations follow the feature's quality and latency
requirements: Computer/Phone Control may use the strongest supported reasoning
setup. Preserve the fast baseline and report each configuration separately;
do not impose the general catalog's speed policy on control admission.

Control candidates need native tool and grounding evidence as well as real
runtime acceptance. Report locator hits, verifier false accepts, full-task
success, and completion latency separately. Removing a grounding model requires
evidence for the replacement's coordinate accuracy and fresh-frame validation,
not merely better narration or a higher general text score.

The opt-in [Live capability diagnostics](../../../tests/catalog-benchmark/CAPABILITY-DIAGNOSTICS.md)
exercise ordinary requests, native tool grounding, and full-catalog tool
sequencing without admitting provisional endpoints. Their results remain
diagnostic until the applicable feature's production acceptance passes.

## Run the benchmark day

Follow the steps in `tests/catalog-benchmark/README.md`. They use one script,
`scripts/catalog_benchmark_day.py` (`build`, `run`, `recover`, `status`, `packets`,
`finish`); do not copy helper scripts between day folders or time ad hoc requests.

1. Prepare exact production profiles for uncataloged candidates in the day's
   `candidate-catalog.json`. The enabled catalog is not the discovery boundary, and
   the tracked catalog is never swapped for a test build. If another session is
   building in this tree, use a separate git worktree and target directory.
2. Run all ten round-major levels for every runnable general model, including
   NVIDIA feed candidates. A single easy prompt may screen a candidate but never
   ranks one.
3. Preserve request errors, malformed responses, overloads, and quota failures.
   They are reliability evidence, not latency samples. Recover missing cells into
   the same logical run and report what stays missing.
4. Judge every text and localization answer directly, one case at a time across all
   models and without model names. Mark each rubric item met or not met; the share
   of met items is the quality score. Before failing a whole model, check that our
   request, parser, or deadline did not cause it.
5. Rank by the complete result only, never time-to-first-token. Keep ordinary
   reasoning disabled or at the endpoint's documented minimum.
6. Run `catalog_benchmark_search_probe` for the search default and its fallbacks.
   Ordinary calls omit the search tool, so nothing else shows a free-key refusal.
7. Read case health. Replace saturated or inverted cases as the README describes,
   and prune rules or records that no longer change a decision.
8. Budget baseline, verifier, retry, and supplemental calls before starting.
   Several keys do not prove independent allowances.

`.github/workflows/catalog-benchmark-day.yml` runs the same shards on hosted
runners. It benchmarks the pushed revision only, so provisional candidates and
uncommitted harness changes need a local run.

Do not update vision latency without the catalog policy's minimum representative successful small-image cohort.

## Apply Decisions

Edit `catalog/model_catalog.json` as the sole owner. Update all affected sections together:

- endpoints and endpoint profiles;
- localized names, quotas, intelligence, reasoning and search behavior;
- modality rows and vision request profiles;
- constants, provider defaults, presets, and retry chains;
- lifecycle data and aliases where permitted.

Rewrite a timing only when `finish` marks it `apply`. Write
`DISCOVERY-<date>.md` and `RESULTS-<date>-PROTOCOL<n>.md`, point the benchmark
README and parity spec at them, and delete records older than the previous one.

Order retry chains by the Priority Policy in `catalog/README.md`, and only when two
benchmark days agree. Keep authority-bearing Computer/Phone Control on its separate
validated chain.

Update parity specs, fixtures, focused assertions, and post-update recommendation expectations with the same decision. Never create a second platform model registry.

Close the discovery ledger before claiming completion: each eligible endpoint
must have complete benchmark evidence and an admission/rejection decision, or an
explicit current access/quota/contract blocker. Separate never tested, previously
rejected, retested, and excluded endpoints. Do not describe an enabled-catalog
subset as the complete benchmark day. Apply evidence-supported catalog
changes and report unresolved gaps precisely. Preserve reviewer provenance;
agent review must never be described as human sign-off.

## Validate

Run at minimum:

```powershell
py -3 scripts/generate_android_preset_model_catalog.py --manifest-source catalog/model_catalog.json --validate-only
.\run-dev.ps1 -SkipFrontendBuild -SkipCacheMaintenance -CargoCommand check
cargo fmt
cargo test
cargo clippy --all-targets -- -D warnings
git diff --check
```

For generated Rust output or mapping changes, follow the generator-schema bump
in `.claude/commands/manage-model-catalog.md` before the managed warm-cache
check. A clean target alone does not validate stale build-script behavior.

Run Android checks from `mobile/README.md` when generated Android behavior or a shared parity contract changes. Report discovery evidence, accepted/rejected candidates, benchmark coverage and quota gaps, catalog/default/priority changes, and validation results.
