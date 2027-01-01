# Incremental Screen Translate Worker

Native geometry and recognition orchestration for Screen Translate. The worker
uses protocol `stream` from `screen_text_detector_protocol`. It is the only
Screen Translate worker: the original request/response detector (`sgtd-v4`) is
retired and has no host client, protocol codec or packager. The host supplies and leases every runtime/model path explicitly.

One capture produces geometry, independently completed readings, then a terminal
event. Cancellation interrupts pending recognition without assigning late output
to a newer capture. One engine owns localization and compact CTC recognition: ONNX
Runtime with DirectML on a graphics card, or OpenVINO on the processor. Every detected region is submitted; there is no text-size or
confidence admission gate and no generative-reader fallback. A visual script
classifier normalizes foreground/background polarity independently of the reader
pixels and selects a reader per line and at most one alternative. Nearby script
evidence includes overlapping expanded line boxes and can corroborate an alternative
alphabet; readable specialist alphabets are not replaced by a neighboring script.
Parallel overlapping reading strips divide context along their centerlines,
including tilted neighbors, without changing source geometry. Crossing and
coincident lines do not clip one another's reading strips.
The general reading is retained unless the alternative supplies its missing
alphabet or recovers an empty result.
Repeated alternative script evidence can also recover missing mixed-script text;
ordinary words and numbers do not trigger this recovery by themselves.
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
`readers.json` owns script routing and dictionary paths within that inventory.
The package contains the worker and pinned detector/recognizer models. The host
leases the engine's runtime separately; no language-model server is shipped.
