# Prompt DJ parity

Windows and Android show the same page and make their music on the device. Windows is canonical.
Google shut down `lyria-realtime-exp`, which both apps played before, on 2026-12-15.

## Canonical Source

- Page: `promptdj-midi/`. Window and music host: `src/overlay/prompt_dj/`.
- Engine: `native/live_music_worker/`, protocol `native/live_music_protocol/`.
- Android host: `mobile/androidApp/src/full/java/.../service/dj/`. Its tile is in the Apps section.

## What Both Keep

- One published page. Android reads Windows's `prompt-dj-web` entry at build time, so there is no
  second archive and no Android fork of the page. What differs on a phone hangs on `data-phone`,
  which the host sets with its `phone` message.
- The same engine protocol (`sgtm-v1`) and the same model. Styles and words mean the same.
- Music is asked for block by block. Nobody listening means no work.
- No account, key or internet connection is needed once the engine is there.
- Recordings hold the music exactly as the engine made it (`promptdj-midi/tests/player.spec.ts`).
  Other sound on the device and the system volume stay untouched.
- Every drop stays inside the window, and below the window buttons where these cover a good part
  of its width (`promptdj-midi/tests/drops.spec.ts`).
- A style comes out of its bottle by a tap, or by pulling it into the water, where it is a real drop
  in the hand at once. A finger that goes sideways scrolls the shelf instead. An ink that is taken
  out sinks, the rest of it melts from its edges, and its droplet jumps back into its bottle
  (`promptdj-midi/tests/sink.spec.ts`). With reduced motion it is gone at once.
- Holding a bottle, a right click or the menu key turns every droplet on the shelf into a button that
  takes its bottle away, until somebody is done. Both the styles of ours and written ones can go,
  the page remembers it, and writing the name brings a style back.
- Nothing in the page shows a browser's own press rectangle. Whatever is pressed moves itself.
- The page gives up fineness only when that makes the picture smoother
  (`promptdj-midi/tests/effort.spec.ts`).

## Where Android Differs On Purpose

| What | Android | Why |
| --- | --- | --- |
| Which app | Only the `full` version. The Play version shows the tile and says "unsupported" | The engine is native code that is fetched later, which Play forbids |
| Which phones | 64-bit ARM with `i8mm`, 5 GB of memory or more, and a short speed check | Slower phones are told so before the big download instead of stuttering |
| Engine | Its own code for composer and sampler, sound decoder on the graphics chip | The Windows files need 14 times longer than the music on a Pixel 9 |
| Engine files | Fetched one by one out of the published archive, resumable | A phone's connection breaks more often, and nothing is stored twice |
| Volume | No slider | A phone has volume keys |
| MIDI | No button | Not offered |
| Sizing a drop | Pull its edge, or pinch | Fingers |
| Away from the page | Goes on playing with a media notification, 5 minutes after a pause it closes | Windows keeps its window |
| Recordings | Saved to Downloads | Android has no save dialog for a page |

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

These numbers chose the way to go. The engine itself, and what it does beside the ink, is in
`native/live_music_worker/README.md`.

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
