# Screen Translate Lab

Manual acceptance tooling for the screen translate pipeline. It shows every case
side by side in the browser: source, raw detector output, locator boxes at
adjustable thresholds, and a production preview rendered by the real application.

The tooling lives here. Case inputs and run artifacts stay outside the
repository so real-run artifacts are never tracked.

## Run

```
python tests/screen-translate-lab/viewer-server.py
```

The server listens on `http://127.0.0.1:8765/viewer.html` and opens a browser.

After building with `.\run-dev.ps1 -UseStagingDelivery`, validate that staged
component in an isolated runtime state with:

```
python tests/screen-translate-lab/viewer-server.py --staging
```

Staging mode refuses to start without the staged delivery contract. It never
shares installed component state with the ordinary development host.

## Layout

Tracked here:

| File | Purpose |
| --- | --- |
| `viewer.html` | Case grid, threshold controls, comments, preview triggers |
| `viewer-server.py` | Static host plus the `/api/*` endpoints the viewer calls |
| `lab_paths.py` | Resolves the artifact root shared by every script |
| `locator-lab.py` | Runs the detector locator and recognizer at chosen thresholds |
| `production-preview.py` | Drives the built application through its lab queue |
| `run-production-previews.py` | Runs the production preview for every case and summarizes it |
| `hard-cases/` | Ten full-screen scenes with exact answer keys, and the reader score |

Artifacts, under `%LOCALAPPDATA%\SGT-Development\manual-tests\screen-translate`
unless `SGT_SCREEN_TRANSLATE_LAB_ROOT` overrides it:

```
inputs/case-NN/
  source.jpg                   selection the case replays
  detector-raw.{json,jpg}      worker output and its overlay
  detector-raw-numbered.jpg    overlay with region ids
  detector-run.json            run record for the case
  locator-probability.npz      cached locator probability map
  comments.json                review notes written from the viewer
  production-preview/          rendered previews
ground-truth/case-*.json       reviewed reference for the original cases
ground-truth/hard/             answer keys, checksums and scores of the hard screens
viewer-data.js                 written by the retired detector runner
archived-runs/, *-result.json  historical sweeps
```

## Full run

Add a case by dropping `source.jpg` into a new `inputs/case-NN`, then:

```
python tests/screen-translate-lab/run-production-previews.py
```

This translates every case end to end. The `detector-raw*` files and
`viewer-data.js` came from the retired request/response detector runner; existing
ones stay viewable, and the streaming worker has no raw-output runner. Pass case names to run a subset, which
merges into the existing summary instead of replacing it, and pace the calls when
a provider is rate limited:

```
python tests/screen-translate-lab/run-production-previews.py case-10 case-15 --attempts 3 --pace 90
```

Translation runs against live providers, so free-tier request and daily token
limits are the usual cause of a failed case. The summary records the provider
error verbatim for each one.

## Hard screens

`hard-cases/` measures the reader alone, without translation or provider calls. Each
scene is a crowded full screen: overlapping windows, a vertical newspaper, a
14-language dashboard, a game, a manga reader, a map, a shopping page, a live stream,
a 4K trading wall and one real price-comparison page.

```
python tests/screen-translate-lab/hard-cases/build.py
python tests/screen-translate-lab/hard-cases/score.py --repeat 2 --save my-change
python tests/screen-translate-lab/hard-cases/score.py --worker path\to\worker.exe online-game
```

`build.py` renders the scenes and records the box of every visible character, so keys
come from the page and never from a reader. Hidden, cut-off and emoji characters are
ignored areas. Look at a new key drawn over its image before the first score, then
leave the key alone; `frozen.sha256` lists the reviewed images and keys. Rebuilding
needs a network connection for fonts and photos and can change pixels, so compare
workers only on the same frozen images.

`score.py` uses the newest installed worker, models and ONNX Runtime unless `--worker`,
`--models` or `--runtime` names another. It reports
characters missed, read wrongly and invented, in total and per script. Only one worker
may be loaded at a time, because two can reset the graphics driver; the script refuses
to start a second. To compare speed, run two workers in turn, several times: other work
on the PC moves the timings more than most changes do.

The scenes are cases 16 to 25, so a full preview run includes them and spends provider
requests on them. Name the cases to leave them out.

## Production preview

`production-preview.py` launches the debug build from the managed dev cache with
`--screen-translate-lab-queue`, writes `request.json`, and waits for the run
evidence. It therefore needs a debug build present at
`%LOCALAPPDATA%\SGT-Development\cache\cargo\dev\debug\screen-goated-toolbox.exe`,
an interactive desktop session, and `SGT_SCREEN_TRANSLATE_AUTO_EVIDENCE=1` for
evidence capture. It is a manual acceptance tool, not a CI gate.

The queue has one pending `request.json` slot. Producers publish a complete
request by replacing that file; concurrent writers can overwrite a request
before the host claims it. Once claimed, a later publication is retained
independently of the earlier request.
Unreadable claims are retried without blocking other requests. The host retains
at most 32 unreadable claims; a newer valid request supersedes older unreadable
claims, and cleanup of locked claims is retried within a separate 32-item limit.

For a bounded translation-only comparison, the ignored Rust test
`replay_structured_translation_modes` replays semicolon-separated saved `run.json`
paths from `SGT_TRANSLATION_REPLAY_INPUTS`, using existing Groq credentials and
the production transport/parser. Set `SGT_TRANSLATION_REPLAY_OUTPUT` to a fresh
external directory. Optional `SGT_TRANSLATION_REPLAY_MODES` selects `strict`,
`json`, `prompt`, or `compact`; `SGT_TRANSLATION_REPLAY_REPEATS` defaults to two,
and `SGT_TRANSLATION_REPLAY_PACE_SECONDS` defaults to 60. Reports separate first
validated output, full completion, item coverage, envelope validity, and failures.
