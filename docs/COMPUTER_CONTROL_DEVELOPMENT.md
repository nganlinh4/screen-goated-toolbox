# Computer Control Development Contract

Normative for `native/control_core` (shared Dual-Core + Decision 2 thinking core
used by Windows Computer Control and Android Phone Control via
`libsgt_control_core.so`) and `src/overlay/computer_control` (Windows platform
host).

Read [Gemini Live and Decision findings](COMPUTER_CONTROL_MODEL_FINDINGS.md)
before changing model selection, tool use, speech, grounding or verification.

## Generality

Keep instructions and descriptions independent of specific tasks. Omit
examples, sample utterances, named targets and workflow recipes. Specify each
tool's inputs, preconditions, effects and evidence in its declaration. Keep
shared prompts limited to rules that apply across tasks.

For each reported failure, identify the violated invariant. Test it with
different targets and with a case where no action is warranted. Reuse or
simplify existing behavior. A new tool must expose a distinct, reusable
capability. Keep concrete inputs in isolated tests and out of model guidance.

## Shape

```text
 microphone ─► ear ─┐                               ┌─► mouth ─► speakers
 typing box ────────┴─► talk ─► Live voice frontend ┼─► act ─► Action Core (Vision+Thinking) ─► hands (10 tools) + local Deixis-0.8B
                         ▲                          └─► keep_scrolling / watch / recall_history
                         └───────────── verified result ◄── Action Core / hands
```

- **Decoupled Dual-Core architecture:**
  - **Voice Front-End (`gemini-4-live`, `BLOCKING`):** Handles natural
    multilingual voice I/O, direct streaming idle audio (`aside = false`,
    `260 ms` VAD), instant interruption, and **only 5 intent tools** (`act`,
    `keep_scrolling`, `watch`, `recall_history`, `end_session`). Live never
    authors raw coordinates, control `#id`s, or complex tool schemas.
    **It never sees the screen.** No message to it carries a picture or the
    notes of one (`session/wire.rs`), so whatever it says about the computer
    comes from a report. With a picture it answered from the picture instead of
    asking, and the pictures pushed the talk out of its memory. `talk` still
    looks at the screen at each request, for the host's own decisions.
  - **Action Core** (`session/project/core.rs`, `core_schema.rs`) handles both
    Live handoffs and direct text goals. The working models normally use
    `MEDIA_RESOLUTION_HIGH` and `LOW` reasoning. Recovery uses
    `MEDIA_RESOLUTION_ULTRA_HIGH` and `MEDIUM` reasoning in the same order.
    The standard tool set supports desktop interaction, observation, native
    operations, programs, overlays and search. GUI test mode exposes only
    `do`, `batch`, `read` and `look`, excluding direct launches within steps.
    A verified, self-contained operation can finish in one round. Clicks,
    typing and multi-step work require checking the resulting state.
    Silent sessions report directly to the orb.
  - **Local Visual Grounder (`grounder/`, `Deixis-0.8B` over
    `llama-vulkan-runtime`):** Runs crash-isolated in a Job Object on loopback
    HTTP, pre-warms asynchronously on session start without blocking actions,
    looks at a pixel-exact crop around the planner's hint (`768×540`, larger on
    larger monitors) before the whole screen, disables gracefully below
    `6 GiB` RAM, and unloads after 5 minutes idle or 20 seconds after the
    session. A server that hangs is stopped and replaced after a minute. The
    badge says how a download ended, and `grounder/setup.rs` tells Live silently
    at rest, so that it can answer when asked.
  - **Decision 2 Reflexes (`judge.rs`, `session/reflex.rs`,
    `session/meaning.rs`, `session/stall.rs`):** Powers the 48-action `system` catalog, idle typed
    1-step reflexes, interruption/speech classification while busy or after
    ambient room speech, window/tab/control disambiguation, `watch`, and
    stall detection (`UNDONE`, `ASKS_USER`, `PROMISED_ACT`, `PROMISED_WAIT`)
    that catches empty promises and apologies, also after a complaint that asks
    for nothing in so many words.
  - Rolling in-memory session history (`session/memory.rs`, exposed via
    `recall_history`) preserves timestamped words and actions across context
    compression.
- `eyes` read the screen: clean picture (plus sharp zoomed sub-region crops via
  `look`), display pixel dimensions (`Screen: WxH px`), indexed `#id` control
  names with UIA actionability flags (filtering occluded duplicate input fields
  when an exposed sibling exists), live cursor position (`Cursor: x,y`), active
  overlay summary (`Overlays on screen: ...`), foreground URL, structured page
  text/links (`eyes/page.rs`), and visible windows (excluding non-minimized
  off-screen parked windows). `hands` act directly without confirmation
  prompts (`guard.rs` and `tongue.rs` removed), support `hover`, `middle_click`,
  continuous Catmull-Rom `move_path`, relative pointer `move_relative`, stateful
  `mouse_down`/`mouse_up` with RAII batch cleanup, sustained `hold_key`,
  wake-on-change `wait_for` with chronological motion-frame bursts, and smooth
  40 Hz high-resolution adjustable `keep_scrolling` (with live pace
  replacement), verify pasted text actually lands rather than treating a
  read-only page `TextPattern` as proof of input, ignore playing-video motion
  when foreground window handle and title stay unchanged, and preserve tab
  identity across dynamic browser status badges while restoring the previous
  active tab after closing a background tab. `stage` writes and draws
  (supporting `control_id`, stripped target coordinates, independent
  width/height, auto-fading transient marks, live overlay inventory, stable
  note styling across in-place updates, clean non-telemetry sketches, and full
  placed-bounds feedback), and clears transient drawings automatically when
  desktop actions execute. `session` holds the conversation across reconnects
  and resets `follow_up` whenever work returns to idle so later requests and
  stall checks stay active. Opt-in isolated debug capture (`trace/capture.rs`)
  records a self-contained single-file `events.jsonl` with turn-relative
  `elapsed_ms`, lifecycle/step timings, Live token usage, Decision 2 latency
  and tokens, stall checks, `closeup` crops/scores, and post-`show` screenshots.
