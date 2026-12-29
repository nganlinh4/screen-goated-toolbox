---
name: run-preset-day
description: Run a Preset Day against live models, judge outputs, and safely update built-in presets, prompts, and parity artifacts.
allowed-tools: Bash, Read, Edit, Write, Glob, Grep
---

# Run Preset Day

## Sources of Truth

- Built-in presets, prompts, order, starting languages, and `shipped_prompts`
  fingerprints: `catalog/presets.json` (rules in `catalog/README.md`, section
  `# Built-in presets`).
- Cross-platform preset contract (search deadlines, output normalization,
  footnote sources, spoken text, prompt rules): `.claude/parity/preset-system.md`.
- Preset day inputs, rules, and CLI: `tests/preset-day/README.md`,
  `tests/preset-day/cases.json`, `scripts/preset_day.py`.

## Workflow

1. Check `git status --short` and preserve unrelated work.
2. Prepare and run a baseline or candidate day in the managed evidence folder.

```powershell
$evidence = "$env:LOCALAPPDATA/SGT-Development/cache/evidence"
$day = "$evidence/preset-day-2026-MM-DD"
py -3 scripts/preset_day.py prepare $day
py -3 scripts/preset_day.py run     $day
py -3 scripts/preset_day.py report  $day --against "$evidence/preset-day-<earlier-day>"
```

3. Because free-tier limits on the default model are small, run a second day
   sequentially (not concurrently, to avoid rate-limit/timeout noise) with
   backup models pinned via `--replace MODEL=OTHER`. Compare both runs:
   - If a preset fails across multiple models, fix our prompt or code.
   - If only one model fails, record it as a model-catalog/benchmark-day item.
4. Read `report.html` (including rendered HTML pages/games under `<day>/pages/`),
   judge every case against its `look_for` list, write `<day>/verdicts.json`,
   and re-run `report` so verdicts appear on the page.
5. When updating `catalog/presets.json`:
   - Keep `shipped_prompts` fingerprints for every released prompt wording so
     saved unmodified built-ins refresh automatically (`a_released_prompt_can_always_be_recognized_later`
     prints any missing fingerprint).
   - Never change the step graph of an already-released preset ID in place; add
     a new ID and retire the old one in `src/config/io_retired_presets.rs`.
   - Regenerate the shared parity vector:

```powershell
$env:SGT_WRITE_PARITY_FIXTURES = "1"
cargo test -q -- default_presets_match_the_shared_vector
Remove-Item Env:SGT_WRITE_PARITY_FIXTURES
```

6. Verify both platforms and docs before committing:
   - `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `git diff --check`
   - Android unit tests from `mobile/`: `.\gradlew.bat :androidApp:testFullDebugUnitTest --console=plain`
   - Python tests & doc checks: `py -3 -m unittest discover -s scripts/tests`, `py -3 scripts/check-docs.py`, `py -3 scripts/check_parity_spec_paths.py`
