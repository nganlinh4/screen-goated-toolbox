# Prompt DJ parity

Prompt DJ exists on Windows only since 2027-01-01.

## Why Android Has None

- Both apps played music through Google's `lyria-realtime-exp`, which Google shut down on
  2026-12-15. Nothing could make the old page sound again.
- Windows now makes the music itself with Magenta RealTime 2 small
  (`native/live_music_worker`). One second of music needs 25 passes through a 200 MB
  transformer, 300 passes through its sampler and a sound decoder, and 1 GB of memory.
  Nobody has measured that on a phone. Until somebody does, and it keeps up, Android shows
  no DJ instead of one that stutters.

## Canonical Source

- Page: `promptdj-midi/`. Window and music host: `src/overlay/prompt_dj/`.
- Engine: `native/live_music_worker/`, protocol `native/live_music_protocol/`.

## What An Android Version Would Have To Keep

- The volume slider changes only what is heard, live and in the sleeve of a recording.
  Recordings hold the music exactly as the engine made it
  (`promptdj-midi/tests/player.spec.ts`).
- Other sound on the device and the system volume stay untouched.
- Music is asked for block by block. Nobody listening means no work.
- No account, key or internet connection is needed once the engine is there.
