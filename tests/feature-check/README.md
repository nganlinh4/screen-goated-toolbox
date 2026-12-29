# Feature Check

Pre-release verification across SGT's seven shipped features in one command.
Computer Control stays out because the owner runs live tests for it directly.

## Modes

- **Quick mode (default)** — fast offline unit and contract gate across the
  host `screen-goated-toolbox` test binary, the `sgt-recorder-worker` test
  binary, and the Node DOM/KaTeX security suite. It does **not** talk to live
  hardware or external providers; it groups the existing unit tests per feature
  into three tiers:
  - **normal** — core unit/contract happy path.
  - **hard** — stress geometry, clock/audio boundaries, concurrency, and security limits.
  - **failure** — missing keys, rate limits, device loss, bad archives, and hostile inputs.
- **Live mode (`--live`)** — runs SGT's existing `#[ignore]` hardware, GPU,
  Media Foundation, audio, delivery, and real-model tests with their inputs
  prepared automatically (`SGT_PUBLIC_SPEECH_WAV`, `SGT_LIVE_AUDIO_OUTPUT`,
  `SGT_FFMPEG_PATH`, `PRESET_DAY_PLAN`). Live preset smoke validates every
  answer against the `preset_day_report` case rules and fails on empty answers.
  Any live check whose prerequisite is unavailable (missing API key, missing
  FFmpeg, non-interactive desktop, unset fixture env) is reported explicitly as
  **SKIPPED**, never as passed.
  - Current `--live` scope boundary: it exercises native screen-region capture,
    microphone capture + Gemini Live transcription, DX12 GPU parity, Media
    Foundation H.264/AAC encoding, Windows loopback capture, FFmpeg
    compatibility capture, native speaker tone playback, live GitHub catalog
    verification, and real-model preset smoke. It does **not** yet translate a
    live captured screen end-to-end, run live speech-to-translation end-to-end,
    or synthesize and read a spoken Read-Aloud sentence aloud end-to-end.

Covers Screen Translate, Live Translate, Screen Recorder (host + worker),
Speech & Read Aloud, Downloads/Delivery/Updates, Mini Apps (Translation Gummy,
Prompt DJ, TTS Playground, Image to 3D, Image to SVG), and Presets & Result
Windows.

## Run

```powershell
# Quick offline unit/contract gate (host + recorder worker + JS)
$evidence = "$env:LOCALAPPDATA/SGT-Development/cache/evidence"
py -3 scripts/feature_check.py "$evidence/feature-check-2026-MM-DD"

# Quick gate + real hardware/GPU/audio/provider acceptance tests
py -3 scripts/feature_check.py "$evidence/feature-check-2026-MM-DD-live" --live
```

Useful options:

- `--only screen-translate recorder` — run selected features only.
- `--tier failure` — run only one quick tier (`normal`, `hard`, or `failure`).
- `--live` — also run real `#[ignore]` hardware, GPU, audio, delivery, and provider tests sequentially.
- `--against "$evidence/feature-check-<earlier>"` — show status changes (`FAIL -> PASS`, `PASS -> FAIL`, `SKIPPED -> PASS`, `NEW`) and timing deltas on `report.html` and stdout.
- `--binary path/to/host-test.exe` / `--worker-binary path/to/worker-test.exe` — reuse prebuilt test executables.

Every Rust filter must execute at least one passing test: a filter matching zero
tests fails the case so renamed or deleted tests never turn silently green.
