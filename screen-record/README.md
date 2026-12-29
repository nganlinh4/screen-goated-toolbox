# SGT Screen Recorder Frontend

React/Vite editor embedded by the Windows Rust application through WebView2/Wry. This directory owns recorder UI, preview rendering, timeline editing, and frontend-side export state. Native capture/export lives under `src/overlay/screen_record/`.

This is not a standalone Tauri application and has no separate release channel.

## Before recording

Use **Add Hotkey** to assign a shortcut. Press the shortcut once to start
recording and again to stop. A window capture asks which window to record
when the shortcut is pressed.

**Pre-recording settings** groups the display or window, frame rate, cursor,
device audio, microphone and webcam. Changes are remembered automatically.

- **Record webcam** controls capture for the next recording. The initial setting is on.
- Edit overlay visibility, position, mirror, zoom sizing, rounding and shadow
  in the editor's **Camera** tab after recording a webcam track. Hiding the
  overlay keeps that track. Explicit edits also update the remembered style
  for new clips without changing the capture switch.
- An app-only audio selection expires on relaunch. Device audio stays muted
  until you choose a source or turn it on again.

## Development

```powershell
cd screen-record
npm ci
npm run dev
```

Production asset build:

```powershell
npm run build
```

The `tsc` build lane is native TypeScript 7. `typescript-eslint` still consumes
the legacy compiler API, so the canonical `typescript` dependency is the
official TypeScript 6 compatibility package while `@typescript/native` owns the
`tsc` executable. Do not collapse the two dependencies until the linter supports
the TypeScript 7 API.

Root `run-dev.ps1` builds and copies `dist/` into `src/overlay/screen_record/dist/` before running Rust.

For cursor source adjustments in an independently debug-compiled worker,
explicitly set `SGT_RECORDER_DEV_ASSET_ROOT` to the absolute repository root.
The supported staged-host flow uses a release-profile worker, which ignores this
setting and never reads or writes cursor assets from a source checkout. The
setting does not select a recorder interface package.

## Validation

Fast default validation runs the complete Vitest suite once and produces the
frontend assets:

```powershell
npm run lint
npm test
npm run build
```

`test:unit` and `test:components` are focused alternatives to `npm test`; do
not run them again after the complete suite. Add only the affected boundary
gate while iterating:

```powershell
# Browser interaction or editor workflow changes
npm run test:e2e

# Rust host, WebView2, IPC, packaged routes, or font changes
npm run test:wry

# Timeline, renderer, history, media import, or large-project hot paths
npm run test:perf
```

For changes to recorder worker Rust files, check their formatting from the
repository root with `./scripts/check-recorder-worker-format.ps1`. Host Rust
files shared with the worker are covered by the root `cargo fmt` check.

The Wry command launches an isolated test instance and exercises the real
WebView2 shell through Playwright. It supersedes the old page-presence smoke
test, which force-terminated every running SGT process. Run all affected gates
before packaging the recorder; routine UI changes do not require unrelated
Wry or performance suites.

## Architecture map

- `src/App.tsx` — editor composition and top-level state wiring.
- `src/hooks/useProjectEditorState.ts` — canonical active-project identity and editor state refs.
- `src/App.css` — global tokens and shared visual primitives.
- `src/components/VideoPreview.tsx` — preview surface and playback controls.
- `src/components/timeline/` — trim, camera, speed, audio, text, subtitle, pointer, and narration tracks.
- `src/components/sidepanel/` — feature configuration panels.
- `src/components/dialogs/` — export, media result, and selection dialogs.
- `src/lib/renderer/` — preview renderer and cursor/background composition.
- `src/lib/videoRenderer.ts` — frontend export/render coordination.
- `src/config/shared-background-presets.json` — canonical built-in background data/order/default.
- `tests/` — unit, component, E2E, Wry, and performance coverage.
- `../src/overlay/screen_record/` — Rust host, capture, packaged assets, native export, and GPU shaders.

## Contracts

### Preview equals export

Preview and exported media must consume the same state and parameter model. Do not tune a separate export look. For changed backgrounds, cursors, camera math, text, subtitles, or effects, compare preview and export at the same timestamp.

### Packaged assets

A Vite dev page working does not prove the desktop app works. New static assets must also reach `src/overlay/screen_record/dist/` and the Rust packaged asset route where applicable.
Vite-generated direct-child JavaScript and CSS chunks under `assets/` are supported by the packaged route; other extensions and nested paths remain denied.

### UI code

- Add semantic kebab-case class names to JSX elements.
- Reuse shared surface/button/timeline primitives before adding one-off CSS.
- Keep pointer interactions on pointer events.
- Clip inner visual wrappers when handles must extend outside rounded tracks.

### Shared background catalog

Built-in data, `defaultId`, and `panelOrder` live in `src/config/shared-background-presets.json`. Preview families are implemented in `src/lib/renderer/builtInBackgrounds.ts`; Rust consumes the same catalog through `src/overlay/screen_record/native_export/background_presets.rs` and the GPU export path.

### Retention and ownership

The Windows **Settings → Storage** dialog owns the recorder project limit
(10–100, default 50), the recent background limit (4–24, default 12) and
**Include recorded projects in automatic cleanup** (off by default).
The recorder reads saved settings at startup and applies changes while open.
The Projects screen shows its count and offers direct delete actions.

Only records outside the newest group are candidates. Open and loading
projects, imports and changed records stay. Check the version, remaining count
and stored media in the deletion transaction. Projects with disk or IndexedDB
media stay unless the user enables the recorded-project option. A blocked
removal must never evict a newer project. Recheck retained references before
removing unshared media. Exports remain outside project cleanup.

An uploaded background file may be deleted only after checking references in
the active editor, retained projects and composition clips. If the recent list
cannot be read or saved, automatic background cleanup pauses.

### Media file access

The local media server (`getMediaServerUrl`) and the file IPC commands follow
one rule in `src/overlay/screen_record/ipc/managed_files.rs`. The page may
stream files under the managed `recordings/` and `composition-snapshots/`
folders, outputs the recorder wrote (exports, audio downloads, saved raw
copies), and media files the user dropped on the app this session. Anything
else gets a 403, including `..` segments, alternate data streams, and links or
junctions whose real target lies outside those places.
Outputs are remembered by path and file identity in
`screen-record-outputs.json` under the runtime data folder, so earlier results
can still be renamed after a restart; a different file later placed at that
path is not trusted. Any new flow that plays a user file must first copy it
into managed storage (`importVideoPathToManagedMediaFile`) or have the native
side grant it.

### Editor history

An undo entry belongs to the clip its edit applied to: while a clip's media is
loading, that is the clip being loaded, and the entry never carries the
previous clip's editor state onto it. Runtime media facts are not edits:
restoring history keeps the current `webcamAvailable` for the same webcam file.

### Subtitle recovery

Completed subtitle results are retained until their project save is confirmed.
If the project changes or the application restarts before that confirmation,
the recorder offers an SRT export for each retained source and a separate
confirmation before clearing the recovery. One recovery is retained at a time,
up to 16 MiB. If recovery storage is unavailable, the result remains in the
current window for export and a new subtitle generation is held until storage
or recovery is resolved.

## Related guidance

- UI workflow: `../.claude/skills/update-frontend/SKILL.md`
- Background workflow: `../.claude/commands/manage-background-presets.md`
- Preview/export math: `docs/render-parity.md`
- Root development commands: `../docs/DEVELOPMENT.md`
