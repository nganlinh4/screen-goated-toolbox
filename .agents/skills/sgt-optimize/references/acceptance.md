# Checkpoint a case and continue

## Decide

- Keep the endpoint, fixture and quality checks independent of implementation. Compare matched builds with recording off. Inspect tail latency, sample spread, peak cost, steady-state drift and time to recover where relevant. If the result is noisy or below clock resolution, say so. Never subtract a guessed recording cost.
- Treat correctness, ownership, stable interaction and output fidelity as constraints. Reject changes that silently defer work into the next action or trade an important regression for a local speedup. Narrow or undo only your own unsuccessful edits. Add the smallest regression check that would have failed previously.
- Run focused checks as you iterate, then the AGENTS.md and subsystem checkpoints. Rerun failures with the repaired artifact and fresh end-to-end evidence. After recovery require output from the new instance. Check late callbacks through teardown. Distinguish fixtures, native integration, real interaction and shipping measurements.
- Report the action, before/after with units and repetitions, practical effect, evidence, limitations and unresolved findings. Separate performance gains from independently tested usability fixes. Preserve small conclusions and links. Large reports, clips and traces expire under the managed cache policy. Remove owned transient builds and test state after checks.

## Record just the tested scope

From the repository root, set `$opt = '.agents/skills/sgt-optimize/scripts'`. Use the run and artifact from [measurement](measurement.md). Store proof as a nonempty file directly inside that run. Use `generate-report.py` after finishing the measurements or an independently verified test log. Avoid sensitive information in summaries.

```powershell
py -3.12 -B "$opt/inventory.py" finish $run --artifact $exe --check speed=pass --evidence report.html --probe storage-scan --signal fixed --seconds 25 --summary "Replace with the measured case, outcome and limitation"
```

Use `--check` once per tested facet (speed, resources, stress, visual, recovery, size). Mark each pass, fail, blocked or inconclusive. Never extrapolate from a subset to a whole feature. Use a stable probe name per distinct check. Only a verified pass of that probe and facet clears its failure. Include the result, limitation and next useful question in `--summary`. Record actual cost in seconds (otherwise elapsed session time) and the primary outcome once per run.

`finish` closes just this measurement. `list <flow>` shows open failures and recent conclusions even after evidence expires. Changed or 30-day-old results become stale. Checkpoints stay in `%LOCALAPPDATA%\SGT-Development\checkpoints\sgt-optimize`. Reassess the next lead against current conditions and proceed without waiting for user input.

| Signal | Interpretation |
|---|---|
| fixed / caught | Verified repair / confirmed issue still open |
| clean | Useful coverage with no problem found |
| duplicate | Another check proved the same behavior at lower cost |
| noisy / blocked | Measurement unreliable / genuine prerequisite missing |

## Keep this skill small

During the hunt, `list` and `finish` flag maintenance after five recorded runs or 14 days with new evidence. Review then and continue the hunt. Review sooner when a probe misleads, an upstream command changes, or two checks overlap. This is invocation-driven. No service or recurring load. Skip mutations in audit mode.

1. Run `py -3.12 -B "$opt/inventory.py" review` for probes with new evidence. Add `--all` for the full window of eight observations per flow. Check cost, false positives, missed regressions and which fix each step informed.
2. Act on demonstrated issues. Repair broken probes. Merge duplicated instructions or checks after confirming the cheaper path catches the same failure. Move low-yield expensive work behind a concrete trigger. Keep safety, data integrity, release rules, critical recovery tests and all repository-required checks intact. A clean run alone never justifies deletion.
3. Prefer replacing a rule or referencing the canonical owner over appending another paragraph. Make recurring insights general. Keep one-off details in the run. Rerun affected checks and compare time and coverage before accepting the simplification.
4. After review, record the decision with `py -3.12 -B "$opt/inventory.py" review --done "Short reason and verification"`. A justified decision to leave things unchanged is fine. Run `py -3.12 -B -m unittest discover -s scripts/tests -p test_sgt_optimize.py` and the skill-creator validator after edits.