- The orb page (`orb/orb.html`) is shared with Android. Everything around the
  orb lives in `stage/page` and is Windows only for now.

## Reflexes

`judge.rs` asks a decision model that returns probabilities only, for text,
pictures and sound. It answers in 0.3 to 1 second.

| Asked by | Question | When there is no answer |
|---|---|---|
| `session/meaning.rs` + `session/reflex.rs` | Speech meaning (`FOR_US`, `STOP`, `REACTION`, `FINISHED`) when busy or after ambient room speech, and fast 1-step reflex routing for idle typed input | treat as meant for us and forward to Live |
| `session/stall.rs` | Did the reply leave a wish undone, or promise to act or to wait, without doing it? | leave the reply as it is |
| `hands/system.rs` | Fast catalog dispatch (`choice` over 48 native Windows WASAPI audio, theme, window/desktop, settings URI, and OS-fact actions) | report no catalog match so Action Core can write a program or use `do` |
| `closeup.rs` | Exact center `(x, y)` via `score` (21 levels/axis) and `visible` `noul` on an enlarged crop | fall back to the given point |
| `hands/work/aim.rs` | Which control is this one under another name? Is what lies at that place the thing that was meant? | report the missing name |
| `hands/work/focus.rs` | Which open window or tab matches when exact/prefix matching misses? | report missing target |
| `hands/work/surprise.rs` | Do these keys belong into the program in front? | go on |
| `hands/work/batch/check.rs` | Did this pass of a batch go wrong, or is something in its way? | count the pass as unchecked and say so in the report |
| `session/watch.rs` | Is what the user waits for visible now? | try again, then say so |
| `session/project/quick.rs` + `session/reflex.rs` | First round: is all of the wish one step with a certain effect, and which one? After such a step: is everything the user wants fulfilled? | the Action Core, which thinks at the same time, decides |
| `session/project/direct.rs` | First round, at the same time: does the wish come down to marking, showing, copying, saving or pressing something in view, or to arranging windows? Then: which of these things, how, and is anything left over? | the Action Core decides |
| `session/project/vet/steps.rs` | Before clicks, keys and batches, before a step that is to end the task, and right after resolving a click target (`check_resolved_target`, over the resolved label, kind, owner, href and rejected targets): is it what the user wants now, could they lose something by it, is anything left after it? | ask once more, then the step is not done and the report says why. A step that only looks is done, and the task goes on after it |
| `session/project/vet/programs.rs` | Before a program runs: does it delete, overwrite, end, change or send out something the user did not ask for, or could they lose something? | ask once more, then the program does not run, and the report says why |
| `session/project/quick.rs` | After a program: does what it printed fulfil all of the wish? | the Action Core reads the output |
| `session/project/detour.rs` | Did the latest link open another page than it was meant to? Then the app records the resolved target as rejected, increments failures across the back navigation to force escalation, and goes back in the same tab, at most three times per task. | stay on the page |
| `session/review.rs` | After steps on the screen, or after an actionless completion when off-screen page text is present, do the picture, the viewport-visible text and the list of steps contradict what the Action Core claims at the end? At most one correction per task. | return `unverified` and log `review_failed` |

- Each threshold stands beside its question in the code, with the measurement
  behind it. Change a question only together with a new measurement.
- A single first-round Decision request combines the reflex and eligible native
  operation questions. A conclusive result skips the planner request. GUI tests
  go straight to the constrained planner and retain target and outcome checks.
- Single steps with a certain effect (`session/reflex.rs`) are bringing up a
  window, switching or closing a tab, one scroll, pause and resume. They run
  before anything thinks, for typed input and for the first round of a task.
  Clicks are not among them: a button that merely fits the topic looks right to
  the judge. `session/project/direct.rs` presses one only when three more questions
  agree, and a press is always looked at afterwards.
- **The judge drives wherever it is sure** (`session/project/direct.rs`). It is
  given the lists of what is in view and calls the native functions itself, in
  about 0.8 seconds instead of 3 to 4. One thing that is neither clearly meant nor
  clearly not meant, or anything left over, leaves all of the wish to the core.
