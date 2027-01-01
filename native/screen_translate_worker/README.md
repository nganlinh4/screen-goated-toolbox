# Incremental Screen Translate Worker

Native geometry and recognition orchestration for Screen Translate. The worker
uses protocol `stream` from `screen_text_detector_protocol`. It is the only
Screen Translate worker: the original request/response detector (`sgtd-v4`) is
retired and has no host client, protocol codec or packager. The host supplies and leases every runtime/model path explicitly.

One capture produces geometry, independently completed readings, then a terminal
event. Cancellation interrupts pending recognition without assigning late output
to a newer capture. One engine owns localization and compact CTC recognition: ONNX
Runtime with DirectML on a graphics card, or OpenVINO on the processor. Every detected region except icons (see below) is submitted; there is no
text-size or confidence admission gate and no generative-reader fallback. A visual script
classifier normalizes foreground/background polarity independently of the reader
pixels and selects a reader per line, at most one alternative for another script, and
at most one reader that follows hints. A line with a hole may call two more (see below
for both). Nearby script
evidence includes overlapping expanded line boxes and can corroborate an alternative
alphabet; readable specialist alphabets are not replaced by a neighboring script.
Parallel overlapping reading strips divide context along their centerlines,
including tilted neighbors, without changing source geometry. Crossing and
coincident lines do not clip one another's reading strips.
The general reading is retained unless the alternative supplies its missing
alphabet or recovers an empty result.
Repeated alternative script evidence can also recover missing mixed-script text;
ordinary words and numbers do not trigger this recovery by themselves. A script reader
that guesses two characters in a row has met text it cannot write, so the general reader
looks at that line too.

### Choosing between two readings

`choice.rs` follows one rule: each reader is right about the letters the other one cannot
write. Scores of whole lines do not help, because a reader that lacks a letter leaves it
out and is sure of the rest: the general reader turns "Hỗ trợ" into "H tr" at 0.998.
Stretches only the general reader can write, such as Chinese in a Vietnamese or Korean
line, are put into the other reader's line by their place in the picture. Letters the
other reader is sure of and the general one cannot write always stay.

### Holes

A reader also skips what it cannot write without any doubt in its scores: the general one
turns "품절임박 ★4.6" into "4.6", and the Arabic one drops numbers and Latin words in small
print. What stays is a hole, an empty stretch of three times the usual step between two
characters (`gaps.rs`). A line with a hole goes to the general reader if another one read
it first, to the script the classifier clearly noticed in it, and to the script it noticed
most among those of other lines on the screen. The last one costs no loading, because that
reader is at work anyway.

In a right-to-left line the general reading fills only the holes, with whole numbers and
words, before `direction.rs` turns the line into reading order. Digits of every kind keep
their order, and signs between two numbers follow the Unicode rules: a decimal point, a
comma, a slash or a colon joins them, a dash or a space does not.

Measured on a graphics card, over the designed screens and 12 random ones: a third less
text lost to a wrong or missing script (1,514 to 1,006 of 47,074 characters) for 219
loaded readers instead of 209. Asking the next two likely scripts about every hole found
little more and loaded 259. Of 320 right-to-left lines with numbers and names, in four
fonts and sizes, 86 come out without any mistake instead of 33.

### Icons

The locator reports about 43 % of the icons in menus and toolbars as text, and a reader
always finds a character in them: a magnifying glass becomes "Q", a bell "0". A small
classifier, `icons.onnx`, sees every box that is at most 2.2 times as long as it is wide,
once alone and once with its surroundings. From 0.98 the box is an icon. From 0.9 it is
one unless the general reader is certain of its characters or sees more than two.

Icons leave the capture before its geometry is announced. Answering them as unresolved
would be worse than reading them: one unread box keeps its whole unit untranslated, so
the word beside the icon would stay as it was, in released hosts too.

Measured on icon families and fonts the classifier never learned from: 92 % of the icons
go, and 4 of 14,242 compact pieces of text, such as a lone "@". On the eleven hard screens
invented characters fall from 40 to 9 and no other count changes. The step takes a few
milliseconds and saves the further readers that icons used to call. What it still gets
wrong: icons that are letters themselves, and single characters drawn like one, such as
a lone "へ" or "@" in a heavy font.

`tests/screen-translate-lab/icon-filter` builds the practice screens and trains it.

### Vietnamese

The general reader lacks 44 of the 67 lower-case accented letters, and the script
classifier calls many short Vietnamese lines Latin. The Vietnamese reader therefore has a
`hint` in `readers.json`: it also looks at a line when the classifier's probabilities for
its script, added up over the line, reach that value, or when the lines around it are
Vietnamese. It wins only with a letter the general reader lacks, read at 0.9 or better.
At 0.1 the hint reaches 99 % of Vietnamese lines and 3 % of the others on crowded screens.
The reader is small, so a look costs milliseconds after its first use.

