# Live Music Worker

Makes endless music for Prompt DJ on this PC, from styles that can change at any moment.
It plays Magenta RealTime 2 (small) and talks to the host over `sgtm-v1`
(`../live_music_protocol`).

```
prompts -> text -> mapper -> quantizer -> 12 style tokens
                                              |
                      composer (looks at the last 41 steps) -> sampler -> 12 sound tokens
                                              ^                               |
                                              +-------------------------------+
                                                                              v
                                                          sound decoder -> 40 ms of stereo
```

Four steps make one block of 160 ms. The host asks for blocks and the worker rests when
nobody asks, so it never runs ahead of the listener and a pause costs nothing. Every press
of Play is a new *take*; blocks carry its number, so late sound of an older one is ignored.

Styles are worked out beside the music, on one processor thread of their own, and only the
newest wish counts. A hand that drags changes the mix about 11 times a second and new words
take 0.1 to 0.3 seconds to read; done in between, both made the music stop on a graphics
card (294 ms a block while dragging, 73 ms now).

## Two engines

The library in the `--runtime` folder decides: `openvino_c.dll` means the processor,
anything else ONNX Runtime with DirectML on the graphics card. The host picks the same one
as for the screen reader. Both use the same model files.

- On a graphics card, composing and making sound take turns.
- On a processor they run beside each other on up to 3 + 3 cores. More cores would only
  make music earlier than anybody needs it. Up to 3 cores take turns on all of them.

Time for one block (160 ms of music), measured 2027-01-01 on a busy desktop PC:

| Engine | Typical | Slowest 5 % |
| --- | --- | --- |
| NVIDIA RTX 5060 Ti | 67 ms | 181 ms |
| Processor, 3 + 3 cores | 77 to 105 ms | 82 to 121 ms |
| Processor, 2 + 2 cores | 99 ms | 106 ms |

`Ready` tells the host how long a block takes here, so it can keep a longer reserve on a
slow PC and say so when the PC is too slow.

## Drums

The model follows a wish for no drums well in most styles. A style that is named after its
drums, such as "Drum and Bass", keeps them, and following the wish more strongly did not
change that.

## Tests

`cargo test --release` needs no models. With a prepared model folder,
`music_is_ready_before_it_plays` measures real music and
`real_texts_split_as_sentencepiece_splits_them` compares the word splitter with
SentencePiece; both say at the top which variables they need.

## Package

```powershell
$env:CARGO_TARGET_DIR = <package cache lane>
cargo build --release --locked --manifest-path native/live_music_worker/Cargo.toml
py -3.12 scripts/package_live_music.py --worker <exe> --input-root <folder> --output-dir <folder>
```

Missing inputs (about 1.7 GB) are downloaded from the addresses in `package-inputs.json`.
Every input and every prepared model must match its checksum there. A change of the model
preparation in `scripts/live_music_models.py` therefore needs new checksums and a new
listening test.
