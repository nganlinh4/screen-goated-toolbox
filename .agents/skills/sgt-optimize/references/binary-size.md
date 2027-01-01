# Reduce the bytes users pay for

Prioritize costs paid by every install, then large optional features by reach. Follow unexplained growth and the largest credible savings even below budget.

## Compare like builds

Every `inventory.py start` records size and SHA-256 together. Debug and test artifacts are diagnostic. For source comparisons, match the optimized target, profile, features, toolchain, packaging, signing and delivery mode. Record those in `--profile`. When the profile itself is under test, follow [Rust build settings](measurement.md#rust-build-settings). Register each artifact **on its own source tree before further edits**. Preserve the baseline in managed scratch if it will be rebuilt. Use `repeat` for a fresh run of those exact bytes.

From the repo root, set `$beforeExe` and `$afterExe` to the corresponding compact development builds. Confirm the actual flags and adjust the profile string to match.

```powershell
$opt = '.agents/skills/sgt-optimize/scripts'
$profile = "windows-compact/x86_64-pc-windows-msvc/$(rustc -V)/default/unsigned/nonshipping"
$before = py -3.12 -B "$opt/inventory.py" start windows --kind windows-compact --profile $profile --artifact $beforeExe
# Change, rebuild and verify the candidate.
$after = py -3.12 -B "$opt/inventory.py" start windows --kind windows-compact --profile $profile --artifact $afterExe
py -3.12 -B "$opt/compare-runs.py" $before $after --size
py -3.12 -B "$opt/generate-report.py" $after
```

Use `android` and `--kind android-full` with an `android-full/` profile for Full release APKs. For ZIP components use the owning flow with `--kind bundle`. Other files use the default `artifact`. Keep the same package identity. The operator verifies build provenance. The tools check profile labels, artifact structure for named formats, flow and machine.

`size.json` gives exact deltas. Timing comparisons also show changed parts. Both enforce [size limits](../../../../scripts/performance-contract.json) for named builds, exit 2 on a breach and can share a report. Check alignment, signing and rebuild variation. Record an unresolved regression as `size=fail` with a [probe per package](acceptance.md). Recheck the same probe against the pre-regression build.

## Follow the bytes

- **Windows**. Compare on-disk sections. For attribution use `.\scripts\binary-ownership.ps1 -Platform Windows -BuildJobs 1` and confirm the build identity. Its LLVM section lengths can differ from aligned file sizes. Investigate retained functions, duplicate specializations and dependency features for code growth. Inspect duplicated data, templates and resources for data growth. See [development profiles and compressed assets](../../../../docs/DEVELOPMENT.md#development-only-windows-performance-profiles).
- **Android**. Check compressed assets, libraries and DEX within compressed entries. ZIP overhead includes alignment, headers and signing. Compare expanded DEX and profiles separately. For attribution on a current Full build use `.\scripts\binary-ownership.ps1 -Platform Android -SkipAndroidBuild`. Verify with `py -3.12 -B mobile/scripts/verify_android_performance_artifact.py --apk $apk --contract scripts/performance-contract.json`. Preserve startup profiles, supported devices and parity.
- **Whole feature**. Count shared payloads once. Report base download, additional downloads and installed files separately, including extracted copies and warm caches. Archive expansion alone cannot prove installed size. Follow [component delivery](../../../../docs/COMPONENT_DELIVERY.md) when bytes change. Keep development evidence separate from release work.

Scope Cargo overrides to one command. Reuse matching reports. Confirm a small probe actually links the path it measures. A callback can survive optimization while setup disappears. Count inlined costs across callers and distinguish same-named types. For templates, compare rendered bytes. Batch compatible changes for one matched build, then split ambiguous regressions. Check cold and warm latency, peak and retained memory, offline use, cancellation and recovery. Report shifted costs.