Accented letters read right, on rendered pages with small, dark, blurred and compressed
text: 39 % before, 97 % now. Stacked marks on small capitals in Arial and Times remain
its weak spot (about 67 to 76 % at 13 pixels); taller strips do not help. Not good enough
in the same test: solstone-ocr-vietnamese (12 % wrong characters instead of 1.6 %),
PP-OCRv6-small-rec-vi (10 %), merging both readers letter by letter (no gain).
PaddleOCR's own Latin readers lack most of these letters as well.

### Two engines

`engine.rs` starts the engine whose library lies in the runtime folder the host passes:
`openvino_c.dll` means the processor, anything else the graphics card. The protocol does
not name the engine, so older hosts, which only know the DirectML runtime, keep working.

The host chooses with `adapter::has_room` from the protocol crate. A card with 5.5 GB of
its own or more reads fastest; reading takes 4.5 to 6.3 GB there. Everything else reads
on the processor: integrated graphics are several times slower than the processor beside
them, and need about a minute for their first start. OpenVINO on integrated graphics was
slower than on the processor too, and half precision and INT8 models changed the text.
If a card fails, the host uses the processor until the app restarts. On the card, the
worker takes the one with the most memory; on laptops the first is the integrated one.

On the processor:

- The locator and the layout model run one after the other, each on every core, and give
  their memory back after use. They are prepared again while the worker is idle.
- Several lines are read at once, one line per pass, so nothing is padded to a longer
  neighbor. The general reader gets every line in its own width. The readers for one
  script keep the padded widths of the graphics card, because they make more mistakes
  without the padding.
- Reading uses 2 to 5 GB between captures and up to 8.5 GB during one.

The locator, layout model, script classifiers and first catalog reader warm before
readiness. Every reader's alphabet is known from the start, but the other reader models
load when a line first needs them. Do not load them ahead on a graphics card: each holds
about half a gigabyte of its memory, and a capture has to wait behind a load that has
started. The processor loads them in the background while the largest group is read.
Classifiers run one thread each, two to six of them depending on the processor. They
take lines widest first, the order readers use, so a batch that fills up is read while
the rest are still being classified. Early or late, a batch holds the same lines, which
keeps readings independent of timing.

The locator sees at most 2,560 pixels on the longer side. Smaller limits lose
interface text on 4K screens; 3,840 found no more text and took twice as long or more.
A processor that needs over six seconds for the full size, estimated from a startup
pass, uses 1,600 pixels, because the host gives up after 20 seconds without an event.
A screen with more lines than one capture may return keeps its longest lines, which
drops isolated numbers before sentences.

A capture that ends in `Error` ends the worker's use: the host starts a new one for the
next capture, because a graphics reset leaves every session in the old one unusable.

On a graphics card, width-compatible batches retain region identities and prioritize
longer strips. Their widths round up to a few sizes, because the graphics driver prepares the reader again
for each new width, which takes seconds on slow ones. Reader scheduling
follows normalized text workload rather than catalog order.

Reading stops after 95 seconds, because the host closes the whole overlay when a
capture passes 120. Readers share that time by workload and take their longest lines
first, so a slow processor drops short lines in every script instead of the script
that is read last. Every region is still answered: a line that was not reached is
unresolved, which keeps its original pixels.

Worker startup does not select delivery sources.

Detector deliveries declare `component.protocol`: `sgts-v1` is the streaming
message and model-path contract, including geometry layout. Compatibility
declarations are independent of package versions. The host rejects `sgtd-v4`,
unknown declarations and new versions without one, and checks readiness against
the selected package version. Only the shipped metadata-free 4.2.2 contract is
read as `sgts-v1`. An earlier detector install left on disk is not deleted; it
is simply never selected.
Signed catalog host-compatibility ranges must exclude hosts that do not support
the delivery's declared protocol and complete message/model-path contract.

Advisory document layout runs alongside localization. Geometry carries
both the complete OCR inventory and separate layout regions; layout never filters
text. The host builds immutable logical units from pixel geometry, visual style,
separators and advisory boundaries. A unit waits only for its own readings, is
translated once, and owns the same area during fitting and independent reveal.
An unreadable member preserves its unit's original pixels. Sessions are prepared
on feature use, never during ordinary application startup.

From the repository root, use `cargo test --manifest-path
native/screen_translate_worker/Cargo.toml` and the corresponding
`cargo clippy --all-targets -- -D warnings` with the managed development target
directory. Packaging and staging follow `docs/COMPONENT_DELIVERY.md`.

`scripts/package_screen_translate_worker.py --help` lists the explicit package
inputs. `package-inputs.json` pins their upstream bytes and owns the runtime file
inventory used by both packaging and the host build validator. Output must live
outside the repository. The packager verifies inputs, includes dependency
notices, and checks two deterministic archives before producing a staging
descriptor; it does not change the production delivery contract.
`--input-root` contains the inventory paths from `package-inputs.json`. Packaging
uses `onnx==1.19.1` for the hash-checked top-candidate output transformation.
`readers.json` owns script routing and dictionary paths within that inventory. A
dictionary is a PaddleOCR configuration or a `.txt` file with one character per line.
The package contains the worker and pinned detector/recognizer models. The host
leases the engine's runtime separately; no language-model server is shipped.
