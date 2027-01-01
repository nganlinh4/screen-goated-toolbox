# Prompt DJ

The page of the **Be a DJ** window: styles are inks on water, and their mix is the music.
Windows opens it from a downloaded pack (`prompt-dj-web`), and the music engine
(`native/live_music_worker`) plays what it asks for, on this PC and without internet.

```
 bottles ──drop──► pond ──amounts──► player ──orders──► host.ts ──► Windows app ──► engine
                    │                  ▲                                              │
                    ▼                  └──────────────── blocks of sound ◄────────────┘
                  water ◄── what is heard (ear)
```

| Folder | What is in it |
| --- | --- |
| `src/host.ts` | Every message between the page and the app (`src/overlay/prompt_dj/`) |
| `src/music/` | Playing with a reserve that grows before a busy PC makes a gap, lossless recording, MIDI, hearing beats |
| `src/pond/` | The inks: where they are, how they push each other, hands and mouse |
| `src/water/` | The drawing in WebGL 2: flow, ripples, ink and the letters that float in it |
| `src/ui/` | Buttons, notes, the sleeve of a recording and all texts in three languages |

## Rules

- The drawing follows the PC: it drops to fewer points when a picture takes too long, and
  stops when nothing moves. Check changes on integrated graphics, not only on a fast card.
- Names stay readable: every ink keeps a contrast of at least 3:1 to its letters.
- With reduced motion nothing splashes or taps.
- The font and the icons are the app's own (`ui-shared/`).

## Commands

```powershell
npm ci
npm run dev     # the page alone; without the app there is no music
npm test
npm run build
```

`run-dev.ps1` in the root copies `dist/` into the app and opens the real thing.
