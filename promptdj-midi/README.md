# Prompt DJ

The page of **Be a DJ** on Windows and Android: styles are inks on water, and their mix is the
music. Both apps open the same downloaded pack (`prompt-dj-web`), and the music engine
(`native/live_music_worker`) plays what it asks for, on the device and without internet. What
differs on a phone is in `../.claude/parity/prompt-dj.md`.

```
 bottles ──drop──► pond ──amounts──► player ──orders──► host.ts ──► the app ──► engine
                    │                  ▲                                              │
                    ▼                  └──────────────── blocks of sound ◄────────────┘
                  water ◄── what is heard (ear)
```

| Folder | What is in it |
| --- | --- |
| `src/host.ts` | Every message between the page and the app (`src/overlay/prompt_dj/`, on Android `service/dj/`) |
| `src/keeper.ts` | Hands a recording to a phone in pieces |
| `src/music/` | Playing with a reserve that grows before a busy PC makes a gap, lossless recording, MIDI, hearing beats |
| `src/pond/` | The inks: where they are, how they push each other, hands and mouse |
| `src/water/` | The drawing in WebGL 2: flow, ripples, ink and the letters that float in it |
| `src/ui/` | Buttons, also the window's own, notes, the sleeve of a recording and all texts in three languages |

## Rules

- The drawing follows the device: it drops to fewer points when that makes it smoother, and
  only then (`water/effort.ts`), because music on the same graphics chip can be what slows it.
  Check changes on integrated graphics and on a phone, not only on a fast card.
- Every usual screen gets 60 to 100 even pictures a second (`SHORTEST_STEP` in `stage.ts`).
- What only a stirring hand moves is most of the work, so it sleeps while that water is still.
- No drawing program writes a list at once. The drivers of many phones (Mali) refuse it.
- Without music the water rests, but only 15 seconds after the last touch, slowly, and any
  move of the mouse wakes it. Water that stops under the hand looks like a crash.
- Few rings, but broad ones: the drops take turns, and a ring leaves only when calm ink lies
  behind the last one. Many narrow rings at every beat made people dizzy. Bending, ripples and
  outlines stay bold.
- Nothing stamps its shape onto its neighbour. A drop has a soft skin (`pond/skin.ts`), two
  drops that meet share one border, and the water flows around both (`PUSH` in the shaders).
- Every window from 480 × 320 up works, also while it is pulled, and so does an upright phone. Lengths are window heights.
- Names stay readable: every ink keeps a contrast of at least 3:1 to its letters.
- With reduced motion nothing splashes or taps.
- The font and the icons are the app's own (`ui-shared/`), in their rounded variant. A canvas
  that draws text has to be part of the page, or its letters get sharp corners.

## Commands

```powershell
npm ci
npm run dev     # the page alone; without the app there is no music
npm test
npm run build
```

`run-dev.ps1` in the root copies `dist/` into the app and opens the real thing.
