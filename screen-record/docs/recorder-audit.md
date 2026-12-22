# Screen recorder review

Reviewed December 2026. The review followed a recording from source selection through project storage, editing, reopening, and export preparation. It used disposable profiles and synthetic media.

## Findings and fixes

| Area | What could go wrong | Change |
| --- | --- | --- |
| Project media | Saving an inserted clip sent empty media fields to the original project. IndexedDB interpreted those fields as deletions. | Keep inserted media in its own bundle and omit absent root fields. Reuse the video when it also supplies audio. |
| Saving | The editor treated its own saved composition as a fresh edit. Opening an idle project caused repeated writes. Camera changes and timelines without a video could also miss autosave. | Track the last committed composition and other editor inputs separately. Save actual changes, defer while busy, and flush pending metadata on hide. |
| Capture transitions | A new recording could start before the previous save was confirmed. A timeline without video was cleared even if capture failed. | Require a successful save before replacing an open project. Keep the previous timeline and media references through an unsuccessful native stop. |
| Import | Playback could report the correct duration while the stored duration, trim bounds, and speed points were invalid. Some supported files arrive with an empty MIME type. | Read duration before releasing the probe, handle missing MIME types, bound the probe wait, and report errors in the interface. |
| Capture selection | A saved display index of zero was lost. Cancelling app selection could switch audio to the entire system. | Preserve zero, reject unavailable saved targets, constrain frame rates to the native range, and keep the previous app when cancelling. Mute expired app selections on relaunch. |
| Setup | Recording options occupied several menus. Separate recording buttons required returning to the recorder. | Use one pre-recording dropdown for the target, FPS, cursor, sound, and webcam. Start and stop with the assigned shortcut. Keep clip-specific controls out of the empty editor. |
| Editing | At 800 × 500, the timeline could leave about 13 pixels for the preview. Space and arrows could activate playback while using other controls. | Keep a usable preview, scroll overflowing tracks, and give focused controls their own keys. Use Ctrl + wheel to zoom when the timeline needs vertical scrolling. |
| Export | A late default-folder lookup could overwrite the selected folder. Compact layouts could put the confirmation button out of reach. | Ignore late defaults after user selection, wait for the picker, and scroll dialog content independently of its actions. |
| Large projects | Reading older subtitle tracks repeatedly cloned thousands of styles. | Borrow existing cues for reads and keep independent copies for editable snapshots. |

These changes prevent future loss. They cannot reconstruct media that had already been deleted.

## Verification

- [Project storage](../tests/unit/snapshotAutosave.test.tsx) exercises an inserted clip against an in-memory IndexedDB implementation and reads back the original media. [Autosave](../tests/unit/autosaveRetry.test.ts) covers clean opens, saved results, composition edits, busy periods, and hidden windows.
- [Video import](../tests/e2e/video-import.spec.ts) uses a two-second WebM with a simulated media server. It checks the stored duration, trim end, trim range, and last speed point independently of playback. An unsuccessful upload must leave the picker usable.
- [Setup and compact layouts](../tests/e2e/recording-setup.spec.ts) check camera settings after reload, a capture-only settings menu, keyboard controls, hotkey-triggered capture requests with mocked IPC, retry state, and export controls. The compact checks cover English, Korean, and Vietnamese across light and dark themes.
- [Editor performance](../tests/perf/editor-lag.spec.ts) exercises 10,000 subtitles, 1,000 narration clips, and 80 audio clips. All four original budgets passed. In individual local profiles, opening Projects took about 2.46 seconds before the fixes and 0.41 seconds afterward. Timings vary by machine.
- [WebView2](../tests/wry/webview2-smoke.spec.ts) launched the staged and promoted packages in isolated Windows profiles. Both opened pre-recording settings, changed webcam capture, imported the synthetic video, and opened export controls.
- [Overlay scaling](../tests/unit/overlayExportScale.test.ts) compares preview geometry with baked export frames. [Composition export](../tests/e2e/editor-harness.spec.ts) covers staging multiple clips with text, subtitles, and webcam data.

The review did not capture a personal desktop, use a physical webcam or microphone, or encode and inspect a complete output video. Hardware-specific capture, long recordings under disk pressure, and final encoded audio sync remain unverified.
