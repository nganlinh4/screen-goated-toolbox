# Feature Check

Pre-release verification across SGT's shipped features in one command. Each
feature runs three tiers:

- **normal** — core end-to-end contract and happy path.
- **hard** — stress geometry, clock/audio boundaries, concurrency, and security limits.
- **failure** — missing keys, rate limits, device loss, bad archives, and hostile inputs.

Covers Screen Translate, Live Translate, Screen Recorder, Speech & Read Aloud,
Downloads/Delivery/Updates, Mini Apps (Translation Gummy, Prompt DJ, TTS
Playground, Image to 3D, Image to SVG), and Presets & Result Windows.
Computer Control stays out because the owner runs live tests for it directly.

## Run

```powershell
py -3 scripts/feature_check.py target/feature-check/2026-MM-DD
```

Useful options:

- `--only screen-translate speech` — run selected features only.
- `--tier failure` — run only one tier (`normal`, `hard`, or `failure`).
- `--live` — also run optional live-network release probes declared in `checks.json`.
- `--against target/feature-check/<earlier>` — show status and timing deltas on `report.html`.
- `--binary path/to/test.exe` — reuse an already-built `screen-goated-toolbox` test executable.

Every Rust filter must execute at least one passing test: a filter matching zero
tests fails the case so renamed or deleted tests never turn silently green.
