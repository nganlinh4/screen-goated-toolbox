# Preset day

Runs the built-in presets on hard, realistic inputs with the real models, through
the app's own step chain. A benchmark day compares models; a preset day judges
what a user gets from each preset: its prompt, its steps and our code around them.

```powershell
$evidence = "$env:LOCALAPPDATA/SGT-Development/cache/evidence"
$day = "$evidence/preset-day-2026-01-31"
py -3 scripts/preset_day.py prepare $day
py -3 scripts/preset_day.py run     $day
py -3 scripts/preset_day.py report  $day --against "$evidence/preset-day-2026-01-24"
```

It uses the keys in `.env` and takes about a minute per run. Nothing touches the
clipboard, the speakers, the history or the screen.

1. **`prepare`** renders `pages/*.html`, draws the QR codes and reads the made-up
   sentences of `cases.json` aloud over a little noise.
2. **`run`** sends every case, or those named with `--only`. A result replaces the
   earlier one of the same case.
   `--replace MODEL=OTHER` asks another model first.
3. **`report`** checks what a script can check: the language, facts and
   placeholders that must stay, words around the answer, tables, links, pages that
   open without errors. Then read `report.html` and judge each case by its list.
   Put one line per case in `verdicts.json` and run `report` again to show them.

Free limits are small, so a run asks backup models too, as happens to users. When
an answer is bad, run the case again on another model: if both fail, our prompt or
code is wrong; if one does, it is a question for a benchmark day.

## Cases

- Each preset with a model has one or two cases in `cases.json`. Write inputs that
  go wrong in real life: a question inside the text, a wrong total, two columns,
  slang, placeholders. Everything in them is made up.
- `rules` belong to a step by its number. Alternatives in `keeps` are separated
  with `|`. `look_for` is what a judge checks.
- `images/street-market.jpg` is [Street vendors in Carbon Market](https://commons.wikimedia.org/wiki/File:Street_vendors_in_Carbon_Market.jpg)
  (CC0), in the 1280 px size of Wikimedia Commons.

`src/preset_day/wiring_tests.rs` checks the steps of every preset with made-up
answers on each test run.
