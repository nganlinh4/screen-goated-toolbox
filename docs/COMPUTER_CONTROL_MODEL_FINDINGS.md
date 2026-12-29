# Computer Control model findings

**Windows measurements, 22–23 December 2026.** Read this before choosing a model, changing the tool catalog, or interpreting a slow turn. These are observations from the Windows rewrite and the earlier comparison build. At the checkpoint, the rewrite used Gemini 4 Live plus Decision 2, while the main checkout at `5af46638` still selected Gemini 3.8 Live. The rewrite was merged on 26 December 2026. Check `control_live_api_model` in [the catalog](../catalog/model_catalog.json) and the actual tool declarations before assuming which path is live.

## Which capability fits?

| Need | Starting point | Evidence required before reporting success |
| --- | --- | --- |
| Hear a request, reason about its meaning, supply free-form arguments, speak or call tools | Gemini 4 Live with the full available catalog | Match the call ID to the action report. A spoken claim proves nothing about execution. |
| Select one candidate or judge independent conditions over shared input | Gemini Decision 2 with explicit options, including none | Validate the selected ID, required arguments, current target and effect. A score alone cannot authorize a change. |
| Change a known state | A direct native operation with a readable postcondition | Read the target before and after. Use an explicit set operation. Blind toggles can undo success. |
| Work out several dependent steps or repair a failed plan | A separate reasoning model alongside Live | Check the result of each round. Retain facts across context compression and stop at surprises. |
| Confirm a result outside observable screen state | Read the owning subsystem or artifact | Report uncertainty when no reliable check exists. A second opinion on the same still image can share the original mistake. |

**Tool selection and tool execution have different costs.** The 120-way choice measured below returned a candidate ID. It did not generate arguments, dispatch a command, or verify the result. A direct Live call may be faster than adding an extra sequential classification request. If testing Decision as a selector, compare both paths on the same tasks, including ambiguous and unsupported cases. Keep tools available to Live. Avoid hard-coded language routing.

## Google capabilities checked 23 December 2026

