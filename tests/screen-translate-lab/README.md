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
| `hard-cases/` | Full-screen scenes with exact answer keys, a maker of random screens, and the reader score |
| `icon-filter/` | Practice screens and training of the classifier that removes icons |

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
ground-truth/case-*.json       reviewed reference for the real pictures
ground-truth/hard/             answer keys, checksums and scores of the hard screens
ground-truth/hard/random/      the last random screens with their keys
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

`hard-cases/` measures the reader alone, without translation or provider calls. The set
is small on purpose: each screen must show mistakes that no other screen shows.

| Kind | Screens |
| --- | --- |
| Crowded screens | overlapping windows, a vertical newspaper, a 14-language dashboard, a game, a manga reader, a map, a shopping page, a live stream, a real price-comparison page, menus and toolbars full of icons |
| Extreme screens | a tilted photo with glare, a slow remote desktop, 40 languages in 60 fonts, handwriting with pixel and drawn letters, 7 to 330 pixel text at every angle and on curves, and a screen with almost no text |
| Real pictures | eight comics, signs, covers and photos (cases 03 to 14) |
| Random screens | made by `explore.py`, kept because they showed something new |
| Line limit | more lines than one capture may return; not part of the totals |

```
python tests/screen-translate-lab/hard-cases/build.py
python tests/screen-translate-lab/hard-cases/score.py --repeat 2 --save my-change
python tests/screen-translate-lab/hard-cases/score.py --worker path\to\worker.exe online-game
python tests/screen-translate-lab/hard-cases/value.py my-change
python tests/screen-translate-lab/hard-cases/explore.py --count 12
```

`build.py` renders the scenes and records the box of every visible character, so keys
come from the page and never from a reader. Hidden, cut-off and emoji characters are
ignored areas. Look at a new key drawn over its image before the first score, then
leave the key alone; `frozen.sha256` lists the reviewed images and keys. Rebuilding
needs a network connection for fonts and photos and can change pixels, so compare
workers only on the same frozen images.

`score.py` uses the newest installed worker, models and ONNX Runtime unless `--worker`,
`--models` or `--runtime` names another. It reports
characters missed, read wrongly and invented, in total, per script, and per label: every
line can carry `data-hard` labels that name what makes it hard, such as `curved` or `faint`.
Letters of a script without a reader do not count as mistakes, but guesses at them are
reported. Only one worker
may be loaded at a time, because two can reset the graphics driver; the script refuses
to start a second. To compare speed, run two workers in turn, several times: other work
on the PC moves the timings more than most changes do.

To score the processor engine, pass the `bin/x64` folder of the OpenVINO component as
`--runtime`. It answers the same every time, so `--repeat 1` is enough to compare text.

`value.py` ranks the screens by the mistakes that only they show. Use it before adding a
screen, and to find one that can go. Move a retired picture to `archived-runs/`.

`explore.py` draws screens that nobody designed: random words of 40 languages, rare
letters, fonts, sizes, colors, angles, and damage from a camera, a video or a slow line.
Its seeds change every day. When a screen shows a mistake that is new, `--keep SEED` lists
it in `random-seeds.json`, and `build.py` makes it a permanent case. Text that no person
could read after the damage is not drawn, or is ignored.

The scenes are cases 16 and up, so a full preview run includes them and spends provider
requests on them. Name the cases to leave them out.

## Icon filter

The reader removes icons with a small classifier, `native/screen_translate_worker/icons.onnx`;
the README there says what it decides. To train it again, from `icon-filter/`:

```
python prepare.py                 # icon packs with pinned hashes, and the fonts of this PC
python sheets.py learn 0 600      # menus, toolbars, tabs, keys and lists
python scenes.py learn 5000 600   # tables, bubbles, photos, buttons, badges, covered text
python scenes.py learn 20000 360  # charts of single characters
python collect.py learn kept      # the boxes the installed reader finds on new screens
python patches.py learn           # the two small views of every compact box
python learn.py 8                 # needs PyTorch and a graphics card for about three minutes
python export.py icons.onnx       # checks that the exported file answers the same
```

Render and cut `kept` the same way with smaller counts. Its icon families and fonts are
never learned from, and `learn.py` reports on them: icons caught, and text lost. A lost
character is worse than a surviving icon. Rendering needs `playwright`, and the list of
fonts `fontTools`. Everything is written to `icon-filter` under the artifact root, about
3 GB, and can be deleted afterwards. Then score the hard screens with the new file.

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
