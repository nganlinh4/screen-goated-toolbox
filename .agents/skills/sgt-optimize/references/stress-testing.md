# Find the first point of failure

Start in fresh isolated state with the smallest useful comparison. Check free space, power state and competing CPU and GPU work. Allow room for peak memory throughout a build or test. A brief lull can hide sustained load. If busy, work on code or deterministic tests first.

| Symptom | Controlled contrast | Evidence of recovery |
|---|---|---|
| Slow first use | Cold launch versus warm reopen, preinstalled versus first-use components | First usable action, background work settled |
| Growing cost | Repeat open, use, cancel and close. Compare equal settling times, including just after close. | Threads, handles, private bytes, queues and disk use return to baseline or a bounded cache |
| Delayed or dropped input | Time the gesture, release, next frame and save separately. Vary pace, zoom and interruption. | The final value appears promptly and survives reopening |
| Large workloads | Increase one of item count, media duration, resolution or project complexity | Find the knee, reduce to a reproducible fixture, repeat on ordinary data |
| Contention | Each feature alone, then the same features together | Foreground latency stays usable, cancellation and shutdown remain prompt |
| Failed operations | Owned fixtures for interrupted saves, unavailable inputs, renderer exit or retry | Verify the restored content on the new renderer or reopened file. Check for lost state, incomplete output, duplicate work and orphaned workers. |

Bound time, repetitions and resource use first. Try one dry run, five cycles, then twenty if the trend is unclear. Reserve long soaks for demonstrated drift. Sample at peak, close and idle. Delayed cleanup can hide bursts of sleeping workers. For queued data, stall and resume the consumer. Check order, loss and catch-up cost.

Use real application load. Never exhaust disk or RAM, alter power plans, disrupt connectivity or kill unrelated processes. Group the harness, build tools and retries in one owned job. Stop that job on low headroom, poor responsiveness, unintended effects or a user interruption. Stopping just the sampler or compiler can leave a workload running or trigger a retry. Record the failure, fix the cause and rerun in a fresh directory. Clean only verified task-owned scratch.
