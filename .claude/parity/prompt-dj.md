# Prompt DJ parity

Prompt DJ exists on Windows only since 2027-01-01.

## Why Android Has None

- Both apps played music through Google's `lyria-realtime-exp`, which Google shut down on
  2026-12-15. Nothing could make the old page sound again.
- Windows now makes the music itself with Magenta RealTime 2 small
  (`native/live_music_worker`). One second of music needs 25 passes through a 200 MB
  transformer, 300 passes through its sampler and a sound decoder, and 1 GB of memory.
- The Windows files as they are need 14 times longer than the music on a Pixel 9. With code
  written for phones it does keep up (see below), but that code is a test program, not yet a
  part of the app. Until it is, Android shows no DJ.

## Measured On A Phone (2027-01-01, Pixel 9)

A block is 160 ms of music, so it has to be made in clearly less than 160 ms, also when the
phone is hot. The models were the real ones with one fixed style, in a test program without an
app around it, on a phone that was plugged in.

| Setup | One block |
| --- | --- |
| The Windows files as they are, on the processor | 2251 ms |
| 8-bit composer and sampler in ONNX Runtime, sound decoder on the graphics chip | 102 ms, hot 157 ms |
| Composer and sound decoder on the graphics chip, sampler on the processor | 221 ms |
| Composer and sampler as one ready-made graph on the graphics chip, without sound | 215 ms |
| **Own processor code for composer and sampler, sound decoder on the graphics chip** | **66 ms, hot 86 to 99 ms** |

- At playing speed on a warm phone the last setup took 96 ms a block in the last of 5 minutes and
  91 ms in the last of 8. No block took over 146 ms. Two blocks (320 ms) in reserve were enough
  for no gap at all; one block was not.
- The phone got cooler while it played. The fast core stayed free for the app.
- It uses 765 MB of memory, without the models that turn words into a style.
- Its choices of notes overlap those of the 32-bit original by 98.9 %, because it reads the 8-bit
  numbers of the Windows files as they are. ONNX Runtime's own 8-bit way reached 93 %.
- The graphics chip loses with composer and sampler because they are many small steps that wait
  for each other, and because both chips slow down when they share the work.
- The processor code needs the `i8mm` instructions. Without them (Pixel 6 and 7) there is no DJ.
  Which other phones are fast enough is not measured, so the app has to measure it on the phone.

Still open: a change of style while playing, the ink on the same graphics chip at the same time,
battery power, other phones, and a listening test.

## What Others Report (looked up 2027-01-01, not checked here)

- `nnopt-dev/magenta-realtime-2-ONNXRuntime-QNN`: the same model in 16 bit on the AI chip of a
  Galaxy S26+ takes 13.7 ms for 40 ms of music, in short runs. Snapdragon 8 Elite and later.
- `mattmireles/magenta-realtime-2-iphone`: 1.03 times real time on an iPhone 15 Pro Max for ten
  minutes, mostly on its AI chip.
- `rjxl/magenta-realtime-2-litert`: composer and sampler as one LiteRT graph, no phone numbers.
- Google opens the AI chip of the Tensor G5 and G6 to apps, not that of the G4 in the Pixel 9.
- No smaller live model was found. Magenta RealTime 3 has 2.3 billion parameters instead of 230
  million. Stable Audio 3 Small makes whole clips, not a stream: 33 s for 10 s of music on a
  Raspberry Pi 5, and its license is stricter.

## Canonical Source

- Page: `promptdj-midi/`. Window and music host: `src/overlay/prompt_dj/`.
- Engine: `native/live_music_worker/`, protocol `native/live_music_protocol/`.

## What An Android Version Would Have To Keep

- The volume slider changes only what is heard, live and in the sleeve of a recording.
  Recordings hold the music exactly as the engine made it
  (`promptdj-midi/tests/player.spec.ts`).
- Other sound on the device and the system volume stay untouched.
- The page follows its window at once and keeps every drop inside. It is tested down to
  480 × 320, so a phone held upright would need its own check.
- Music is asked for block by block. Nobody listening means no work.
- No account, key or internet connection is needed once the engine is there.