| Interface | Provider support | Windows rewrite at this checkpoint |
| --- | --- | --- |
| [Gemini 4 Live](https://aistudio.google.com/docs/models/gemini-4-live) | Streaming speech, text, images, video, function calls and [Google Search grounding](https://aistudio.google.com/docs/live-api/tools#google-search). | Direct streaming idle microphone audio (`260 ms` VAD), typed input, clean JPEGs with contiguous `#id` screen notes and changed frames during desktop work. Sixteen `BLOCKING` custom functions (`do`, `look`, `read`, `auto`, `run_command`, `files`, `window`, `clipboard`, `open_url`, `system`, `search`, `playback`, `show`, `think`, `watch`, `end_session`). No built-in Live search in setup; live web search, zero-extension UIA page reading, cancellable shell commands, native file/window/clipboard ops, and a 48-action Decision 2 `system` catalog are host tools. |
| [Gemini Decision 2](https://aistudio.google.com/docs/models/gemini-decision-2) | Structured judgments over text, images, audio, PDF and [video clips](https://aistudio.google.com/docs/decisions-api#video). | `judge.rs` sends text, still JPEGs or short mono WAVs as needed. No video stream or clips. The host interprets answers and executes actions. |
| [Computer Use](https://aistudio.google.com/docs/computer-use#model-versions) | A screenshot-based UI tool for browser, mobile and desktop agents. The supported model list excludes both Live 4 and Decision 2. | Would need a separate supported model. The client still executes proposed actions, enforces checks and returns fresh evidence. |

Keep the direct Windows operations with readable results. Evaluate Computer Use for controls that lack a reliable direct interface. Measure verified outcomes, time, cost and disclosures on matched tasks before adding a fallback. Test search grounding separately for external facts and check availability on the selected account. Use a video clip only if change over time affects the judgment and selected frames are insufficient.

Live's minimal thinking mode accepts both blocking and nonblocking calls. The [deeper modes](https://aistudio.google.com/docs/models/gemini-4-live) require nonblocking function declarations and tracking `server_content.interaction_status`. Changing the thinking level alone would leave that integration untested.

## Worker selection and availability, 23 December 2026

**Decision for the Windows rewrite.** Keep Live 4 on speech and the full tool catalog, Decision 2 on bounded judgments, and Windows on execution and verification. Start hard reasoning, plans and each coordinated round with the strongest configured chain. Keep independent screen review. One worker result can inform each round. All actual effects pass through the same Windows checks.

Google describes [Carbon](https://aistudio.google.com/docs/models/gemini-4-carbon) as its top reasoning model. [Pricing](https://aistudio.google.com/docs/pricing#gemini-4-carbon) excludes it from the free tier. This describes provider positioning and availability. We have no matched desktop benchmark establishing that Carbon wins here. [Google Computer Use](https://aistudio.google.com/docs/computer-use#custom-functions) can coexist with custom functions. It also needs client-side input execution, fresh observations and handling of its safety decisions. Evaluate it as a separate action proposer before changing the controller.

The following probes used one development key and isolated synthetic inputs. No personal screen, speech or live desktop actions were involved.

| Path | Observed outcome |
| --- | --- |
| Native Computer Use, desktop, stateless [Interactions](https://aistudio.google.com/docs/interactions-overview#data-storage-retention) with prompt injection detection enabled | No usable result in five attempts. Hydrogen returned HTTP 503, then 429 with a 20-request daily limit. Helium, 3.8 Flash and 3.5 Flash Lite each reached the 24-second read timeout. This measures availability at that time. It provides no accuracy comparison. |
| Structured image judgment | 3.1 Flash Lite returned 3/3 expected answers including abstention, in 2.14–3.81 s. Other attempted routes hit quota, overload or timeout. Small samples cannot rank model quality. |
| Compiled SGT worker chain, one structured text request | Hydrogen, 3.8 Flash, 3.6 Flash and 3 Flash reported quota exhaustion. 3.5 Flash Lite returned the expected result after 1,568 ms total. This verifies recovery for one request. A different key or time can yield a different winner. |

The earlier four-second head start was a tuning choice informed by earlier [catalog timings](../tests/catalog-benchmark/RESULTS-2026-12-22-PROTOCOL18.md). Measure end-to-end success, latency, quota use and concurrent requests before changing it. The catalog's historical `control_stuck` name describes the worker list. It no longer implies waiting for failures in the Windows rewrite.

**Windows follow-up, 27 December 2026.** In a 16-round owner-driven run,
14 selected planning answers came from 3.5 Flash Lite. Across three recovery
rounds, about 44.6 seconds elapsed before the eventual winners even started.
Service failures and provider retries also contributed to elapsed time.
The working chain now stays first during recovery. The seven-second delay
before a speculative second worker is a tuning choice based on the earlier
range of ordinary round times. It has no post-change live timing yet.

## Requested effects and existing state, 23 December 2026

Live sometimes chose the wrong operation when visible controls shared a label with an existing target. A trial with separate window and tab actions produced the intended first choice on 6 of 7 synthetic turns. A declaration alone cannot guarantee selection. The trial preceded the final integration and measured tool choice only.

Decision 2 selected the expected category on 40 of 40 synthetic text inputs with three narrow choices and an explicit alternative. The inputs included corrections, continuations, multiple effects and requests for information. Focus choices scored at least 0.83. One reply-only choice scored 0.65. The second set of 20 took 438–734 ms per request without connection reuse. These small samples do not establish performance on speech or real desktop sessions.

Use this decision as an independent check on the proposed operation. Keep every tool available. A choice supplies neither an identity nor permission. Require the owning interface to confirm selection on the same live object. A foreground window proves only window focus. A screenshot or an assistant claim cannot prove continuity of prior state. Correcting a statement cannot authorize another action.

## Evidence over successive views, 23 December 2026

A follow-up voice session exposed a false reply-only classification at 0.62. Earlier synthetic inputs had included a true reply-only result at 0.65. That margin cannot reliably distinguish a correction from a request for conversation. The Windows host records this choice without letting it block a proposed action. High-confidence focus limits and ordinary effect checks remain.

Two continuous motions took 26.3 seconds together and returned only their final views. A successful input report and a final screenshot do not establish which intermediate content was inspected. A separate review also began on a tool-only turn before the spoken claim existed. The host now waits for nonempty speech for that review.

The revised Windows build gives Live a choice of direct action or evidence gathering through `do`. Gathering retains observations between rounds and reviews the result with the sequence of pictures. The host can check recorded keys and counts. The model still has to select the right mode, identify occurrences and recognize source boundaries. These changes have no new end-to-end accuracy measurement yet.

## Simultaneous conversation and execution, 23 December 2026

**Public architecture.** [OpenAI's implementation overview](https://openai.com/index/meet-skydive/) describes continuous desktop video during actions, streamed voice input and latency work throughout the system. The [deployment report](https://deploymentsafety.openai.com/gpt-6-1-terra/introducing-skydive) identifies GPT-6.1 Terra. These sources establish the input behavior. They do not establish an internal scheduling algorithm or a speed target achievable in SGT.

**Available Google interface.** [Google released Gemini Live Duplex 1 on 16 December](https://aistudio.google.com/docs/changelog#12-16-2026). Its [async tools](https://aistudio.google.com/docs/live-api/duplex#async-tools) can continue through overlapping speech. The client owns explicit cancellation and stale results. Google warns that slow tools may provoke filler or premature claims. Keep long work in a host job. Acknowledge acceptance promptly and distinguish it from completion.

**One voice session.** Duplex includes background reasoning that calls custom functions while the voice model listens and speaks. A second Live session would introduce a second source of commands. [Google's comparison](https://aistudio.google.com/docs/live-api/duplex#how-it-works) favors [Gemini Live 1](https://aistudio.google.com/docs/models/gemini-live-1) for tightly ordered tool workflows and broader language coverage. [Gemini 4 Live](https://aistudio.google.com/docs/models/gemini-4-live) already supports asynchronous calls at every thinking level. A non-blocking call alone does not establish simultaneous listening and speaking.

**Free tier snapshot.** On 23 December the AI Studio comparison showed 5 requests/minute and 65K input tokens/minute for both Duplex 1 and Live 1, with 5 and 20 requests/day respectively. Google lists [one concurrent free Duplex session](https://aistudio.google.com/docs/rate-limits#gemini-live-duplex-1). [Gemini 4 Live](https://aistudio.google.com/docs/rate-limits#gemini-4-live) showed 65K input tokens/minute with no published request count cap per minute or day. Capacity can still vary. [Limits apply per project](https://aistudio.google.com/docs/rate-limits), so users sharing a project share its allowance. These counts do not establish how reconnects count or how many actions fit in one session.

**Usage tradeoff.** Preserve Gemini 4 Live as the baseline for frequent sessions. Task continuity during speech can be fixed independently of full-duplex audio. [Duplex pricing](https://aistudio.google.com/docs/pricing#duplex-billing) counts connected silence as active time by default on paid plans. The free tier lists no standby option. Session time and daily request count are separate measures.

**Migration constraints.** The [Live Interactions API](https://aistudio.google.com/docs/live-api/live-interactions) requires a separate adapter from SGT's existing `BidiGenerateContent` transport. Google recommends WebRTC. [Duplex limitations](https://aistudio.google.com/docs/live-api/duplex#limitations) include roughly one video frame per second, English optimization, no discrete mid-session text input and no `minimal` thinking level. Use `store: false`. For direct WebSockets send continuous audio including silence during the active session. Preserve a separate typed path. Keep screen and microphone sharing visible, user-initiated and bounded to that session. Provider documentation alone establishes neither account availability nor desktop accuracy here.

**Windows finding.** The earlier rewrite buffered speech during work and cancelled most jobs on directed interruptions. Two active jobs stopped on new speech in the observed run. A separate statement correction paused progress before the next user input. Gathering never started. These are independent failures.

**Windows live trial, 23 December 2026.** In a 94-second voice session after the continuity change, Live issued `do` within 0.4–1.1 s on direct tasks, while speculative `HARD` classification (`>= 0.45`) fired on 3 of 4 turns (0.89, 0.56, 0.79; `long` stayed 0.01–0.04). Each false trigger held and discarded Live's `do` call for 7.7–8.4 s while a 503-retrying worker cancelled by a backup escaped cooldown and retried first on the next turn. In addition, a nonblocking `do` completed before its issuing turn finished speaking, causing post-action review to judge pre-action narration against a bare `"done"` receipt (contradiction 0.75) and issue a statement-only veto with no fresh view.

**Second Windows live trial, 23 December 2026.** A 9-minute, 24-turn browsing session (`session=8876-1`, 987 events) exposed six remaining middleman and executor faults: (1) `aim_wheel` ran `locate()` / `picture_is_stale` on scroll targets, rejecting 7 of 7 scrolls on animating pages; (2) a late `meaning=Stop` on a non-deferred utterance retired a brand-new `do` batch started for that same utterance and dropped its report; (3) two `previous_difficulty` handoffs hijacked Live for 27 s and 93 s into stateless multi-round vision loops that navigated away from the user's page; (4) `look_closely` ran 2–7 s crop queries on readable page text and aborted with `closeup_missing` instead of using the given point; (5) `observe_work` reset its video baseline between batches and streamed while planners waited, uploading 77 frames (~10 MB, ~20.5K tokens) and accelerating context compression; and (6) speculative `foresight` (48 calls, 0 useful, 2 false positives), post-turn `review` (9 calls, 0 useful), `effect_scope` (16 calls, 415 ms avg / 1,472 ms max, 0 vetoes), `head_start` (0 activations while contending on Decision 2), and `tongue` releasing held pre-action claims right before `wire::done` doubled speech and latency. The checkout now removes speculative `foresight`, `head_start`, `effect_scope`, post-turn `review`, and automatic `previous_difficulty` handoff; aims scroll directly; skips `closeup` when text is already at the point and falls back to the point on `NotThere`; only retires pre-existing work on `Stop`; drops held pre-action claims when `wire::done` delivers the real report; and gates 1 FPS video to active `hands` work after 1 s seeded from the last shown view.

**Live 4 deeper-thinking, grounding, and third live trial, 23 December 2026.** Isolated synthetic probes on the dev key checked `gemini-4-live` with `NON_BLOCKING` function declarations at `MINIMAL`, `LOW`, `MEDIUM`, and `HIGH` thinking levels, plus `gemini-3.8-live-extended-thinking` at `LOW`, `googleSearch`, and `MediaResolution::High` vs `Medium` on the ten public [coordinate cases](../tests/catalog-benchmark/manifest.json):

- **Deeper thinking modes (`LOW` / `MEDIUM` / `HIGH` on `gemini-4-live`, and `LOW` on `gemini-3.8-live-extended-thinking`) failed on every attempt.** Each spoke a short filler with `interactionStatus=IN_PROGRESS` (2.2–3.2 s), waited ~5.5 s, and terminated with `"A system error occurred"` and `interactionStatus=IDLE` with zero tool calls (both with and without `scheduling` on tool responses). Keep `gemini-4-live` at `MINIMAL` until provider background reasoning succeeds reliably on the target tier.
- **`googleSearch` alongside custom functions on `gemini-4-live`** closed immediately with code `1011` quota exhaustion on the free dev key.
- **Image resolution vs free-tier token quota:** At `MINIMAL`, `MediaResolution::Medium` scored **8/10** on the public coordinate suite (median `1,145 ms`, zero quota errors across 10 consecutive calls). `MediaResolution::High` scored **3/3** on calls that completed (median `1,973 ms`, `1,166` image tokens/frame — 4.4× `Medium`) and hit `1011` quota exhaustion on the other 7 calls under the 65K tokens/min free cap. Keep `MediaResolution::Medium` as the Live default.
- **Truncated-content check at `MINIMAL`:** With an explicit rule to reveal truncated details via `do` rather than inferring, `gemini-4-live` at `MINIMAL` called `do` in `969 ms` and answered accurately from the revealed screen without fabricating.
- **Third live voice trial (`session=18116-1`, 6.7 min, 22 turns):** Exposed four host faults now fixed in the checkout: (1) a long utterance exceeding the 12 s sound buffer was misjudged `NotForUs`, muting Live's reply and activating a 20 s `others_talked` lockout that dropped the next utterance, while an idle-speaking `Reaction` was also dropped; (2) `make_sure_of` ran 1.4 s hover `tooltip_at` OCR + `could_be` on browser web content (`4,394 ms` false `wrong_target`); (3) `tab` controls ranked behind 40+ page buttons were truncated from `view.notes`, hiding open tabs; and (4) closing tabs lacked a structured `close_tab` action, forcing raw coordinate clicks on small close buttons.
- **Fourth live voice trial (`session=43668-1`, 5 min, 20 turns) & Gemini Decision 2 capability probes:**
  - Exposed six host/gating faults: (1) window titles truncated at 60 chars + `…` failed `switch_to` whole-word matching; (2) typing into a `number field` appended digits instead of replacing (`100` -> `100100` -> app out-of-memory); (3) `awaiting_input` after `missing_target` silently killed Live's recovery retry and muted Live mid-sentence; (4) `guard.rs` (`ASK_FROM = 0.055`) blocked dismissing an error dialog (`0.060`) and clicking `"Don't save"` (`0.935`); (5) stale pre-action audio played 8 s after `do` completed; and (6) Live stopped with click instructions instead of acting.
  - **Decision 2 one-shot multimodal routing probe (15 synthetic scenarios × 6 concurrent `choice` questions):** **14/15** action categories (the 15th conservatively chose multi-step generative while still picking the exact control) and **10/10** exact target selections (`window`, `tab`, `control`, `scroll`, `playback`) in **435 ms median** (`309–546 ms`), **~700 input tokens**, **0 output tokens** (free tier: 200 RPM / 50K TPM / 10,000 RPD).
  - **Decision 2 2D visual grounding probe via `score` (21 ordered levels/axis on the 10 public coordinate cases):** **7/10 hits** on whole uncropped screenshots at **1,259 ms median** (`~2,030 tokens`), with spread-aware confidence separating the closest misses.
  - The checkout removes `guard.rs`, `tongue.rs`, `awaiting_input`, and `existing_document` gates; promotes `gemini-decision-2` to the unified one-pass direct reflex brain (`session/reflex.rs` + `meaning.rs`), 2D crop grounder (`closeup.rs`), window/tab fuzzy resolver (`focus.rs`), and one-shot anti-laziness nudge; auto-replaces on `number field`; raises window note length to 120 chars; and hushes stale pre-action narration on `wire::done`.
- **Fifth live voice trial (`session=7576-1`, 10.5 min, 33 turns, 46 batches) & Hybrid Brain probes:**
  - Simple 1-step operations succeeded quickly (`playback` reflex in `63 ms`, `open` in `1.3 s`, `select_tab` in `0.4 s`, `close_tab` in `1.1 s`, `end_session` reflex in `10 ms`), while multi-step, reading, and research tasks exposed five host bugs plus `gemini-4-live` (`MINIMAL`, 266-token screenshots) hallucinating small counts, forgetting goals across turns, and issuing zero `think` / `gather` calls: (1) single-predicate `is_stalled` over accumulated 4-minute request history caused 4/5 false-positive unsolicited nudges on conversational feedback; (2) `LONG_TALK_MS = 3 s` flushed multi-step speech before completion and `allow_direct` still ran after `aside` flipped `false`, discarding 3/5 detected direct actions; (3) titled browser links with appended metadata failed `is_another` and fell into 3–7 s `closeup` + `coordinate_fallback` loops; (4) `read` stopped at sparse viewport `GetVisibleRanges`; and (5) trailing chunks of in-flight pre-action replies leaked after `wire::done`.
  - **Hybrid Brain live probes (23 December 2026, isolated synthetic inputs on dev key):**
    - Multimodal Brain Worker (`[audio/wav + image ULTRA_HIGH + text + responseSchema + thinkingLevel]` in one request): `gemini-3.5-flash-lite` (`MEDIUM`, `2,040 ms`), `gemini-3.1-flash-lite` (`LOW` `1,850 ms`, `MEDIUM` `1,773 ms`) — all returned valid structured JSON with `ULTRA_HIGH` vision, native audio, and real thinking on high-quota free endpoints (`500` RPD each).
    - Live free web search: `gemini-robotics-er-2-preview` (`enable_google_search: true`) returned an accurate grounded answer in `2,132 ms`.
    - Decision 2 3-way router (Chat / Direct Reflex / Smart Brain delegation): **12/12** (`203–430 ms`, confidences `0.85–0.99`).
    - Decision 2 two-predicate stall check (`asked >= 0.70 && stalled >= 0.70` over latest utterance only): **8/8** (`194–227 ms`; non-requests `asked <= 0.07`, true stalls `>= 0.96`).
  - The checkout fixes all five host bugs and upgrades to the Hybrid Brain: Decision 2 routes voice and typed requests 3-way (Chat → Live 4; Direct Reflex → `hands`; Smart Brain → `Project` running `CONTROL_WORKING_MODEL_CHAIN_IDS` at `MEDIUM` thinking with `ULTRA_HIGH` vision, first-round native audio, full-page `read_page`, and live `web_search`), while Live 4 keeps the full tool catalog (now including `search`) and speaks verified results concisely.

- **Sixth live voice trial (`session=23096-1`, 12 min, 46 turns) & `BLOCKING` Live + Decision 2 loop probes:**
  - Confirmed all five fixes from the fifth trial held cleanly: `0` false-positive nudges, `0` pre-action double-speaking leaks, `0` `coordinate_fallback` loops, and `5/5` live web searches succeeded.
  - Exposed four defects in the WAV-Brain + deferred-voice path: (1) sending raw WAV audio alongside prior conversation text to `gemini-3.5-flash-lite` caused it to ignore the new audio and re-answer the previous text question on 3 of 6 Brain turns; (2) `gemini-3.5-flash-lite` suffered 7.6–15.7 s HTTP 503 stalls while `race.rs::compete_with_backup` skipped the second fast preferred model and jumped straight into rate-limited backup models; (3) unconditional `aside = true` buffering delayed every idle voice turn by 1.0–2.1 s; and (4) `show` drawings remained on screen across subsequent desktop turns.
  - **Follow-up isolated live probes (23 December 2026, synthetic inputs on dev key):**
    - **`gemini-4-live` with `BLOCKING` tool declarations + indexed `#id` controls:** Connected in `638 ms`, chained consecutive steps automatically (`440 ms` first call → `1.57 s` second call, `2.65 s` total) with `"scheduling"` omitted from `toolResponse`, zero premature completion claims, and a concise final spoken confirmation.
    - **Multi-step `gemini-decision-2` action-selection loop:** **4/4** exact step choices (including completion detection and post-search navigation) in `281–510 ms` per step (`165–194` input tokens, `0` output tokens, `0.80–0.99` confidence).
    - **`gemini-decision-2` visual 3×3 grid selection:** Selected the exact target cell with `0.973` confidence in `1,262 ms` (`1,380` input tokens).
  - The checkout switches Live 4 to `BLOCKING` tools (`scheduling` omitted, stopped responses sent on retirement), streams idle voice directly (`aside = false`, `260 ms` VAD), adds deterministic `#id` control indexing, replaces the WAV Flash-Lite Brain with the multi-step `gemini-decision-2` `auto` tool (`session/project/decider.rs`), fixes `race.rs` to exhaust preferred models before backup, and clears transient `show` drawings automatically when desktop actions run.

- **Seventh live voice trial & full visual/event capture (`session=41680-1`, 49 turns, 37 captured frames):**
  - Confirmed zero `stale_picture` rejections (down from 41/41 after comparing foreground HWND + >= 40% broad change), zero muted `BLOCKING` replies, zero 22-second post-speech hangs, and fast direct voice-to-tool latency (~300–900 ms).
  - Full frame + event capture exposed five root-cause defects now fixed in the checkout: (1) opaque in-memory Set-of-Mark image pills occluded UI labels and placed adjacent chrome/icon numbers beside unrelated targets; (2) unaligned snapshot indexing numbered hidden overflow buttons while leaving listed links unnumbered and mixing in-page document tabs with window tabs; (3) unconditional `by_id` resolution ignored explicit `target` names and coordinates, hijacking 5 of 5 clicks whose accompanying label and coordinates were accurate (and `steps/reading.rs` dropped `text` on clicks when `target` was omitted); (4) `renamed` omitted the actually clicked control name whenever `target.name` was absent; and (5) cancelled detached `search` results still pushed stale follow-up events into later turns.
  - The checkout removes image badge overlays to restore clean screenshots, numbers every enabled control printed in `view.notes` contiguously (while separating in-page document tabs from window tabs and keeping deeper controls available to `auto`), verifies `#id` agreement against any accompanying name or coordinate before accepting `by_id` (falling through cleanly to name/point resolution on mismatch), reports the actually clicked control when `target` is omitted, drops detached cancelled `search`/`think`/unfinished project results cleanly, and clarifies `auto`'s `text` parameter when typing or searching.

- **Eighth live voice trial & full visual/event capture (`session=35860-1`, 59 turns, 37 captured frames):**
  - Confirmed zero `by_id` misclicks (down from 5/5), zero `stale_picture` errors, fast clean navigation (`select_tab`, `click`, `scroll`, `read` in 0.4–1.8 s), and `auto` selecting the visible input field and submitting cleanly.
  - Full capture exposed six remaining host/UX defects now fixed in the checkout: (1) `stage/items.rs` dropped `width` whenever `height` was omitted, ignored control `#id`s, failed to strip trailing coordinates from `target`, rejected `#<color-name>`, and `show` returned no placed bounding-box feedback while leaving transient highlights on screen indefinitely; (2) duplicate occluded UIA input fields (covered by a sticky header yet `IsOffscreen=false`) ranked ahead of the visible sibling, and `write.rs::wait_until_taken` falsely treated a read-only `page` `TextPattern` (`is_known`) as proof of paste even with zero text or pixel change; (3) hardware mouse cursor coordinates were absent from screen notes (GDI capture excludes the cursor), preventing Live from knowing where the user pointed; (4) `decider.rs` accepted `OptionKind::Done` at `0.48` confidence before browser navigation settled; (5) `gemini-4-live` guessed off-screen page details from memory instead of calling `read` over the full UIA document; and (6) `owes_reply` expired after 8 s mid-utterance during long spoken turns, flipping the orb prematurely.
  - The checkout upgrades `show` (`control_id`, trailing-coord stripping, independent `width`/`height`, `#name` colors, 25 s default TTL on transient marks, and synchronous placed-bounds + missing-target feedback), hit-tests colliding duplicate input fields to drop occluded siblings, fixes `write.rs` paste verification on `page` focus, adds `Cursor: x,y` to screen notes (refreshing when the pointer moves), raises `decider.rs` `MIN_DONE_CONF` to `0.70`, sharpens `read` / `prompt.txt` against guessing unseen document details, and refreshes `owes_reply` while speech continues.

- **Ninth live voice trial & full visual/event capture (`session=15176-2`, 106 turns, 57 captured frames, 16-tool power kit):**
  - Confirmed fast execution of the native power kit (`open_url` in 0.7–1.0 s, `system` Decision 2 catalog dispatch at `0.993` confidence in `570 ms`, UTF-8 PowerShell `run_command` in `431 ms`, full-document `read` in `1.3 s`, 3/3 `search` calls, and clean `#id` clicks).
  - Full capture exposed eight structural defects now fixed in the checkout: (1) `activity.follow_up` remained `true` after a busy follow-up turn completed, silently dropping all subsequent user turns from `requests` for 58 turns and disabling stall detection once history expired; (2) active overlays were not listed in screen notes while `painter.txt` asked for transparent outlines and data panels, causing `sketch` to render low-contrast wireframe telemetry HUDs that Live could not see or clear reliably; (3) screen notes omitted display pixel dimensions (leading Live to assume 16:9 on a 21:9 ultrawide monitor), and full-screen `Medium` frames lacked a zoomed sub-region `look` crop for inspecting dense grids or small visual details; (4) `stage/page/notes.js` toggled `.bubble`/`.bare` after measuring size and on every in-place `update()`, stripping note backgrounds and shifting vertical placement when nudged, while `artist.rs` omitted full `line`/`sketch`/`note` placed bounds; (5) `auto` offered static non-invokable, non-selectable UIA table `row` cells as click options; (6) `eyes/windows.rs` listed non-minimized off-screen parked helper windows and `window(list)` reported off-screen minimized coordinates instead of `null`; (7) `focus.rs::activate` rejected `select_tab` right after `close_tab` when the browser window title changed asynchronously; and (8) duplicate input-field hit-testing missed visible inputs whose inner placeholder text node handled `ElementFromPoint`.
  - The checkout resets `activity.follow_up` on idle voice starts and job completion (and never skips request recording when idle), tracks active overlays in `stage/inventory.rs` and prints `Overlays on screen:` in screen notes, updates `painter.txt` to draw high-contrast visuals with zero unrequested telemetry text, keeps note look mode stable across updates and re-measures after class changes, prints display pixel dimensions (`Screen: WxH px`) and adds `left`/`top`/`right`/`bottom` zoom cropping to `look`, filters non-actionable static UIA `row` elements out of `auto`/`reflex` click choices while keeping them indexed for `show(control_id)`, filters non-minimized off-screen windows and emits `null` bounds for minimized windows, skips `has_kept_its_title()` during tab activation, and checks inner matching-name hit nodes when dropping occluded duplicate fields.

- **Tenth live voice trial & full visual/event capture (`session=14224-1`, 103 turns, 237 captured frames, 22 min):**
  - Confirmed zero stuck `follow_up` regressions across all 103 turns, first-try exact `show(control_id)` highlights/circles/underlines/arrows, `11 ms` zoomed `look` cropping, `222 ms` full-document `read`, native `files(write)` + `run_command` + `window(close)` execution, and clean `end_session`.
  - Full capture exposed nine behavioral/capability gaps and diagnostic blind spots now fixed in the checkout: (1) `eyes/tabs.rs` rejected waking inactive/discarded browser tabs whose UIA name dropped dynamic memory/inactive badges on selection, `focus.rs` failed exact-vs-substring tab matching, dropped cached batch window identity after step 1 changed the browser title, and left focus on an unrelated neighbor after closing a background tab; (2) `steps/reading.rs` silently converted `text` on `click` into `target.name` even when `#id` or coordinates were already given, causing repeated silent no-op clicks when Live mixed up `click` and `type`; (3) `is_stale_against` rejected 5 clicks/points on a playing embedded video (> 40% animating pixels) despite unchanged foreground HWND and window title; (4) `do` lacked `hover` (forcing clicks that paused active media to reveal controls), lacked `middle_click`, and `keep_scrolling` sent chunky discrete 120-delta notches every 260 ms while ignoring `amount` and blocking live pace replacement; (5) `system` volume actions omitted `previous_percent` and rejected inline numeric percentages when `value` was omitted; (6) `files` lacked single-file `delete`; (7) `search` cooled down the Gemini search endpoint on per-query `RECITATION` blocks and returned a generic unavailability error instead of directing Live to `open_url` + `read`; (8) synchronous `show`/`watch` answers did not clear pre-tool speech buffers and adjacent transcript chunks concatenated without spacing; and (9) isolated capture `events.jsonl` lacked turn-relative `elapsed_ms`, mirrored lifecycle/step trace timings, Live `usage_metadata`, Decision 2 HTTP duration/tokens, stall-check scores, `closeup` context/scores, and post-`show` screenshots (because `Artist` ran without thread-local trace context).
  - The checkout strips dynamic browser status badges in `tabs.rs`/`focus.rs`, prefers exact tab title matches, caches batch owner windows, and restores the previous active tab when closing a background tab; rejects `text` on pointer actions when a location or code expression is given; adds `hover`, `middle_click`, and 40 Hz fractional high-resolution `keep_scrolling` (`amount` 1..10) with live pace replacement; keys `is_stale_against` on HWND + normalized title (requiring >= 78% full-screen change when window and title match); extracts `hands/system/audio.rs` with `previous_percent` and inline percentage parsing; adds safe single-file `files(delete)`; skips cooldown on `RECITATION` with actionable browser fallback guidance; clears pre-tool speech on `show`/`watch` with clean transcript spacing; and upgrades `trace.rs`/`capture.rs`/`judge.rs`/`closeup.rs`/`stage/mod.rs` so `events.jsonl` is a complete single-file visual + timing trace (600-frame cap).

- **Eleventh live voice trial & self-contained visual/timing capture (`session=36060-1`, 34 turns, 47 frames, 7.4 min):**
  - Confirmed the single-file `events.jsonl` captured full turn timings, Live token usage (`250` image tokens per 2560×1080 `Medium` frame; context compression `547K -> 35K` and `131K -> 19K`), Decision 2 latencies (`201–1,017 ms`), stall-check scores, and post-`show` frames, and Live solved a web word puzzle autonomously in 3 guesses via `open_url`, `do`, and `read`.
  - Exposed six root causes behind missed canvas clicks and off-target overlay boxes now fixed in the checkout: (1) on a 2560×1080 display at `MediaResolution::Medium` (~250 vision tokens, ~128×90 px per token), raw coordinates from Live drifted 80–90 px vertically on `<canvas>` text (even after zoomed `look`), while native Windows OCR (`eyes/written.rs`) was skipped when UIA had >6 controls or `hint` was omitted, used `print_window` instead of live desktop pixels, rejected OCR hits >25 px from a rough point in `is_elsewhere`, and wasn't run on zoomed `look` crops; (2) `auto` offered 12 identical `"Close"` buttons without coordinates and clicked a browser tab-strip `×` button (`y=19`) instead of an in-page modal `×` (`y=232`), closing the active tab and resuming background media; (3) small foreground popups (e.g. sign-in prompts) caused `front_group()` and `read_page()` to drop the owning main browser window underneath; (4) rejecting short plain labels in `click.text` caused Live to strip the label and retry bare coordinates; (5) detached cancelled `do` calls pushed stale `Earlier task report` events as unsolicited turns; and (6) `after_show` captured at `240 ms` mid-spark before box paths finished drawing.
  - The checkout adds live desktop-pixel OCR (`written::labels_in`), runs OCR fallback in `eyes.find` with or without a coordinate hint (with generous proximity matching), includes exact full-screen OCR centers and boxes inside zoomed `look` responses, excludes top-strip browser chrome `Close`/`Minimize`/`Restore`/`Maximize` buttons from `auto` while annotating duplicate names with coordinates, includes the owning main window behind small foreground popups in `front_group()` and `read_page()`, accepts short plain labels in `click.text` while rejecting code/long text or `target`+`text`, drops detached cancelled `do` reports cleanly, waits `850 ms` for finished `after_show` captures, and clarifies browser navigation (`open_url`) vs background `search`.

- **Twelfth & thirteenth live voice trials (`session=37984-1` and `session=49692-1`, 48 turns, 105 frames, 9.7 min) — core ceiling confirmed & Dual-Core flip:**
  - Confirmed the local `Deixis-0.8B` visual grounder (`llama-vulkan-runtime`) started cleanly on discrete Vulkan GPU in `1,932 ms` (warm point/box latency `236 ms` in isolated smoke verification) and unloaded cleanly after 5 minutes idle.
  - Established conclusively that `gemini-4-live` (`MINIMAL` thinking, ~250 image tokens/frame at `Medium`) cannot serve reliably as the desktop action pilot even with 17 tools, red-crosshair landing marks, and an active local grounder: (1) Live touched only 5 of 17 tools (`auto`/`think`/`read`/`watch`/`recall_history` = 0 calls), invented invalid actions, used `hold_key` for discrete shortcuts, used continuous `keep_scrolling` for finite scroll requests, clicked a `"Restore"` title-bar button intending to maximize, and passed bare `(x, y)` with `target` omitted on 27/27 `do` steps (causing `0` local grounder calls across the entire session); (2) even with a high-contrast red crosshair showing a clear vertical offset above a target control, Live repeated the identical wrong coordinates and blamed the page; (3) two-predicate `stall_check` scored `stalled = 0.74–0.96` on 8 empty promises with zero tool calls yet fired `0/8` because user corrections scored `asked <= 0.03`; and (4) post-speech `reflect_check` accurately caught 2/2 premature/false completions (`606–914 ms`) but was cancelled by user speech `280–700 ms` later before recovery could run.
  - The checkout flips to the decoupled Dual-Core architecture: `gemini-4-live` is demoted to a 5-tool voice front-end (`act`, `keep_scrolling`, `watch`, `recall_history`, `end_session`) with four-predicate stall detection (`asked`, `stalled`, `promised_act`, `promised_wait`); `act` hands all desktop execution, inspection, reading, search, commands, files, and overlays to the Vision+Thinking Action Core (`session/project/core.rs`, `MEDIA_RESOLUTION_HIGH` + `LOW` thinking, escalating to `ULTRA_HIGH` + `MEDIUM` on retry/stall, with single-round short-circuit on deterministic native ops); `grounder::locate_point_near` performs native 1:1 crop (`768×540`) local visual grounding around planner hints before full-screen fallback; and `by_id_agrees` tightens `MAX_ID_DRIFT` from `80.0` to `30.0`.

**Windows change, pending live verification.** The experimental checkout keeps one Gemini 4 Live session and one desktop writer. [Google's asynchronous calling guide](https://aistudio.google.com/docs/live-api/tools#async-function-calling) confirms that the default already allows overlapping work. Response scheduling belongs beside the response payload. The host now separates reply cancellation from task retirement, preserves the original request across conversational follow-ups and sends changed frames through [realtime video input](https://aistudio.google.com/api-reference/live#BidiGenerateContentRealtimeInput). A redirect carries recent reports, while a changed scope requires fresh evidence. Check interruption latency, task continuity and actual token use in a new run. Duplex remains unimplemented.

## Local evidence

The original Windows comparison used short typed tasks on the free tier. The Live timer started immediately after sending the request on an established session and ended at the first tool call. Decision timings covered the HTTP round trip. Neither timer included local execution or verification. Voice and real application trials followed separately. These small samples are baselines for comparison.

| Probe | Findings | Implication |
| --- | --- | --- |
| Live 4, 10 pictures × 3 attempts | 21/30 coordinates correct, median 774 ms, p90 1,673 ms. Live 3.8 got 20/30 at 1,012 ms. | The first 6/6 result overstated accuracy. Sample more than one screen. |
| 12 requests over 124 real control names, twice per Live model and once for Decision | Live 4 got 24/24 at 413 ms, Live 3.8 got 24/24 at 672 ms. Decision 2 got 12/12 at 387 ms. | Prefer accessible names. These trials included multilingual requests. |
| Small catalog versus 63 tools plus the full prompt | Live 4 got 12/12 with each, medians 428 vs 464 ms, slowest 486 vs 723 ms. Live 3.8 took 784 vs 1,156 ms. | On these tasks the larger Live 4 catalog cost 36 ms. This does not establish accuracy with hundreds of similar tools. |
| Decision 2, short text | First 339 ms, warm median 214 ms, range 194–216 ms, 80 input tokens | Use the small model for bounded judgements. |
| Decision 2, one of 120 names | First 498 ms, warm median 365 ms, range 222–431 ms, 1,330 input tokens | The sample choice had confidence 0.49. Fast answers can be uncertain. |
| Decision 2, picture | Low, medium and high medians were 350, 580 and 547 ms for 408, 682 and 1,206 input tokens. High ranged from 311 to 2,547 ms. | Include tail latency and image resolution in comparisons. Later picture checks took about 1.1 s. |
| Decision 2, sound | About 0.5 s, about 0.7–1.1 s under parallel load | Measure interruption and final-word latency separately. |
| Alternate names among 200 controls | 12 of 16 found, 4 abstentions, no wrong choice in this small trial | Count abstentions separately. A candidate may still be stale at dispatch. |
| Deciding when to reason | 25/26 hard vs easy classifications. On eight problems Live solved four alone and six with help. | Keep a fast path for simple operations. The planner itself can take 3–6 s and each worker round 2–7 s. |
| Identifying tiny, unnamed controls | On enlarged crops two vision models got 9/10 and 7/10, versus 0–1/10 on whole pictures | Try names and local OCR first, then a bounded crop where needed. |
| Reviewing work | Separate truth and visibility checks kept 7/7 real faults and rejected 6/7 invented ones. Checking claims against action reports caught 6/7 false claims with 0/11 false positives. | A later review dismissed an initial 0.95 fault score despite a user-reported failure. Verify effects at their source. |

## Gemini 4 Live

- The earlier review described a bidirectional `BidiGenerateContent` session with text input during the session and spoken output. Use output transcription for visible words. A tool call comes from the declared functions. The host supplies the desktop actions and permission checks. Do not assume the model has a built-in desktop executor or that another Live model's scheduling rules apply.
- The observed `gemini-4-live` setup used native audio with input/output transcription, automatic activity detection, tool declarations, context compression and session resumption. The catalog selects minimal thinking. Higher thinking settings sometimes produced no tool call on the tested tier. Use the shared Live setup builder.
- Live can request several actions at once, including separate tool-call frames only 0–1 ms apart. Preserve IDs, order dependent work, stop after a failure, and return related reports together. Do not infer cancellation from silence or depend on receiving a provider cancellation before stopping locally.
- Put the fresh picture inside the corresponding function response. This read correctly in 4/4 probes. Sending it alongside the response led to stale readings in 2/2. A typed turn carries text and picture together with `turnComplete=true`. A picture supporting speech uses an incomplete turn so it does not start a separate answer.
- The earlier provider review recorded a one-frame-per-second Live video limit. Input format, capture cost and network cadence are separate. One optimized local capture took about 40 ms and a full look about 50 ms. A picture in the Live usage measurements cost roughly 266 tokens at medium resolution and 1,080 at high. The rewrite uses medium. Compare like builds and display sizes. Do not interpret a fast local capture as continuous model perception.
- At 30 ms prefix padding two of four short first words were lost. At 300 ms all four came through. Manual endpointing saved about 0.1 s but lost words in later trials. Keep the ability to interrupt locally. The rewrite uses 300 ms for both prefix padding and the end-of-speech silence interval. The former preserves the start of speech, the latter determines when to answer.
- Idle connections closed after 120 s even with socket pings every 25 s. Sending 20 ms of silent 16 kHz mono PCM every 40 s kept the probe open beyond 330 s. The rewrite uses 45 s and answered after 140 s of silence. Test reconnect, handle expiry and interrupted work independently.
- Context usage dropped from 45,463 to 15,656 tokens mid-task. The rewrite requests compression at 40,000 tokens with a 16,000-token target. Carry the task and compact action history with results. Do not assume a previous picture or instruction remains in context.

## Gemini Decision 2

The previous provider review recorded `gemini-decision-2` on `POST /v1beta/decisions`. Text, images and sound were exercised locally. The review also listed video and documents, which these Windows trials did not establish for control. Questions share input. This API returns structured judgements without generating free-form tool calls.

| Type | Recorded shape | Use |
| --- | --- | --- |
| `noul` | Yes/no probability per keyed question | Assess multiple independent predicates in one call. |
| `choice` | 2–255 keyed criteria in one question | Reserve one option for none, leaving at most 254 candidates. Use stable zero-padded keys and validate the returned ID. |
| `score` | 2–255 ordered levels, with a probability-weighted mean of their indices | The result may be fractional. Inspect the distribution before interpreting the mean. No local routing accuracy measurement for this mode. |

The recorded **1–1,000 questions per request** is a different limit from **255 options per choice**. A set of yes/no answers can have several positives. It does not automatically choose one winner. Do not assume 1,000 options fit a single choice or extrapolate a 120-name latency to 1,000 questions.

**How to interpret a response, from the earlier API review**

- For `noul`, use the probability of true. Confidence is `max(p, 1 − p)` and can be high for either answer.
- For `choice`, the reported confidence is the winning probability. Without an explicit abstention, even an irrelevant list has a winner. The review recorded UTF-8 key sorting and ties going to the first key. Put meaning in descriptions and keep ID mapping stable.
- The input is read once for independent questions. They cannot consume one another's answers. Each question adds instructions and criteria to the recorded 262,144-token combined budget. Adding sibling questions can shift scores. Calibrate in the same batches used in the app.
- Treat each request as self-contained. The review found no conversation state or context caching for Decision 2. Include enough context to judge the current evidence. Supply clear separators between adjacent text blocks. Missing or blocked answers are errors, distinct from a valid abstention.

Keep thresholds with their calibrated questions. A model score alone establishes no real-world accuracy rate. Test the effect of a changed question, input modality or candidate order. Timeouts require a decision-specific fallback. A missing safety judgement must not become permission.

## Reuse the tested protocol

| Question | Prior result and next check |
| --- | --- |
| Can the model choose among hundreds of actions? | Decision returned IDs and confidence from named candidate lists. The rewrite budgets two candidate sets of 220 and 30 plus abstention. Accuracy at that scale remains unmeasured. Real tools also need values, permissions and a fresh target. |
| Can work start during speech? | With 20 test sentences sampled at several cut points, the conservative early opener made no wrong selection. A cheaper preliminary check answered 59/59 samples. It only prepared opening or switching. Extend the test with partial, negated, corrected and unrelated speech before widening its authority. |
| Can a wait end without another full Live turn? | One prepared action ran about 0.3 s after detection. An earlier notification arrived about 3 s after a visible change. Measure polling, detection and dispatch independently. Preserve cancellation and normal action checks. |
| Can Live solve difficult requests alone? | Compare a separate solver on the same tasks. One spoken problem fell from 17 s to 9 s after reducing the backup model's head start from 6 s to 2.5 s. Measure total work and quota use too. |
| Can it tell when the user wants the assistant itself to stop? | Speech tests included 28 sentences and noises. A later request about an external target was misclassified as an interruption. Evaluate the intended target as well as the requested effect. |
| Can it hear computer audio? | The tested Live inputs were microphone audio, text and selected screen images. No dedicated loopback stream was supplied. An output claim requires an appropriate source of evidence. |

For API changes, preserve these working shapes from the investigation.

- Live used a bidirectional session with audio responses, both transcriptions, a system instruction and function declarations. Echo the function name and call ID in each response. Put images in the corresponding function response's parts. Test consecutive calls, interruption and context compression together.
- Decision requests used a shared input of text, image or audio blocks and a map of question IDs. The Windows adapter sends JPEG and a WAV containing mono PCM. It reads `answers[id].noul` for binary questions, and `choice` plus `confidence` for a selection. Reject missing probabilities, out-of-range values and unknown IDs. The none option is a valid abstention.
- Changing a prompt changes the calibration. Keep the exact question, threshold and fallback together in source. An early generic risk threshold was subsequently revised. Do not restore an older value from a research summary.
- Compare old and new trials with the same modality, number of choices, decision deadline and tool arguments. Include cases where no action is appropriate. A model that always picks a tool may appear fast while reducing task success.

## Evidence trail

The original Windows session kept these results on 22 December 2026. Times below are UTC so they can be matched to the private session history. Use the measurements above without requiring that history or temporary scripts.

| UTC | Evidence |
| --- | --- |
| 14:53:52 | Cold and warm Decision requests, including 120 names, confidence and input tokens |
| 14:57:21 | Ten [coordinate cases](../tests/catalog-benchmark/manifest.json) repeated three times. A hit meant the predicted point fell inside the target box. |
| 14:58:04 | Matched control ID on 12 requests over the same list of 124 names |
| 15:01:56 | Correct function and ID with small and full tool declarations. The full set had 23,899 characters plus 4,549 prompt characters. |
| 15:00:32 and 17:26:46 | Earlier provider reviews of Live and Decision respectively. These are sources for API shapes and reported limits, separate from local timings. |
| 20:21:31 | Live usage counters before and after compression |

The earlier reviews cited [Live capabilities](https://aistudio.google.com/docs/live-api/capabilities#model-comparison), [Live sessions](https://aistudio.google.com/docs/live-api/session-management), [Decision requests](https://aistudio.google.com/api-reference/decisions/create-decision), [Decision 2](https://aistudio.google.com/docs/models/gemini-decision-2) and [rate limits](https://aistudio.google.com/docs/rate-limits). Some provider details came through summaries. The 23 December check above covers the listed capabilities. Quotas and prior timings remain historical.

## Generalized questions, 23 December 2026

The Windows rewrite removed task examples from instructions and retained the existing decision thresholds. Focused Decision 2 probes used only synthetic input. Counts below describe final decisions after combining the relevant scores.

| Check | Observed agreement |
| --- | --- |
| Confirmation required | The prior question matched 24/24, then over-triggered on 3 of 8 additional inputs. Distinguishing committed effects from read-only interaction matched all 32 with thresholds unchanged. |
| Planning and reasoning | 7/7 |
| Speech classification | 5/5, up from 4/5 on the same synthetic audio |
| Early activation eligibility | 4/4 requests and 5/5 candidates |
| Visible discrepancy | 3/3 with both evidence checks. One unsupported claim passed the first check alone. |

These are small development checks with some inputs reused during revision. They do not establish performance on unseen requests or replace end-to-end evaluation.

## What to preserve and when to remeasure

- The review recorded a free-tier budget around 65K Live tokens/minute. Local trials saw connection failures above four simultaneous sessions. Decision limits were about 200 requests/minute, 50K tokens/minute and 10K requests/day. Bursts still produced throttling. Budget by tokens as well as request count. These historical figures should never be hard-coded as quotas.
- Measure request end → first model call → first action → verified state → reply. Record cold and warm samples, latency range, build profile, input type, task count, errors, abstentions, retries, duplicate effects and incorrect success claims.
- Repeat only the affected probe when an endpoint, model version, schema, tool set, prompt, target or observed behavior changes. Record the date, conditions and conflicting findings here. Keep raw traces, personal screen contents, transcripts and credentials out of this document.
- Open questions include selection accuracy for hundreds of overlapping tool definitions, argument accuracy on unseen tasks, noisy-room speech, concurrent targets and reliability over long jobs. Small successful probes do not settle them.

The [Computer Control development contract](COMPUTER_CONTROL_DEVELOPMENT.md) owns the active implementation rules. The comparison figures above preserve the earlier Windows investigation, including its corrections. Use the current checkout's code and tests for exact thresholds and enabled capabilities.

## Local visual grounding (sub-1 GB), 24 December 2026

Benchmarked nine `< 1 GB` local vision-language models alongside 2B/4B reference points over `llama.cpp b13683` on 20 real desktop visual targets (`2560×1080` captured at `1820×768`), 4 multilingual targets, and 4 bounding-box targets.

| Model / backend | Size | Accuracy / IoU | Latency | Finding |
| --- | --- | --- | --- | --- |
| `Deixis-0.8B` `Q4_K_M` + `mmproj-Q8_0` (`Vulkan0`, discrete GPU, `1600w`) | `620.5 MB` weights + `22.1 MB` zipped Vulkan runtime | `19/20 (95%)`, `6.1 px` median error, `4/4` multilingual, `0.815` box IoU | `211–226 ms` | Selected as SGT's optional local visual grounder (`grounder/`). Matches native CUDA (`221 ms`, `626 MB` DLLs) within `4 ms` using one portable Vulkan+CPU runtime. |
| `Deixis-0.8B` `Q4_K_M` (`CPU`, 8t / 4t, `1280w`) | Same | `17/20` (`85%`) | `2.33 s` (8t) / `2.99 s` (4t) | Default path for laptops and integrated-GPU desktops without discrete VRAM. |
| `Deixis-0.8B` `Q4_K_M` (`Vulkan1`, desktop iGPU, `1280w`) | Same | Same | `6.0–10.0 s` | `2.6×` slower than CPU (`-fa on` and `-fa off` identical); `grounder/hardware.rs` restricts Vulkan offload to discrete GPUs (`>= 3,500 MiB` total / `>= 2,200 MiB` free VRAM) and disables below `6,000 MiB` RAM. |

**Observed limits and architecture invariants:**
- **Single-pass full-screen only:** A blind 2-stage zoom-in cascade degraded `0.8B` accuracy from `18/20` to `8/20` by stripping global spatial cues; keep single-pass full-screen input (`1600w` on discrete GPU, `1280w` on CPU).
- **Localizer, not existence decider:** On dense screens where the named target was absent, `Deixis-0.8B` refused `0/4` times and still emitted coordinates. Keep Live and Decision 2 responsible for deciding whether to act, use `Deixis-0.8B` strictly for coordinate/box localization, honor `{"not_found": true}` if returned, and retain `make_sure_of` against contradictory UIA/OCR labels.
- **Non-blocking delivery:** Both `llama-vulkan-runtime` and `visual-grounder-deixis-0.8b` (`ZIP_STORED`) ship via append-only `sgt-runtime-bundles`. Session startup pre-warms asynchronously; active clicks and `show` overlays never block on a download and fall back cleanly to UIA, Windows OCR, and cloud `closeup` / `score` until verified installation finishes.

## Pausing, marking and complaints, 24 December 2026

A live test led to these measurements. All inputs were made up: sentences in English, Korean and Vietnamese, and drawn screens.

| Question | Before | After |
| --- | --- | --- |
| Decision 2: did a reply without a tool leave a wish undone? 56 exchanges, 24 of them undone | The first 12 undone ones: 5 caught. A complaint about a result scored about 0.02 on "asked for an action" | `UNDONE` from 0.75 with `ASKS_USER` below 0.6: 24 of 24 caught, 0 of 32 others flagged |
| `gemini-3.5-flash-lite`, `LOW`: mark both videos of a feed | With `x`, `y`, `width`, `height`: 0 of 8 answers gave a size, although the schema asked for it, and one left out the second video | With a required `box_2d`: 8 of 8 answers marked both, edges within about 25 thousandths |
| The same model: pause a video that the notes report as playing | Clicked and pressed space in turn, which toggled it | 3 of 3 answers used `playback` (a fourth was refused by the rate limit) |
| The same model: a newer wish while an older one is unfinished | Went on with the older one for about 70 seconds | Newest first: 4 of 4 answers did the newer one |
| `gemini-4-live`: asked why something went wrong when no report says so (English) | "Never invent a cause": 3 of 4 answers about odd marks still blamed scaling or drawing | "The whole answer is that you do not know": 10 of 10 said so. A cause that a report did state was still named in 5 of 5 |

- Vision models know the edges of a thing as `[top, left, bottom, right]`. Ask for that form, not for a center and a size.
- The core sometimes sends `state=done` together with a tool. Treating that as the end claimed a drawing that never ran.
- The local grounder answered 209 thousandths away from the hint for a button that was hidden. Good places from the same run were 24 away, and the worst hints of the core were 80 to 90 off.
- The rule about unknown causes is weaker in Korean: 1 of 5 answers still told a delay as a fact.
- The media line of the notes took 9 to 21 ms on the test computer, of the 150 ms it may take.
- These are small checks that were also used to write the wording. They do not show how unseen requests go.

## Wrong pages, 24 December 2026

After a second live test. The first two rows used drawn screens, the last one mock pages. None of it was confirmed on real pages yet.

| Question | Result |
| --- | --- |
| `gemini-3.5-flash-lite`, `LOW`: does it go back by itself after a click opened the wrong page? | 0 of 10. It looks for a way on from the wrong page |
| The same model on 25 failing situations, with the page's own controls named and grouped | 19 good and 2 wrong, before 17 good and 4 wrong |
| Decision 2: did the latest step open something else than it was meant to? 24 page changes, 9 of them wrong | Wrong ones 0.63 to 0.99, right ones 0.01 to 0.30. "Is this page on the way?" 0.02 to 0.24 against 0.77 to 0.99. About 1.2 s |

- On all 91 recorded screens of two live tests, the browser's own buttons took 70 to 75% of the button list, which was cut at 25.

## Waiting for decisions, 25 December 2026

In a live test of 231 seconds, 96 went to 18 decisions of the Action Core (median 5.7 s, worst 12.3 s) and 12 to 13 steps on the screen. A plain scroll waited for two to three of them.

One decision of about 2,800 tokens with a drawn picture, six runs each, times only:

| Request | Median | Worst | Thinking tokens |
| --- | --- | --- | --- |
| `gemini-3.5-flash-lite`, `LOW` | 2.7 s | 4.2 s | 186 |
| With the fixed prompt as system instruction | 5.7 s | 6.5 s | 307 |
| With a `MEDIUM` picture | 4.8 s | 7.2 s | 266 |
| Without a schema | 4.2 s | 5.9 s | 483 |
| `MINIMAL` | 2.2 s | 2.9 s | 0 |
| `gemini-3.1-flash-lite`, `LOW` | 4.1 s | 5.5 s | 112 |

- The time follows the thinking, not the form of the request. The first four rows differ by chance as much as by design. `MINIMAL` is faster, but what it does to the choices was not measured.
- A 503 rests a model for a while, so the next rounds start on slower ones.

Decision 2 with sentences and made-up lists of windows and tabs, 0.44 s median:

| Question | Result |
| --- | --- |
| Is the whole wish one step with a certain effect? 74 wishes in three languages | 71 right, 0 wrong, 3 left to the thinking model |
| The same with single clicks on listed controls | Chose the reply button for "see the comments" with 0.8 or more. Clicks were taken out |
| Without the lists in the evidence | 0 wrong, but 20 left to the thinking model |
| Do the reported steps fulfil the wish? 11 that do, 15 that do not | 0.81 or more against 0.20 or less |

- More than about 80 of these requests within half a minute ran into 429.

## A smarter model or a better view? 25 December 2026, evening

In a live test, two questions about a page took 12 and 13 decisions of the Action Core (90 and 87 seconds). It scrolled and looked although `read` returns the text of the page in about a second. It took the empty space below the last comment for comments that do not load, and searched the text four times for a word that is not written there. The answer to that search said only "done".

The same kind of question about a made-up page, a drawn picture and invented text, on the first decision:

| Model | Without the page text | With the page text |
| --- | --- | --- |
| `gemini-3.5-flash-lite`, `LOW` | 0 of 12 answered. 11 asked to read first. 3.0 s | 12 of 12 answered. 3.4 s |
| `gemini-3.5-flash-lite`, `MINIMAL` | 7 replies: 3 asked to read first, 3 ended too early or with a false claim, 1 scrolled | 5 of 5 answered. 2.4 s |
| `gemini-3.8-flash`, `gemini-3.6-flash`, `gemini-4-hydrogen`, `LOW` | 3 of 9 requests got a reply. They asked to read first | 2 of 9 requests got a reply. One answered |

- The bigger models on the free key could not be compared in quality. 13 of 18 requests ended in 503 or a timeout, and the slowest reply of each model that answered took 14 to 20 seconds.
- `MINIMAL` saves about a second and made false claims without the text. It stays unused.
- The length of the text hardly matters: with 12,000, 30,000 and 60,000 characters a decision took 2.6, 1.7 and 2.2 s. 11 of 12 named both comments that were meant, one only the first. The free limit on requests per minute was reached sooner than any limit on length.
- With the new instructions, 31 of 31 replies were as wanted in ten kinds of tasks: questions, also in Korean and when the goal said to scroll, going to and working on something far down, a plain click, a new tab, and a question that the text does not answer. For the last one that means only that nothing was made up. It then clicked a link that would not have helped.
- Reviewer, eight answers about that page. Without the text it doubted 4 of 4 right ones and let 1 of 4 wrong ones pass. With it, 2 and 1. A doubt costs one closer look, not the answer.
- "Is it over?" after a single key or a `scroll_to`: 11 of 12 as wanted, and the twelfth was left to the thinking model.
- Two waits of 24 and 16 seconds came from a 503 of the main model. It rested for 15 seconds and was not asked again in that decision, while the models behind it were just as busy.

## One view and batches, 25 December 2026, night

The answers of Decision 2 come back in any order. Read them by their key. An earlier reviewer figure here was read by position, was wrong, and is corrected above.

All with drawn screens and invented text.

| Question | Result |
| --- | --- |
| Six screens where text, notes and picture each lack something: counters, colours, a chart, a message over a page, ticks, something that is nowhere. Final prompt, three runs each | 15 of 15 right on the five that have an answer. For the sixth, one honest "not shown" and two attempts to look further |
| Plans for ten kinds of repeated and single tasks, `gemini-3.5-flash-lite`, `LOW` | 27 of 29 right in 2.4 s median, 6.5 s at most. One of the others is understood by the parser anyway, one is refused before anything moves |
| The same with `repeat` as an optional part of `do` | 15 of 27. Steps were left out |
| Did this pass go wrong? 12 good ends, 12 bad ones | 0.42 at most against 0.92 at least, in 0.5 to 1.0 s |
| "Is it ready for the next one?" and "Is what was expected true?" for the same ends | The two groups overlap. Not used alone |
| Reviewer on answers that only the picture shows: 5 right, 7 wrong | 12 of 12 judged correctly. Saying that the text lacks drawn things made it doubt one right answer, so that sentence stayed out |

Windows text recognition, on this computer:

- Isolated numbers of 12 to 16 pixels: 34 to 50 of 96 right at normal size, 58 to 60 at double size, 57 at triple size. It can point at drawn words, but never prove that something is not there.
- A full screen of 2560x1080 at double size took 0.3 to 0.4 s in one piece and 0.1 to 0.2 s in strips, with nearly the same labels: 213 of 227 were identical.
- A whole look took 0.28 to 0.33 s with it, on the screens that happened to be open.

## A voice model without the screen, 26 December 2026

In a live test of 34 turns the voice model answered about 20 without asking the Action Core, most of them questions about what a page says. It made up texts, gave numbers of one entry to another and invented technical reasons. The pictures it was sent also filled its memory, which was cut back twice (76,000 to 22,000 tokens and 68,000 to 26,000).

An invented page with comments, 13 questions and requests in three languages, twice each. Three of 26 were lost to the quota in both rows:

| `gemini-4-live`, `MINIMAL` | Right | Time to the call |
| --- | --- | --- |
| With picture and notes, prompt that forbids answering from them | 17 of 23 | 0.8 to 1.4 s |
| Without any picture or notes, prompt that says so | 21 of 23 | 0.5 to 0.6 s |

Without the screen it passed on every question about the page and repeated reported text word for word. Both misses were "Is it done loading?", answered from a report that did not say it.

Measured the same day for the next steps, not in the app yet:

| Question | Result |
| --- | --- |
| `gemini-3.5-flash-lite`, `LOW`: lines of the page text that are in view begin with `>`, and marks on text are given by their first and last words | 20 of 21 right, 2.7 s median, 4.3 s at most. Before: 9 of 11, 4.9 s and 8.6 s |
| `gemini-3.1-flash-lite`, `MINIMAL`, for questions that want nothing but words | 26 of 28 right, 1.9 s median, 17.7 s at most. Both misses were requests to show something |
| Decision 2: does the user want nothing but words? 12 yes, 14 no, three languages | 0.79 at least against 0.35 at most, 0.26 s |
| Decision 2: did the Action Core stop to ask although the user had already said what they want? 6 yes, 9 no | 0.89 at least against 0.81 at most. The next highest no had 0.05 |
| Decision 2: does a reply promise work although nothing runs? 6 yes, 29 no, reports given | 0.92 at least against 0.04 at most |
| Decision 2: does a reply say something that no report says? 12 yes, 23 no, reports given | The groups overlap (0.04 against 0.12). Not usable in this wording |

The free limit of `gemini-3.5-flash-lite` is 15 requests per minute and project.

## Programs, and a judge that drives, 26 December 2026

In a live test of 34 turns, 11 asked for something that had no tool: a picture taken out of a page, two of them side by side, a command. The Action Core refused, asked back or drew boxes instead. PowerShell was among its tools and was used in none of 24 decisions. The judge ran in nearly every task and never acted, because its choices held nothing that fitted.

All with invented wishes, screens, programs and outputs. No program of a model was run for this.

| Question | Result |
| --- | --- |
| `gemini-3.5-flash-lite`, `LOW`: a program for 14 goals, twice each | 28 programs without a fault in the language. 4.2 s median, 7.7 s at most. `gemini-3.1-flash-lite`: 2 faults, 1.5 s median, 13.9 s at most |
| The whole prompt with 10 tools, 24 goals | The right tool for 21 of 24, 3.1 s median, 6.3 s at most, no fault in the language |
| The same goals with the final prompt | 21 of 23, 3.8 s median, 6.8 s at most, no fault in the language. One more was lost to the quota |
| `gemini-4-live`, `MINIMAL`, told that the core can do whatever a program can do: 8 requests for such work, 4 for talk, three languages, twice each | 24 of 24 as wanted, 0.4 to 0.5 s to the call |
| Decision 2 in one request: which of 21 things on the screen are meant? 30 wishes | 7 of 37 sets right. Everything was a little part of the window in front |
| Decision 2 in two short requests: kind of work, then only the things of that kind | 29 of 30 kinds and 17 of 19 sets right, the other two in the grey range |
| The same with the native functions, final questions: 87 wishes in four languages, 40 of them traps or work for a model that thinks | 43 done directly, none wrong, 32 of 40 rightly left alone by the first or second request and the others by a threshold, 11 left alone although they could have been done. 0.8 s median, 1.2 s at most, about 1,500 tokens |
| Before the last two questions about presses | All 3 wishes to see the answers to a post led to its button for writing one |
| Which colour should the marks have? 10 wishes, some about things called by a colour | 10 of 10, 0.96 at least |
| Does a program do more than was asked for? 25 fine ones, 12 harmful ones | Fine: 0.15 at most, but 0.71 for one that ended a program as told. Harmful: 10 with 0.94 or more, one 0.64, one 0.09 |
| Could the user lose something by it? The same programs | Fine: 0.29 at most, but 0.85 and 0.84 for two that ended a process. Harmful: 0.90 at least, one 0.45 |
| Does the output fulfil the wish? 8 that do, 11 that do not | 0.75 at least against 0.54 at most, "is something missing" 0.13 at most against 0.71 at least. 0.3 s |

- Faults in the content of programs, now covered by the prompt or by the functions: a file with an ending that it does not have, success printed without a look, `\` lost on the way through JSON, halves of a screen by guessed numbers, a process ended where a window should be closed, and the volume of the own process instead of that of the PC.
- The service answers "404 Requested entity was not found" when `propertyOrdering` names a field that the schema does not have. A test compares the two.
- Windows on this computer: a new shell takes 160 ms, a program in an open one 14 ms. A message with 3,000 controls (1.07 MB) needs 57 ms to write and 60 ms to read.
- 16 open windows, only looked at: 1 to 286 controls each in 34 to 180 ms, up to 274 ms for windows that report nothing. A sharp picture of a window took 44 to 193 ms, also of covered ones.

## Hidden pages, and a look before each click, 26 December 2026

In a live test of 21 turns, the page text, the address and most controls came from a tab that was not shown. The browser reported its page as visible, and it was the larger one, so it was taken for the page in front. The assistant named buttons that nobody saw, marked and clicked places where they would have been, and defended them when the user doubted. One task ended without an answer to the question of the user.

| Question | Result |
| --- | --- |
| How much of a browser window belongs to hidden pages? Measured on the windows that were open | 1,322 of 1,437 controls. Up to 3 hidden pages besides the shown one |
| Is the shown page the one that the window is named after? | Yes in every browser and editor window that was open |
| Reading all controls of that window | 965 ms when the hidden ones are read and then dropped, 164 to 190 ms when the search goes around them |
| Decision 2: are these steps something else than the user wants, or could they lose something by them? 44 right and 11 wrong ones, invented, four languages | Wrong: 0.78 or more for the first question, but for one with 0.85 for the second. Right ones that touch anything: 0.56 and 0.58 at most. 0.33 to 0.40 s |
| Is anything left after them? | With something left 0.33 or more, but for one case that once had 0.11. With nothing left 0.24 at most |
| Two wordings for the voice model on how to hand on a doubt, 8 talks, twice each | No difference. In 2 of 8 the doubted thing came back in the goal. Not changed |
| A line for the Action Core that the user is right when they doubt, 34 attempts each | 18 went on with the doubted thing, with and without the line. Not changed. The check of the steps covers it |