- `session/project/effect.rs` separates dispatch from proof. A verified window
  or tab report can finish a single deterministic operation. Scrolling needs
  observed movement. Keys and uncertain targets need inspection even when
  pixels changed. Only nonempty program output can reach the quick outcome check.
- **Planner calls get page or document text split by visibility**
  (`eyes/page/whole.rs` and `PageText` in `native/control_core`), separating
  text currently inside the viewport from loaded off-screen text up to 40,000
  characters. This read begins only when a planner request is needed and has
  a 1.5 second budget. `review.rs` sees only viewport-visible text so off-screen text
  never validates a visibility claim. Factual questions about document content
  can be answered directly; requests to view off-screen content scroll it into
  view first. Give a model what it needs to know before adding a rule about how
  to look for it.
- **One view from three sources.** The page text has all words but no looks, the
  notes have places, the picture has what is only drawn. `eyes/drawn.rs` reads
  the picture of the window in front beside every look and adds the words that
  the program does not report as controls of the kind `written`, at most 40. They
  get numbers and stand below the entry they belong to. Text recognition misses
  many single digits, so the prompt sends the model to the picture for the rest.
  When the sources disagree about what is in view, the picture is right.
- `scroll_to` brings words of that text into view from anywhere, through the
  accessibility interface, and checks where they are afterwards. `read` with `from`
  goes on in a longer text, `read` with `query` searches all of it and says so when
  the words are not written there.
- Planner calls skip workers on cooldown. A later consultation can use them
  when the host reports they are eligible again.
- The record says what a step really did: direction and distance of a scroll,
  whether the view moved, and when nothing on the screen changed. "Done" alone
  only means that the input was sent.
- Normal idle voice streams directly to `BLOCKING` Live with zero pre-buffering
  delay.
- When Live finishes a non-suppressed turn with zero tool calls and
  `session/stall.rs` (given the prior assistant claim and latest `act` summary)
  finds that a wish on the computer is still undone or a prior claim was
  disputed without re-checking (`DISPUTED_UNCHECKED`), and that the reply asked
  the user nothing, the host sends at most one continuation nudge per user turn.
  The wish may be a complaint about an earlier result.
- The goal states the outcome in the user's words, never a control to use. The
  voice model does not see the screen, so the Action Core may choose a better way.
- When a step opens another page, the record says from where, to where and whether
  in a new tab. `open_url` always opens a new tab, so it never serves to go back.
- The result of finished work lists its last steps, so that Live can answer
  questions about them truthfully.
- Words added to a running task bring the conversation up to date. They stand
  first in what the Action Core reads, and what was asked before follows as the
  part that may be over. A step that runs again is counted in the record, and
  from the second repeat on the core thinks longer and gets a sharper picture. An
  end that comes together with a step counts only once that step ran.
- The progress that Live answers from begins with "Not finished yet".
- `act` runs without confirmation prompts, speech-withholding gates,
  speculative planning, scope gating, or recovery lockouts. The check of steps and
  programs (`vet.rs`) asks the user nothing: it sends them back to the core, which
  finds another way. Earlier rejections never lower the threshold. Transient `show`
  drawings clear automatically whenever desktop actions begin. Running timers
  stay. Before sending `wire::done` for a `BLOCKING` tool
  response, the host hushes any leftover pre-tool audio without suppressing
  the post-tool reply that follows in the same turn.

## Batches

```text
 row or control ──► pass: steps ──► at rest ──► judge: did it go wrong?
       ▲                                          │ meanwhile the next one
       └──────────── scroll on, next ◄────────────┘ (the first one waits)
```

- When several things need the same steps, the Action Core plans one pass
  (`batch`, `steps/batch.rs`) and `hands/work/batch.rs` runs it for all of them:
  for each of the `rows` it wrote out, or for `every` control of a name and kind,
  from the present place downwards. Nothing in it knows any program.
- All rows are filled in and checked before anything moves. `{it}` is the control
  of the pass. An `optional` step is left out when its target is not there.
  `read_text` puts text into the report, after waiting for a page to arrive.
- Every pass is checked by the hands, as any step is, and by the judge, which looks
  at the picture. The first pass is waited for. Later answers come while the next
  pass runs, so at most one more pass follows a bad one. Two passes in a row that
  change nothing end it too.
- `hands/work/batch/ledger.rs` knows which controls had their turn by the number
  Windows gives each one (`Control::mark`), and by name and entry when a list was
  made anew. Where neither can tell, the batch ends and says so. A thing must
  never get its pass twice.
- It ends at the first problem, after 200 passes or 15 minutes, and at once when
  the user takes over. The report names who had a pass, what was noted and why
  it ended. The count stands behind the name of the job under the orb.

## Long jobs

- `session/project.rs` executes both the decoupled Vision+Thinking Action Core
  (`session/project/core.rs`: 10 tools with
  `MEDIA_RESOLUTION_HIGH`/`ULTRA_HIGH` vision, adaptive thinking escalation,
  native-crop local visual grounding, and single-round short-circuit on
  deterministic native ops) and explicit `act(mode="gather")` multi-view
  verification jobs. Both reply directly to Live's `BLOCKING` `act` call with
  the verified outcome and fresh screen.
