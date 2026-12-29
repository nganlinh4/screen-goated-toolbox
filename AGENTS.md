# SGT Agent Rules

## Prime

- Work from repo root. Read nearest subsystem doc before edits.
- User scope wins. Preserve dirty/unrelated work. Never reset or overwrite it.
- Nontrivial task: state exact check first. Test competing causes. Verify with code, logs, tests, or renders.
- Hard result with `reasoning_output_tokens` exactly `516`, `1034`, or `1552`: distrust; rerun/second-pass.
- Hard Codex work: `model_reasoning_effort=xhigh` unless user asks speed.
- No filler. Short, concrete updates. Outcome first.

## External workspace hygiene

- **ALLOWED STORAGE ROOTS — STRICT BAN**: SGT code, tests, scripts, and agents
  may only store project files inside these three canonical roots (plus standard
  OS `Downloads` for explicit user exports):
  1. `%LOCALAPPDATA%\screen-goated-toolbox` — ALL live Windows app data
     (`config_v3.json`, `history.json`, `bin/`, `components/`, `recordings/`,
     `webview_data/`, `logs/`, `crashes/`, `pages/`, `pointer-gallery/`, etc.).
     Legacy `%LOCALAPPDATA%\SGT` and `%APPDATA%\screen-goated-toolbox` are
     auto-migrated here once at startup.
  2. `%TEMP%\screen-goated-toolbox` — ALL short-lived runtime and unit-test
     scratch (never call raw `std::env::temp_dir()` in production code or create
     loose `sgt-*` / `screen-goated-toolbox-*` folders in `%TEMP%` root; use
     `crate::paths::app_temp_dir()` / `crate::paths::TestTempDir`).
  3. `%LOCALAPPDATA%\SGT-Development` — ALL developer caches, staging,
     performance/evidence runs, checkpoints (`checkpoints/`), and temporary Git
     worktrees (`worktrees/`). Prune stale caches with `scripts/clean-dev-cache.ps1`.
  Creating any other top-level folder under `%APPDATA%`, `%LOCALAPPDATA%`,
  `%TEMP%`, `%USERPROFILE%`, or `C:\WORK` — including legacy `AppData\Local\SGT`,
  `AppData\Local\ScreenGoatedToolbox`, `AppData\Local\SGT-Checkpoints`,
  `AppData\Roaming\screen-goated-toolbox`, `AppData\Roaming\Screen Goated Toolbox*`,
  standalone sibling clones, or nested worktrees inside this repo — is banned
  (enforced by `src/source_contract_tests.rs`).
- For cleanup outside this repo, inventory project-related worktrees, managed
  development caches, temp roots, app data, and user export locations. Do not
  assume the latest task is the whole scope.
- Classify each target by ownership and use: disposable scratch, reusable build
  input, active app state, user export, credential, or uncertain data. Check Git
  status and running processes before removing a worktree or runtime state.
- A cleanup request authorizes removal of verified disposable artifacts without
  per-path confirmation. Resolve each target and confirm it is inside the named
  cleanup root before recursive deletion. Use `git worktree remove` for clean
  worktrees and `git worktree prune` for stale metadata; never force-remove a
  dirty worktree or erase uncertain user data based on its name or age alone.
- Finish development and release work by removing task-owned failed downloads,
  temporary manifests, and isolated smoke state after their checks pass. Retain
  live app data, credentials, user exports, and immutable published assets.
  Report any intentionally retained external artifacts and why they remain.

## Code

- Rust edition 2024. Windows app. `eframe` + `wgpu`; WebView2 mini apps; Android companion.
- Max 600 lines per source file. Split by responsibility before limit.
- Use `anyhow::Result`. Remove dead code. Never add `#[allow(dead_code)]`.
- No warnings. No incident-, app-, site-, person-, game-, model-run-, or language-specific hacks in reusable code, prompts, comments, or tests.
- Prefer general capability/state invariants. Unknown future integrations must keep working.
- UI ICONS — REQUIRED: use downloaded Material Symbols; never hand-author, trace,
  or paste icon SVG/path data. Native egui: `node scripts/add_egui_material_icon.mjs
  <material-symbol-name> <RustIconVariant>`. Screen recorder: `node
  screen-record/scripts/add_material_icon.mjs <material-symbol-name>`. Shared
  Android/offline-web catalog: `bash scripts/download_material_symbols.sh <name>`.
