# Prompt DJ parity

Prompt DJ exists on Windows only since 2027-01-01.

## Why Android Has None

- Both apps played music through Google's `lyria-realtime-exp`, which Google shut down on
  2026-12-15. Nothing could make the old page sound again.
- Windows now makes the music itself with Magenta RealTime 2 small
  (`native/live_music_worker`). One second of music needs 25 passes through a 200 MB
  transformer, 300 passes through its sampler and a sound decoder, and 1 GB of memory.
- A Pixel 9 cannot keep that up, so Android shows no DJ instead of one that stutters.
  Phones whose AI chip is open to apps probably can (see below).

## Measured On A Phone (2027-01-01, Pixel 9)

A block is 160 ms of music, so it has to be made in clearly less than 160 ms, also when the
phone is hot. The models were the real ones with one fixed style, in a test program without an
app around it.

| Setup | One block |
| --- | --- |
| The Windows files as they are, on the processor | 2251 ms |
| Original models, best split over the processor | 308 ms |
| 8-bit composer and sampler, 16-bit sound decoder on the graphics chip | 102 ms |
| The same, flat out, after five minutes | 157 ms |

- At playing speed the best setup took 312 s for 304 s of music. Android slows the big core
  from 3.1 to 1.4 GHz as the phone gets hot, and a reserve only delays the gaps.
- Weaker phones are an estimate, but a clear one: a middle core alone needs 131 ms for the
  composer and the sampler, the four small ones 267 ms.
- NNAPI, WebGPU and XNNPACK were slower. 4-bit weights were faster, but changed the music
  more than another style does.
- It needs composer and sampler about 1.5 times faster. Not tried yet: the composer on the
  graphics chip, beside the sound decoder.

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