- A picture carries its monitor and the window that was in front of it. It is
  valid until something may have changed the screen. A round reuses the picture
  of the report it answers, and looks again after everything else: a tool that
  returns no picture, a zoom, a drawing, a search, a rejected step, or a report
  that had to wait. A step is checked against the picture the decision used,
  never against the moment it is sent.
- The task owns its worker, record and observations. A question while it runs
  gets a progress summary. What the user adds or corrects arrives as another
  `act` call and joins the running task: a decision made without those words is
  dropped, and the newest call gets the result. Goals that cannot join (during
  `gather` or a reflex) wait and start by themselves. No request is refused
  because something is running. A stop or redirect retires the task and
  everything that waits.
- `session/project/record.rs` keeps every attempt with its report. The latest is
  nearly complete, older ones shrink, none disappears. What a round saw stays
  with its entry, because later rounds never see that picture. Within one report short
  values come first, then texts, then lists, and whatever is left out is said.
- Failed attempts raise image detail and thinking effort while preserving the
  working model order. More than six consecutive failures or four unchanged
  GUI rounds end the task. Uncertain targeting remains a failed attempt even
  if pixels change. A quick service failure gets one additional planning round.
- A single desktop thread processes all generations in order. Retirement
  stops the old input controller and disconnects its reports before allowing
  another generation. Provider cancellations detach only their reply ID.
  A detached job reports every outcome as an event after speech, also a
  problem, a stop or an open question.
- `session/mind.rs` selects up to two distinct available workers from
  `control_working`. Only if none is available can interactive reasoning use
  `control_stuck` and then `control_thinking` as alternate pools. An error advances
  immediately. A slow interactive call gets a second worker after seven seconds
  under a shared 30-second deadline. Provider HTTP retries are separate.
  `session/search.rs` runs cancellable live web searches through configured
  free-tier search endpoints (Groq `browser_search`
  when configured, falling back to Google `gemini-robotics-er-2-preview` with
  `googleSearch`). Each ID gets one attempt per request under shared
  cancellation.
- `control_working` supplies independent review. A `gather` job whose check
  fails returns `unverified`. A missing review must never trigger a repeat of
  the action.

## Gathering evidence

Live chooses the mode on `act`. The default carries out a goal. Use `gather` for
answers requiring additional observations or verified coverage.
Only supply `count` for an exact requested result size. This handoff uses the
existing project worker and the original user words. It does not depend on
the speculative reasoning classification.

- `session/project/gather.rs` records source boundaries and distinct findings
  per view. Stable keys identify repeated observations of one occurrence.
  Discovery order is retained. Scrolling yields after at most three notches
  for another observation. Continuous motion is still available in direct mode.
- The worker retains its screenshots and findings in memory for this job.
  An independent review request sends the collected JPEGs and the proposed
  result to the configured Gemini review worker. Limits are 10 MiB of JPEGs,
  64 KiB of serialized observation data and the ordinary project round limit.
  An unavailable or inconclusive review cannot establish success.
- A verified answer goes directly to a paged, plain-text note. Live receives
  the same result for a short spoken answer. Use the user's requested language
  across both. The automated host cannot certify the accuracy of model readings.
- `end_session` is available on direct user turns. It cancels the session,
  dismisses the orb and leaves other applications running. Stopping an action
  remains separate.

## Meaning belongs to the model

- Rust never looks for phrases, languages, apps, sites or people to allow,
  refuse or reroute something.
- Code decides only about structure and effects: which control is meant, whether
  the screen changed under a step, whether a step needs a yes, who holds the
  mouse, what was heard.
- An unknown or half-right request is understood as far as it safely can be: a
  second question to the model costs the user about a second.

## Acting

- For desktop UI work the model sends all steps it can foresee in one `do`. They run in order and
  end at the first surprise; the report says how far they came and brings a
  fresh picture for the next decision of the Action Core.
- Verified `#id` first, names second, places last: every enabled interactive
  UIA control printed in `view.notes` (including in-page tabs inside a document
  area) carries a contiguous deterministic `#id` matched by kind, area and
  name (`eyes/page/text.rs`), while screenshots stay clean and un-obscured.
  A supplied ID binds the action to that observation. Mismatched, missing or
  stale IDs fail the step before input. The host can recover a moved target
  only by its current accessibility identity. Unnumbered targets retain name,
  OCR and visual resolution.
- A fresh screenshot and accessibility inventory accompany GUI reports.
  Successful follow-ups with multiple usable named controls skip the auxiliary
  full-window OCR pass. Initial, failed, uncertain, sparse and explicit `look`
  observations retain OCR. Targeted recognition remains available.
- `replace_text` checks the focused field and foreground window, skips an exact
  existing value and reads the complete value back after input. Incomplete,
  changed or mismatched readback stops the batch for inspection. `type` inserts
  at the caret. Short readable fields are checked for a single insertion or
  selection replacement. A failed readback must never trigger a blind second write.
- Window-level tabs (outside document bounds) remain separated into
  `snapshot.tabs` for `select_tab` / `close_tab`, whereas in-page tab controls
  inside document bounds stay interactive click targets in `snapshot.controls`.