- Creation (Image to 3D, Image to SVG): the creation backend is external. This
  repo owns the creation frontend (`3d-generator-ui/`, `image-to-svg-ui/`, the
  overlay windows, the host client/IPC side) and the delivery steps: the app's
  download-and-verify path, the delivery contract, and the staging, packaging
  and publish scripts the backend repo uses to update and publish. Backend
  internals (its browser/CDP use, HTTP clients, model decoding, preparation and
  retry policy) are out of scope: do not implement, test, document, or audit
  them here. Creation code, docs, fixtures, and tests contain only product
  behavior, stable public contracts, and delivery invariants; no real-run
  artifacts.
- `libs/egui-snarl` and `libs/egui-scale` are disposable ignored checkouts. Never
  edit them as source of truth; update their tracked patch files under `scripts/`,
  then recreate and validate them with `scripts/setup-egui-snarl.ps1`.
- Use `rg`. Use `apply_patch`. Keep git operations non-destructive.

## Verify

- Verification commands are development and CI work, not release or packaging
  work. Run the narrowest relevant check while implementing, and run broader
  suites once at a development checkpoint when the changed subsystem requires
  them.
- Rust development checkpoint: `cargo test`; `cargo clippy --all-targets -- -D warnings`.
- CI (`.github/workflows/development.yml`) runs root fmt/clippy/tests, JS and
  Python unit suites, recorder UI lint/typecheck/tests, Android unit tests, and
  unused-dependency checks. Keep it green; it never publishes or uses secrets.
- Native package checkpoint: `python -m scripts.check_native`; ownership and
  selection are documented in `native/README.md`.
- Development hygiene: `cargo fmt`; inspect `git diff --check`.
- Target-sensitive development: `scripts/validate-windows-targets.ps1`.
- Frontend development: run package typecheck/tests named in subsystem README.
- A request to build, package, draft, or release never authorizes rerunning
  development tests, lint, target validators, performance comparisons, binary
  ownership reports, browser/provider investigations, UI harnesses, or evidence
  capture. Follow `docs/RELEASING.md` and validate only release inputs, delivery
  contracts, canonical artifacts, and final artifact smoke behavior.
- Docs: verify every path/command against current tree. Do not edit vendored upstream docs unless SGT owns overlay note.
- Real UI acceptance is complete only after the repaired build succeeds
  end-to-end and its committed artifact is validated. After each failure,
  inspect fresh evidence, diagnose, repair, run focused checks, and rerun with a
  new evidence directory. Never abandon the rerun because an earlier repair
  also failed. Stop only for a safety boundary or a genuinely external blocker;
  report that state as blocked, never passed or complete.

## Computer Control

- No specific examples, sample requests, task recipes or use-case lists in Computer Control instructions, prompts, tool descriptions, comments or docs. Describe capabilities, required state, effects and verification.
- Treat user tests as evidence. Fix the shared cause or record the limitation. Never add a special case, tool or prompt paragraph just to pass a scenario. Reuse existing capabilities and remove redundant guidance.
- Before changing Gemini Live or Decision behavior, read `docs/COMPUTER_CONTROL_MODEL_FINDINGS.md`. Reuse the recorded measurements and update them when new evidence changes a conclusion.
- Must follow `docs/COMPUTER_CONTROL_DEVELOPMENT.md`.
- LIVE TESTS — REQUIRED: the owner does them. Launch the build, wait for the owner's test, then read its log and fix the general cause. Work with code, unit tests and logs; never take the screen, mouse, keyboard or foreground to try the feature yourself.
- Only when the owner asks for a live test and has left the PC to it: use real programs and real pages, never a fake UI, mock page or test site. Note the state before, do only what can be undone, restore everything and report what could not be restored.
- Do not tune prompts or code until one model run passes. Models vary from run to run; improve what holds for every task: the information they get, checks of real effects, and recovery.
- The model owns language meaning. No phrase/keyword gates or reroutes; code decides only about structure and effects.
- No confirmation prompts, permission gates or lockouts, by the owner's decision. In exchange, Escape, the mouse, speech and Stop must end work at every moment, also while a model thinks. Do only what the request covers, never replace or lose existing data silently, and report every effect honestly.

