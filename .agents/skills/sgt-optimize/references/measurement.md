# Measure only what explains the symptom

Use PowerShell from the repository root with `$opt = '.agents/skills/sgt-optimize/scripts'`. Use Python 3.12 with `-B`. Windows process sampling needs `psutil` and the native settings probe also needs `pywin32`. Follow [development](../../../../docs/DEVELOPMENT.md) for prerequisites and test isolation.

## Dependency upgrades

1. **Establish the starting point.** Before changing pins, reuse matching current evidence or register the old artifacts and sample representative latency, memory and [size](binary-size.md). If the old build fails, record the failure and proceed. Mark missing comparisons unknown.
2. **Find the latest stable versions.** Check official registries and upstream releases beyond current version ranges. Enumerate host and [native](../../../../native/README.md) lockfiles with `py -3.12 -B -m scripts.check_rust_advisories --list`. Include [patched and vendored libraries](../../../../docs/DEVELOPMENT.md#patched-dependencies), every [frontend](../../../../docs/DEVELOPMENT.md#frontend-development), [Android](../../../../mobile/README.md), build and CI tools, and [component runtimes](../../../../docs/COMPONENT_DELIVERY.md). Resolve transitive updates through their owners. Where a prerelease is already required, follow that channel until a stable replacement is available. Keep machine-wide software and external projects outside the pass.
3. **Upgrade and repair.** Move coupled packages together. Separate independent groups so a regression can be isolated. Update manifests, lockfiles, exact pins and integrity checks together. Port local patches, migrate callers and remove obsolete workarounds. Verify clean installs, focused tests and affected flows, then run the required development and delivery checks. Split failing groups and keep progressing elsewhere. Defer only a demonstrated blocker, keeping the last working version and recording the attempted version, failure and retry condition.
4. **Measure again.** Compare each affected workload and artifact. Preserve the original baseline for the whole hunt and use the verified upgraded build for subsequent tuning. Report dependency maintenance separately from measured performance gains.

## Rust build settings

- Check the effective Cargo profile and compiler flags for the affected host or worker. Try a per-crate `opt-level` for a localized CPU bottleneck. For broader tradeoffs, consider LTO, codegen units or profile-guided optimization (PGO). Skip a profile sweep when the cost is elsewhere.
- Keep the source, toolchain and workload fixed. Vary only the setting under test and record distinct profile labels. Use the [Windows profile comparison](../../../../docs/DEVELOPMENT.md#development-only-windows-performance-profiles) for the built-in profiles. For custom settings, compare paired timings and bytes directly. Never relabel builds to bypass `compare-runs.py`. Validate PGO on work outside its training set.
- Adopt the smallest reproducible change that wins across repeated representative runs. Check latency, CPU, memory and shipped bytes against existing budgets. Preserve supported CPUs, diagnostics and recovery. Update the tracked defaults, affected build checks and docs together. Keep experimental binaries and local training data out of releases.

## Pick the instrument

| Question | Start here | Escalate if still unexplained |
|---|---|---|
| Idle, hidden or reopened | Inspect wakeups, repaint triggers, worker lifetime and `src/task_runtime.rs` queue state. Sample the entire owned process tree. | Attribute CPU stacks, GPU engines, video memory, present gaps and physical disk I/O with a focused Windows trace. |
| Overlay latency | Correlate request, controller readiness, first paint, final fit and dismissal. Inspect result/status/realtime paths independently. | `scripts/windows-performance.ps1 -Action Compare` compares compiler profiles, not source revisions. Use `scripts/capture-windows-performance.ps1 -Smoke Result` for elevated WPR with a matching ownership record. Respect existing traces. |
| Local versus remote | Timestamp queue admission, preprocessing, request sent, first usable output, rendering and completion separately. | Replay deterministic local input. Separate provider variability, cold model load, warm inference and cancellation. |
| Recording and editing | Run the affected test in `screen-record/tests/perf` without recording. Check [recorder verification](../../../../screen-record/README.md). | Compare browser, actual WebView2 host, native capture and encoded output. Inspect dropped events, frame cadence, A/V drift, encoder backlog and preview/export agreement. |
| Disk growth | Repeat a fixed workload. Separate working files, app caches, OS caches and user exports. | Track per-cycle drift even with a fresh profile. Compare cold, warm and post-cleanup state. |
| Binary or download size | [Compare exact bytes](binary-size.md) for the same optimized target. Track the feature's optional payload separately. | Attribute retained code and assets for the affected platform. Check first use and resident memory. |
| Android | [Device workflow](../../../../mobile/README.md), then `scripts/android-performance.ps1 -Serial <serial>` on a designated physical device. | Profile jank, memory, thermal state and battery. Emulator observations are diagnostic only. |

Use the existing thresholds in `scripts/performance-contract.json` and `screen-record/tests/perf/budgets.json`. For interactive delays use action markers and frame timestamps. Periodic resource samples cannot resolve individual frames.

## Evidence and resource sampling

For native settings, register an SGT debug binary and run the private desktop probe on Windows with Python 3.12, `pywin32` and `psutil`. It owns a disposable fixture, starts hidden for an optional tray trace, restores through the second instance, then captures only the app's snapshot, maximize and restore frames. First use can install verified UI assets. Use separate runs for launch timing.

```powershell
$run = py -3.12 -B "$opt/inventory.py" start idle --artifact $exe --profile isolated-windows-dev
py -3.12 -B "$opt/settings-cycle.py" $run --artifact $exe --tray-seconds 62 --cycles 2
py -3.12 -B "$opt/generate-report.py" $run
```

Omit `--tray-seconds` for a visible start inside the private desktop. Use `--cycles 0` for a single snapshot and `--language` for localized layout. Inspect the gallery, trace quality and exit status before checkpointing.

For launch time, register both builds and alternate real launches on a private desktop. This works with optimized builds and prints the paired result, so it also covers toolchain and profile changes that `compare-runs.py` refuses. The first launch of each build is not counted.

```powershell
py -3.12 -B "$opt/launch-cycle.py" --before $before $oldExe --after $after $newExe --pairs 8
```

For an already running isolated process, use the sampler directly.

```powershell
$profile = "windows-compact/x86_64-pc-windows-msvc/$(rustc -V)/default/unsigned/nonshipping"
$run = py -3.12 -B "$opt/inventory.py" start idle --artifact $exe --kind windows-compact --profile $profile
py -3.12 -B "$opt/collect-metrics.py" $run --pid $appPid --seconds 30 --interval 0.5
py -3.12 -B "$opt/generate-report.py" $run --note "Describe the lifecycle phase and observed behavior"
```

Set `$exe` to the exact tested executable. Attach only to the known isolated instance using `$appPid`. Give each phase its own run. Start and finish must use the same artifact and relevant working sources. Hash verification identifies the file, it does not prove the caller built it from the correct sources.

The sampler never starts or kills processes. It stops on lost root, interruption or low RAM. Status 2 flags incomplete or noisy traces. It tracks logical I/O, CPU core equivalents, handles, threads, private bytes and summed RSS. RSS can double-count shared pages. Sampling can miss brief allocations or whole processes. For short actions in fresh processes, check Windows lifetime peaks for the main process too. Never sum peaks across processes.

## Reproducible source comparison

For a retry, `py -3.12 -B "$opt/inventory.py" repeat $run --artifact $exe` opens fresh evidence for the same verified binary. This retains the original source identity even after editing. Only a matching current tree can receive a passing checkpoint.

Build and register the baseline **before editing**. Hold toolchain, optimizer, dependencies and component versions fixed except for the group under test. Log changed versions. When changing toolchains, measure a common revision with both when possible. Keep distinct profile labels and establish a fresh baseline on the new toolchain. Never relabel mismatched profiles to pass the comparison.

Pin the input, machine, power, screen configuration and cache state. Avoid other heavy work. Alternate before/after and after/before. For a long benchmark use the repo's repetition policy. For a cheap check prefer 8–12 pairs. Keep deliberate stress separate.

For the Storage pilot use two Rust test executables containing `storage_usage::tests::measure_storage_folder`. Obtain the executable from `cargo test --locked --no-run --bin screen-goated-toolbox --message-format json-render-diagnostics` and retain separate copies in a managed development job. The test profile is diagnostic. Match root package optimization with `cargo --config 'profile.test.package.screen-goated-toolbox.opt-level="z"' test ...` when desired.

```powershell
$before = py -3.12 -B "$opt/inventory.py" start storage-scan --artifact $oldExe --profile $profile
# Apply the candidate change, build and identify the new executable.
$after = py -3.12 -B "$opt/inventory.py" start storage-scan --artifact $newExe --profile $profile
py -3.12 -B "$opt/storage-scan.py" --before $before $oldExe --after $after $newExe
py -3.12 -B "$opt/compare-runs.py" $before $after
py -3.12 -B "$opt/generate-report.py" $after
```

For another measured flow, use a small adapter to emit `samples.json` in each run. Copy `run` and `sha256` from its manifest, give both runs the same unique `pairing`, descriptive `environment` and `protocol`, and supply a `series` array. Each row has `case`, `metric`, `unit`, `better` (lower or higher), `correctness` (the actual invariant result or digest), and `values` (nonnegative numbers in pair order). Exclude warm-up and invalid samples symmetrically, explain exclusions. Keep enough raw observations for tail claims.

For short trials, sample host CPU across each pair and surrounding rest interval to avoid coarse counter ticks. Put one percentage per pair in `pairHostCpuPct` on each row. A median of 95% or higher marks the case diagnostic only.

The comparison rejects mismatches and returns 2 on a regression signal. It requires at least seven pairs, 80% agreement and a median paired effect beyond 5%, twice its median absolute deviation and the supplied clock resolution. Inspect absolute changes and verify the applicable contract separately.