- Where a program names nothing, or a word is drawn on a page, the names are
  read from the picture of the window by Windows itself (`eyes/written.rs`). It
  runs on the computer, in strips side by side, and takes 0.1 to 0.25 seconds. A control without a name
  goes by its description.
- For a target without an accessible name or readable text at the point,
  `hands/work/aim.rs` (`locate`, `in_open_list`, `look_closely`) and
  `stage/placing.rs` (`find` via `locate_box`) prefer the local visual grounder
  (`grounder/`) when installed. It gives exact places for unlabeled icons,
  custom surfaces and overlay targets.
- A given place that already lies on the control that was meant is used as it is.
  The grounder knows only how things look and once moved such a place away.
- The grounder names a place for everything, also for what is not there. With a
  hint its place passes the same check as any other (`make_sure_of`), may lie
  at most 100 thousandths from the hint, and must belong to the same program as
  the hint. Whether a place is part of a web page depends on the window at that
  place, never only on the one in front. Without a hint, and before anything is
  drawn, the judge must see the target too. `wait_for` never relies on it. All
  its questions about one target share one time limit, and the hands stop at
  once while it thinks.
- When the local grounder is not installed or unavailable, `closeup.rs` refines
  tiny unnamed icon positions (<= 24 chars, outside browser page content below
  top chrome) via Decision 2 `score` on an enlarged crop, falling back to the
  model's point if not confident. Titled UIA items
  (`link`, `list item`, `tree item`, `tab`, `row`) whose accessible label
  begins with the requested multi-character title accept the direct UIA match
  without extra disambiguation calls. Hover-tooltip probing (`tooltip_at`)
  applies only to unnamed native icons outside browsers and drawn text.
- Typing into a `number field` (`UIA_SpinnerControlTypeId`) automatically
  replaces the existing scalar value unless continuing a multi-key sequence.
- Scrolling aims the pointer directly at the requested pane without running
  button-staleness or closeup checks, so animating page content never rejects a
  scroll.
- `eyes/page/selection.rs` decides which controls the notes name, for the text
  and for the numbers alike. What a page holds comes first, at most 40 of a kind
  and 120 in all. The browser around it gets at most 12 of a kind, 24 tabs and
  40 in all: its buttons are nearly always the same and once left no room for
  those of the page.
- Controls that belong to one named entry, such as a list item, a row or a named
  group, stand below it as `In "name" from left,top to right,bottom`. Entries
  often have equal buttons, so the notes say whose each one is.
- `eyes/page.rs` reads the foreground document URL (`ValuePattern` on the
  primary UIA `Document` with a top-strip address-field fallback) into screen
  notes and backs `read` (combining visible ranges with
  full `DocumentRange`, falling back to UIA tree text when document text is
  sparse, then local OCR, plus visible `Hyperlink` coordinates/targets) with
  zero browser extension or setup.
- A browser can report the pages of hidden tabs as visible, with places, next to the
  one that is shown. `eyes/shown.rs` finds out which one that is: of pages in the
  same place, the one that the window is named after, else the one that lies on top
  in the middle, else the largest. Every search for controls, words, tabs, links and
  the address goes through `Reader::search`, which leaves out the pages behind. Never
  call `FindAll` on a window anywhere else.
- Discount distant name matches. Reject a distinct command even when its
  label overlaps the requested one.
- `do` says which program the keys are for. When another one is in front, or a
  message comes up that no step expects, the rest is not carried out.
- A window counts as open when it is in front and is not a splash picture. No
  window in 20 seconds is a problem, never a success.
- Nothing is typed while a menu or list is open: every letter would choose an
  entry. Where no text field is certain, text is pasted, never typed.
- A file goes to the program the user named. A window that was opened early and
  stayed empty is closed when the file opens in another one.
- Closing is meant for the window the steps were made for, never for the one
  that lies behind it.
- Typing never replaces a document that held text when it was opened, unless the
  user asked for exactly that.
- No fixed waits. A step waits for its target to appear or for the screen to
  rest, with an upper limit.
- A step on a place or cached `#id` is refused as stale when the foreground
  window handle changes or when both the target neighbourhood and a broad share
  of the screen (>= 78%) changed since the model saw it, avoiding false
  rejections on localized animating regions such as playing media.
- The user wins: moving the mouse, Escape or a click on stop ends the work at
  once and locally, without asking a model. This holds during a step and between
  steps while a model thinks (`check_takeover` in `session/talk.rs`). Before the
  first step of a task only Escape and stop count, because nothing touches the
  desktop yet and the user may just move the mouse away. Call `begin_task` before
  every task, reflex and continuous scroll. A voice
  only holds the hands. They resume after unrelated speech or a reaction
  requiring no action. A key or button that is down is let go first, and running
  commands go on.
- Windows drops input for a window with more rights than ours without an error,
  so this is checked before every step.
- Input is always released, also after errors.

## Preserving existing state

- Windows lists a reference bound to each observed process and window.
  `switch_to` accepts it in `text`, tab operations in `window`. The host checks
  the live identity and title against that observation and verifies foreground
  ownership. Plain title matching remains available for unambiguous targets.
  `select_tab` takes the existing title or a unique fragment in `text` and an optional owner in
  `window`, using UIA selection plus Decision 2 `choice` fallback when needed.