## Windows ↔ Android

- Windows behavior canonical for parity features.
- Before parity change: update `.claude/parity/<feature>.md` and shared fixture under `parity-fixtures/`.
- Use `.claude/skills/enforce-mobile-parity/SKILL.md`.
- Port Windows state/HTML contract; thin platform shim only. No guessed mobile redesign or duplicated core logic.
- Divergent glue, repeated fixes, or parity monolith: rewrite from canonical Windows architecture.
- Android rules: `mobile/AGENTS.md`. Workflow and machine paths: `mobile/README.md`.
- For Android Video Downloader, follow the dependency routing in
  [mobile/AGENTS.md](mobile/AGENTS.md#owned-downloader-dependency) before
  choosing where to fix the issue.

## Screen Recorder

- Semantic kebab-case class on JSX elements.
- Preview = export. One parameter/math source; no separate look tuning.
- Background catalog: `screen-record/src/config/shared-background-presets.json`.
- UI icons follow the repository-wide required download rule above.
- Cursor packs: single clipped `44x43` SVG per cursor; mirror dev + packaged assets; verify preview/export parity.
- UI work: `.claude/skills/update-frontend/SKILL.md`.

## Catalog Work

- Models: use `.claude/skills/update-model-catalog/SKILL.md` for the unified
  discovery/benchmark day, then `.claude/commands/manage-model-catalog.md` for edits.
- Built-in presets: `.claude/commands/run-preset-day.md` for preset day and
  `catalog/presets.json` edits.
- Recorder backgrounds: `.claude/commands/manage-background-presets.md`.

## Optional Component Delivery

- Before changing a downloadable mini-app, worker, runtime, model package, or
  external-tool contract, read `docs/COMPONENT_DELIVERY.md`.
- A source change that changes packaged bytes requires rebuilding only the
  affected deterministic package. Upload the newly content-addressed asset to
  the append-only `sgt-runtime-bundles` release, read it back, update the exact
  size/SHA-256 delivery contract, and only then build the host release.
- Never overwrite or delete a published asset while a released host can
  reference it. If rebuilt bytes have the same hash, do not upload a duplicate.
- Debug and release hosts use app-selected external delivery contracts. Do not
  add local package fallbacks, floating URLs, self-updaters, or bundled payloads.
- Iteration packages belong in the bounded external SGT development cache. Use
  the mutable `sgt-runtime-staging` prerelease only for a current remote test
  candidate; an opted-in debug build may consume its exact read-back-verified
  contract from an isolated runtime-state root.
- Staging candidate uploads/replacements, read-back verification, and isolated
  debug contract selection are authorized development steps. Do not request
  separate approval for them. Building and promoting component artifacts to
  append-only `sgt-runtime-bundles`, verifying read-back, and updating tracked
  delivery contracts are also authorized without separate approval, including
  hosting component assets on a GitHub release. Only publishing, promoting, or
  uploading a new production SGT application version requires explicit user
  authorization. Component delivery is not an application release. Uploading
  private/customer data is not authorized.
- Promote tested bytes once to append-only `sgt-runtime-bundles`. Production
  promotion must download and hash staging, upload without overwrite, read back
  and hash production, then update the reviewed tracked contract. Release builds
  must fail if any staging channel or URL is selected.
- A tracked contract change also increments `sequence` in
  `component-delivery/update-catalog-v1.sources.json`. A downloaded catalog
  overrides compiled contracts only at an equal or higher sequence, so without
  the bump a dev build keeps running the old catalog's components.
- A component that changes a host protocol (for example recorder settings
  protocol 2) must never reach hosts that speak the old one. The catalog that
  first offers it sets `minHostVersion` to the first host version speaking the
  new protocol; released hosts keep their compatible component.
- First use/update must verify, install, and then open automatically. Removal
  must stop the owning UI/process, wait for leases, and delete only receipt-owned
  unchanged files.

## Docs Map

- Product/build: `README.md`, `docs/DEVELOPMENT.md`.
- Release: `docs/RELEASING.md`.
- Subsystem details: nearest `README.md`; keep one owner per fact.
