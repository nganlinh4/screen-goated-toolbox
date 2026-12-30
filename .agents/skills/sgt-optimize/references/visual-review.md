# Review the moving interaction

Use the least intrusive evidence that can resolve the question. Compare the same action, viewport, DPI, theme, language, data and initial state across builds. Keep personal screens, credentials, audio, clipboard content and real user records out of captures. Do not record the whole desktop by default.

**Recorder browser flows.** The diagnostic config extends the existing Playwright project, limits discovery to recorder E2E tests and saves video and trace even on success. From the repository root, pick a free local port, a test and a narrow title. Use the test file as the declared fixture identity. This checks browser behavior with test IPC. Verify native paths with the Wry and actual artifact checks documented in the [recorder guide](../../../../screen-record/README.md).

```powershell
$opt = '.agents/skills/sgt-optimize/scripts'
$spec = 'screen-record/tests/e2e/editor-harness.spec.ts'
$run = py -3.12 -B "$opt/inventory.py" start recorder --artifact $spec --profile chromium-trace
$env:SGT_OPTIMIZE_RUN = $run
$env:SGT_SCREEN_RECORD_TEST_PORT = '14803'
& .\screen-record\node_modules\.bin\playwright.cmd test --config "$opt/record.config.ts" editor-harness.spec.ts -g "hover bridge"
py -3.12 -B "$opt/generate-report.py" $run
```

Use a scoped shell and restore temporary overrides. A failed test is still a failure when a recording exists. Inspect the local video and trace together. With FFmpeg on PATH the report suggests quiet intervals in the first two minutes. Test waits, initial blank pages and settled content are normal. Use action boundaries and a second unrecorded pass to distinguish real stalls from capture overhead.

**Native and Android.** Prefer isolated native renders when checking layout. For motion use approved, application-scoped recordings or isolated device captures. The live desktop input and geometry runners in [development](../../../../docs/DEVELOPMENT.md) can affect the foreground. Respect desktop availability, owner testing rules and their prerequisites. Missing access leaves that part unverified.

Check first feedback, motion, settled layout and dismissal separately. Confirm each gesture reaches the visible target and changes the intended state before trusting its timing. Reject empty frame samples. Compare after layout and paint. Recheck identical builds if captures vary. Watch for stalls, flicker, focus theft, clipping and unreadable labels. Compare preview, export and audio sync at matching timestamps. Recheck the same segment after repair.