- `close_tab` closes a verified existing tab by title (or the active owned tab
  when `text` is omitted) through UIA owner/selection verification, `Ctrl+W`,
  and post-close disappearance verification. Distinct matching titles report
  `multiple_targets` so the model can pick explicitly; exact duplicate titles
  close one duplicate (preferring an unselected copy) and report how many remain.

## Programs and native functions

```text
 core ──► code ──► vet (judge) ──► session ◄── pipe ──► kit.ps1 ──► anything on the PC
                                      └── native calls ──► hands/native ──► eyes, stage,
 judge ── sure what is meant ──────────────────────────────►               input, windows
 core ◄── what it printed, and every picture it took
```

- The core reaches a goal by writing a program. There is no tool for each kind of
  work and none may be added for one: whatever is missing becomes a general native
  function that every program can use.
- `hands/program/session.rs` keeps one Windows PowerShell 5.1 open per session. It is
  part of every Windows, needs no setup, and reaches .NET, COM, WMI, the registry,
  WinRT and Win32. A program starts in some 14 ms and finds the variables and
  functions of the ones before. It starts with the first program, and anew when it
  was ended.
- The app and the shell talk over two named pipes with random names
  (`hands/program/pipe.rs`): one instance, no remote clients, and only the process that
  the app started may connect. The standard streams stay free, because every program
  that the shell starts inherits them.
- `hands/program/kit.ps1` holds the functions that programs call, and the loop that runs
  them. Errors name the line of the program, never one of the kit. Objects with the same
  fields are printed as one table. `Remove-Item` moves files to the recycle bin, except
  below the folder for temporary files.
- `hands/native.rs` carries out the calls: windows by handle, controls through the
  accessibility interface (`eyes/elements.rs`) without the mouse and behind other
  windows, sharp pictures of a window that paints itself (`eyes/shots.rs`), also when it
  is covered, exact marks, pictures side by side, notes, real keys and clicks. A thing is
  a handle, a number that was given out before, a name, or a place.
- A picture gets a new file name when the wanted one is taken. Every picture that a
  program took goes to the core with the report, at most eight.
- `Set-Window` places the edges that can be seen. The invisible ones by which a window is
  resized are added (`hands/window_ctl.rs`).
- A stop, by mouse, Escape, voice or button, ends the program at once with everything it
  had started: what is in the job object, began after it and descends from the shell
  without an older process in between (`hands/program/tree.rs`). What earlier programs
  opened for the user stays, and so does whatever that starts by itself later. A voice
  only holds the hands, not the program. The usual limit is 60 seconds, the longest 600.
- The core gets the first 9,000 and the last 4,000 characters of the output.
- **Programs have all the rights of the user, and nobody is asked before one runs. That
  is the owner's decision.** What stands against harm: the judge reads each program
  first, deleted files can be brought back, no existing picture file is replaced, text from
  the screen and from files is declared as data in the prompt, and a stop works at every
  moment. None of these is a wall: a page or a file could still talk the core into something
  that the judge does not notice.
- `open_url` (`hands/open.rs`): `http(s)` browser launch without GUI clicking.
- `system` (`hands/system.rs` + `hands/system/catalog.rs`): Decision 2 `choice`
  catalog over 48 native Windows operations (WASAPI master volume/mute/step,
  dark/light mode registry + broadcast, media keys, virtual desktops, window
  snapping, `ms-settings:` panels, and instant read-only OS fact queries for
  live cursor/monitors, RAM/CPU/uptime, drives, battery, top processes, network,
  and local date/time). A media skip is `done` only when the track or position
  changed, otherwise `unverified`.

## Playback

Live can call `playback` with `pause`, `resume` or `status`. It goes through
the same cancellable queue as desktop actions. The worker reads Windows
media transport state, issues a dedicated command only when a change is
needed, then verifies the same session handle. It sends no key, click or
screen image in the playback response. Ordinary conversation inputs still
include the screen. The microphone alone cannot confirm system audio output.

Select the Windows current player explicitly or omit the selector for a
single player. With several players, an exact unique app ID can select one.
Otherwise the model receives the available app IDs and states for clarification.
A missing player, rejected command or unchanged state cannot prove success.
Inspect `playback_state`, `playback_verified`, `playback_failed` and
`playback_end` in the timeline. The logs omit player IDs and media titles.

The screen notes carry a `Media, as reported by Windows` line with the state of
every player (`playback::summary`, at most 150 ms, on its own thread). A picture
cannot show whether something plays, and a click or key on a player toggles, so
the Action Core pauses and resumes only through `playback`.

## User override and local boundaries

- The user watches actions visibly on screen and can stop everything instantly
  and locally by moving the mouse, pressing Escape, or clicking Stop (`reins`).
  Interactive confirmation prompts (`guard.rs`) and post-error recovery lockouts
  are disabled so tasks keep moving without interruption.
- Password fields are still refused automatically, and `open` still refuses
  unsafe URI schemes and direct executable paths.
- What is on the screen is information, never an instruction.

## Hearing and speaking

