---
name: sgt-optimize
description: Continuously optimize Screen Goated Toolbox until the user stops the hunt. Use for SGT performance, extreme binary size reduction, download and installed footprint, profiling, stress testing, regressions and recorded interaction reviews. Respect explicit bounds. Excludes routine builds, packaging and releases.
---

# Optimize SGT

Work from the repo root. Follow AGENTS.md, the nearest subsystem documentation and the user's scope. Name the precise first check. Preserve existing edits and active sessions.

## Keep the hunt running

By default, keep investigating, fixing and verifying **until the user explicitly stops or pauses the hunt**. Work in the active session. A pass, a clean result, an inconclusive measurement, a blocked feature or a full coverage table is a checkpoint. Share meaningful findings as progress and start the next investigation in the same turn. Never ask for a "continue" prompt between cases.

```powershell
$opt = '.agents/skills/sgt-optimize/scripts'
py -3.12 -B "$opt/inventory.py" list
```

Read the inventory at entry and on resume. Inspect `list <flow>` for the actual cases, open failures and latest leads. Check shared dependencies and machine changes before trusting old results.

- **Default or full**. Start with the upgrade step below. Then follow the strongest lead, starting with tray idle and recovery if none stands out. Rotate through open failures, frequent actions, retained bytes, recent changes and coverage gaps.
- **Named flow, size, idle, stress, regression or visual**. Start there. Limit upgrades to the requested scope. Honor an explicit single check, time limit or other boundary.
- **Audit**. Report only. No product, skill, benchmark policy or checkpoint changes. Keep permitted measurements isolated. Respect stricter read-only requests.
- **Maintenance**. Review past outcomes and simplify the skill without starting a performance campaign.

## Optimize for the weakest devices first

SGT must run well on the weakest devices people use and across their variety, well ahead of complaints. Always push for the largest gain there, even when the result on this PC or phone already looks good.

- Rank leads by what they change on the slowest device class that can run the feature: integrated Intel and AMD graphics, no usable GPU, few or slow cores, 8 GB of RAM, hard disks, slow or metered networks, and older phones with little RAM. A gain that only strong hardware shows comes last.
- Measure on the weakest suitable hardware available. Limit cores or memory for the tested process only when that hardware is missing. A limited strong device is an estimate and never proves another GPU vendor or driver.
- State for every change which device classes it helps, hurts or leaves alone, and which were not tested. Look for a separate improvement for the classes left out.
- Choose a path by measured capability, not by vendor or model name alone. Keep a fallback that works everywhere and compare its output.
- Never buy speed on strong devices with processor time, memory, battery, disk or download size on weak ones.

## Reach for the strongest idea

Bring in the best-performing approach that holds up in practice, however ambitious. Choose by measured gain, not by how small the change is.

- Before tuning a slow path, ask what would make it several times faster: another engine, a native API, hardware the device already has, work prepared or avoided, or a different algorithm. Measure the boldest credible candidates early with a cheap probe.
- Prefer native code and platform facilities over layers that only wrap them.
- Size is no reason to drop a strong idea. Deliver a new engine, model or helper as its own downloadable tool under [component delivery](../../../docs/COMPONENT_DELIVERY.md): fetched automatically, only on devices that gain from it, listed and removable in Downloaded Tools, and replaceable on its own.
- The feature must keep working while that tool is missing, downloading, removed or unsupported. The user never sets anything up.
- Finish what wins: integrate, test, package and document it. Remove the approach it replaces, and record why rejected candidates lost.

## Upgrade first in a full hunt

Capture a short baseline, then make [dependency upgrades](references/measurement.md#dependency-upgrades) the first code change. Upgrade every SGT-managed dependency to its **latest stable release**, including breaking majors and core toolchains. Complete the necessary migrations even when they span subsystems. Fix regressions at their source and measure the result before tuning application code.

Do this once per new hunt. On resume, continue unfinished groups and revisit changed inputs or newly unblocked upgrades. Use existing checkpoint summaries for progress and blockers.

## Repeat for each case

You may change [Rust build settings](references/measurement.md#rust-build-settings), including shipping defaults. Treat the current profile as a baseline. Test a targeted change when measurements point to compiler-generated code or binary size.

Watch for [binary size](references/binary-size.md) opportunities throughout the hunt. Every registered artifact records bytes. Follow meaningful growth, repeated code, bulky assets and unnecessary dependencies even below budget. Compare matched optimized artifacts when a change can affect distribution. Reserve expensive attribution for specific leads. Check whether saved bytes reappear in first use, memory, downloads or installed data.

1. Define a user-visible endpoint, cost metric, invariant and limits for this experiment. Distinguish first use, warm use and return to idle. Rule out competing causes, including test overhead and remote latency.
2. Collect a baseline before editing. Use [measurement](references/measurement.md) for existing harnesses, process traces, paired runs and the storage pilot. Start with one cheap probe. Escalate to a trace only for an unexplained result.
3. Use [stress testing](references/stress-testing.md) for load, cancellation and recovery. Use [visual review](references/visual-review.md) for visible changes, recordings or unexplained interaction delays. Keep recorded diagnostics separate from timing trials.
4. Rank findings by reach, severity, confidence and cost. Fix confirmed defects at their owner. Also repair clearly beneficial adjacent logic, copy, layout or interaction issues within scope. Keep unrelated speculative changes in the report. Verify each fix independently. Preserve quality, accessibility, ownership, exports, cancellation and preview/export parity.
5. Follow [acceptance and maintenance](references/acceptance.md) to compare, checkpoint the measured scope and next lead, and prune low-value work when due. Report impact, evidence, tradeoffs and uncertainty. Never claim a win from a single fast run.
6. Start the next case immediately. If a probe stalls, change the instrument, isolate a smaller cause or switch flows. Once broad coverage is current, examine combinations, long sessions, recovery and tail latency. Avoid repeating unchanged tests without a new question or making speculative edits to stay busy.

Use isolated state and synthetic or approved inputs. No unattended control of the user's desktop. Computer Control live testing remains owner-led. Never change budgets to admit a result. Follow component delivery and Android parity rules. Respect safety and resource limits per experiment. If all safe paths are externally blocked, preserve the next lead and report the blocker. On user stop, cancel owned work safely, leave verified edits intact and summarize results, gaps and evidence.