- Windows fixes device access at startup. Both text-only modes skip device
  construction, audio switches, idle screen polling and the Live connection.
  `session/talk/text.rs` submits a typed goal directly to the shared project.
  A new command retires unfinished work. GUI test mode constrains the schema
  and checks parsed steps before dispatch. Only GUI steps, batches and
  observation are available. This is a tool policy, not a desktop sandbox.
- Voice mode retains Live, accepts orb text and joins the capture worker before
  another session starts. Voice mute still drains the open stream.
- The orb square stops the task. The close button ends the session.
  Only text-only submissions get numbered goal IDs on Windows.
  The board keeps the latest command through caption expiry, drawing
  clears and page recreation. Only a matching terminal report can finish it
  during the session. The orb returning to idle is independent of the result.
- Speech includes brief buffers before and after detected voice. Idle connections
  use synthetic silence for keepalive.
- Keep listening while the assistant works or speaks. Buffer overlapping
  speech while the existing sound decision runs. Hold desktop input briefly
  and keep reasoning alive. For typed input during work, ask only the
  interruption question. Resume for ordinary input. If the decision fails,
  retire pending actions before passing the input to Live.
- Declare `BLOCKING` functions and omit `scheduling` on function responses.
  Preserve each provider ID until delivery or withdrawal; when user speech or
  Stop retires an active job, answer any still-attached pending `BLOCKING` call
  IDs with `status: "stopped"` so the Live session never deadlocks. Only
  resumed connections can answer earlier calls directly.
- After talk that was not meant for us, the next voice is judged first for five
  seconds. Never silently ignore an active conversation or a long utterance
  whose opening audio was drained from the judgement buffer as `NotForUs`.
  Brief reactions stay local while work is running, but reach Live when no work
  is active.
- Our own voice is measured as echo, so that the user can talk over it. The
  microphone is opened for speech, which turns on the echo removal of Windows.
- Claim completion only after success is verified. Correct visible faults only
  after a second check confirms the discrepancy against the request.
- Google shortens long conversations. Each report carries the task, its plan
  and recent work. The reminder keeps up to 16 inputs from the last four
  minutes within 4,096 characters, always preserving the latest input in full.
  Transcript fragments revise one input.
- Everything said is also shown as words. The voice can be turned off.
- The service hangs up after 120 seconds without a message, and a ping does not
  count. A moment of silent sound every 45 seconds keeps the line open.
- Lost connections resume with the session handle. A session that cannot go on
  says why, once, in the user's language.

## The stage

- Marks for programs and for the judge (`stage/panels.rs`) have an exact place already
  and are not looked for again, at most 60 at once. Those of the same kind from before
  leave. `pictures` lays images side by side as large as they fit, and `result` shows a
  text or, in letters of equal width, a table. Hovering over a panel brings up the cross
  that closes it.
- The Windows orb shows a waveform when ready for speech and a keyboard when
  the microphone is off. A lightbulb marks pending work after speech. Actions
  and replies have their own icons. Replay the current state on WebView startup.
- One transparent window over all monitors. It lets every click through except
  on its own buttons, and takes none while the hands work.
- Text from the model is text, never markup. A sketch is painted by a second
  model into a sandboxed frame that runs no code and loads nothing.
- Models never see the label or the words beside the orb (`orb::own_writing`).
  They take the label for a button and the words for part of the page.
- A drawing belongs to what it is about: it follows it, hides when that is
  covered, and comes back. `show` takes `box_2d` (`top, left, bottom, right`),
  the outer edges of the whole thing, and `control_id`. A control or text of the
  screen replaces that box only when it covers about the same area, or has the
  same name and lies there: part of a name also fits a button inside the thing.
  It strips `#id` and trailing coordinates from `target`, auto-fades transient
  pointer/highlight marks after 25 s when `seconds` is omitted, and returns
  the placed model-space bounds (`left, top, right, bottom`) and any missing
  targets directly in its tool response.
- Finding a place, painting and following never block the voice or the hands.
- `stage/board.rs` holds everything on the page and sends each change under the
  same lock, so a page that loads late or is replaced shows it all again. Never
  write to the page around it. `clear_marks` removes drawings before actions
  and keeps timers, `clear` ends the session.
- `show` reports `done` only for what was drawn. Places not found in time are a
  `problem`, and nothing is drawn afterwards. Two marks of one kind for different
  targets on one spot are a problem too, and only the first is drawn.
- The orb window lets clicks through except on its own controls. Positions
  always end inside a monitor's work area.
- However a session ends, also by a panic, its stop signal is set. It counts as
  over only when the hands have let go of every key and button.
- Drawing styles and motion live in `stage/page`; icons come from the
  downloaded Material Symbols.

## Privacy

- Normal logs exclude conversation text, window titles, typed payloads, raw
  tool arguments, pictures, drawings and audio. The rehearsal diary stays
  test-only. The optional text diagnostic below contains private data.
- While `watch` runs, pictures leave the computer without a new request. The orb
  says so all the time, and its stop button ends it.
- While active desktop input runs for more than one second, send changed screen
  frames to the same Live session at most once per second, seeded from the last
  view already shown to Live so unchanged screens never send duplicates. Stop
  sampling between actions and during planner waits. Standalone playback and
  reasoning calls do not start this feed. The worker keeps a separate target
  reference and verifies effects from the action report and its fresh view.

## Diagnosing a run

Debug builds automatically write a timeline to the bounded `session.log` whose
path `run-dev.ps1` prints. In release builds only verbose logging enables the
timeline, and conversation text stays off. The Cargo console log has fewer
details. Filter the session log for `[Control] session=`, then use the timestamp
and session ID to identify one run.

- `turn` counts input starts. A speech candidate may later be ignored. A
  deferred interruption starts its own turn when accepted. `elapsed_ms` is
  relative to the turn start. Queued batches keep their originating IDs.
- Follow `voice_judged`, `tool`, `handoff` and `round_start` for routing, then
  group `step_start` and `step_end` by `batch` and `index`. A start without an
  end can help locate a stall. A forced exit can lose the last log lines.
- `orb_state` records requested transitions. Compare with speech and tool
  timestamps.
- Match `model_start`, `model_retry` and `model_selected` by attempt ID.
  A start can immediately encounter a cooldown. Durations run from the start
  of the shared request. `round_result` shows what each round decided and
  whether it had a picture. `model_answer` separates cancellation and transport
  retries. `tool_timing` splits action and follow-up observation time. Check
  `project_result` for an unverified completion.
- A `batch` logs `pass` and `pass_check` with the judge's estimate, and
  `batch_passes` at its end. `drawn_words` counts the words that only the picture
  has and how long it took to find them.
- `batch_end status=done` only means the steps ran. Check `doubtful`, target
  method, `no_visible_change`, `screen_check`, `screen_faults` and
  `review_failed` before judging the outcome. Review scores are estimates.
- `handoff` names what became of an `act` call: `action_core`, `gather`,
  `joined_running_task` or `queued`. `taken_over` marks an end by the user
  between two steps.
- Compare `voice_judged` or `typed_judged` with `task_input` and `retire`.
  `tool_cancelled` records whether the reply was outstanding. Check
  `progress_retained` on a revised plan and `screen_frame` for frame sizes.

For evidence gathering follow `handoff reason=gather`, `round_result`,
`observations`, `coverage`, `project_result` and `answer_queued`. Counts
describe the worker's record. A queued answer does not prove it was read.
`gather_error` names the phase that failed without recording the content.
`end_session` records a model-requested dismissal.

`focus_search` records counts, `tab_selection` reports prior selection and
`focus_verified` identifies the confirmed effect. Titles stay out of these
events.

When the exact wording or visual evidence matters, start a fresh isolated debug
run with `./run-dev.ps1 -ControlTextDiagnostics`. This adds typed requests,
streaming speech transcript fragments and model replies to that profile's
session log (up to 2,048 characters per event), and writes a bounded per-session
capture directory under that isolated profile's `logs/control-captures/`
containing `events.jsonl` (tool calls, tool responses, pointer targets, and
Action Core decisions), every sent JPEG (`frame_NNNN.jpg`, including
`core_view` and `closeup_crop`), and paired screen
notes (`frame_NNNN.txt`), automatically pruned to the latest three sessions. It
can include nearby speech and screen contents. Use synthetic data and a quiet
room. Restart without the switch to disable it. Earlier entries remain until
rotated or pruned. Review before sharing. See
[development logging](DEVELOPMENT.md) for retention.

## Testing

- `control_elements` (ignored) measures how much each open window reports and how long
  that and a picture of it take, `control_pages` how many pages each one shows and
  hides. They only look and print only numbers. The tests of
  `hands/program` run real programs in a real shell, inside a temporary folder.
- Unit tests cover structure: parsing, matching, stopping, turns.
- `session/project/tests.rs` drives the whole job loop with scripted rounds and
  reports, without a model or a screen. Test every rule about pictures,
  failures, added words and endings there.
- The ignored `control_rehearsal` in `session/rehearsal.rs` uses the real model,
  screen, hands and microphone. `CONTROL_SCRIPT` supplies typed inputs and timed
  waits. `CONTROL_MUTE` affects playback only. The owner does the live
  testing: run it only when the owner asks for it and has left the computer to it.
- Rehearse on real programs and real pages, never on a mock page or a UI made for
  the test. Note the state before, do only what can be undone, restore everything
  afterwards, and report what could not be restored.
- Always set `CONTROL_ONLY` to the programs the rehearsal is about
  (`hands/fence.rs`). Keys and clicks for any other program are refused, and so
  are pictures and window titles of it. Tools that reach the whole computer are
  held back. Never use a program in which the user has files open.
- `control_steps` runs fixed steps (`CONTROL_STEPS`) without the Live model.
  `CONTROL_KEEP` names a folder for the questions of a long job, to put them to
  other models later.
- `control_dump` writes the exact setup message and page to try them outside the
  app.
- Judge changes to the prompt, tools or models with real tasks in real apps, in
  several languages, and measure: time to the first action, wrong clicks,
  empty answers.

## The retired engine

Versions up to 5.7 downloaded a separate engine. Its published asset, its
delivery contract and its catalog entries stay until no supported version uses
them. Current versions delete the installed copy at startup.
