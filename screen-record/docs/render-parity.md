# Preview/Export Render Parity

The TypeScript preview is canonical. Rust export must reproduce camera, zoom, and cursor math within `1e-6` for shared golden cases.

## Owners

- Preview camera: [cameraZoom.ts](../src/lib/renderer/cameraZoom.ts)
- Preview cursor: [cursorDynamics.ts](../src/lib/renderer/cursorDynamics.ts)
- Export camera: [camera_path.rs](../../src/overlay/screen_record/native_export/camera_path.rs)
- Export cursor: [cursor_path](../../src/overlay/screen_record/native_export/cursor_path)
- Shared golden: [golden.json](../../parity-fixtures/render-camera-cursor/golden.json)
- Cursor tilt types (read by both sides): [cursor-tilt.json](../src/config/cursor-tilt.json)
- Browser-drawn pixel goldens: [render-cursor-shadow](../../parity-fixtures/render-cursor-shadow/golden.json), [render-frame-shadow](../../parity-fixtures/render-frame-shadow/golden.json), [render-webcam-shadow](../../parity-fixtures/render-webcam-shadow/golden.json). Each fixture's `preview.html` draws the scene in Canvas 2D; regenerate one with `python parity-fixtures/render-canvas-golden.py parity-fixtures/<fixture>` (headless Edge or Chrome), never by hand.

## Contract

- Identical segment/sample input yields identical `{zoom, posX, posY}` across preview and export.
- Golden cases cover auto zoom, moving paths, manual blocks and ramps, auto gaps, default blending, follow-cursor behavior, cropped targets, scaled backgrounds, and differing canvas aspect ratios.
- Shared cursor primitives cover Catmull-Rom interpolation, angle normalization/interpolation, damped scalar motion, and scalar/angle springs.
- Cursor smoothing is three passes of a uniform box blur over the same symmetric window, with the same interpolation-frame clamp and `<2px` idle-skip guard.
- Squish/click-fuse/release has no standalone TypeScript twin; Rust tests lock that export state machine while preview behavior remains visually checked.
- Text, keystroke, webcam, and frame radius/shadow lengths are authored in pixels of the clip's preview canvas (the export "Original" size). Export multiplies them by output height / preview height in [renderScale.ts](../src/lib/renderer/renderScale.ts) before baking overlays and webcam frames and before sending the frame styling to Rust.
- The preview bakes the rounded frame and its shadow at canvas size and scales that image by the camera zoom, so export multiplies the corner radius, shadow blur and shadow offset by the sampled zoom. The frame path's half-pixel inset and its 1 px outline are preview pixels, so export scales them by zoom times the render scale that `scaleBackgroundFrameForRender` sends with the frame styling. The frame path turns its corners with quadratic curves (`traceVideoFramePath`), not circular arcs, and with a shadow it is first filled white, which shows where the video's clip antialiases; export reproduces both (`shader/frame.rs`).
- Edge antialiasing follows Skia: straight edges use exact pixel-area coverage, and curved corners the area cut by the tangent line.
- The webcam's shadow is cast by its rgba(0,0,0,0.14) fill, so its peak alpha is 0.32 x 0.14 with a Gaussian of sigma shadowPx / 2, as for the frame shadow.
- Slide-up text travel comes from `getTextSlideOffsets` in [overlayTextRenderer.ts](../src/lib/renderer/overlayTextRenderer.ts); the overlay bake sends it per text entry in output pixels.
- Canvas 2D composites every layer on encoded sRGB values. The export blends on encoded values too: the frame shadow, edge and outline inside the compositor shader, and overlays, the webcam and motion-blur sub-frames through a non-sRGB view of its output. `gpu_export::frame_parity_tests` pins this against Canvas numbers.
- The encoder receives the output's encoded bytes unchanged, whether its D3D12 resource is `B8G8R8A8_UNORM_SRGB` or, on a device that cannot cast fully typed formats, `B8G8R8A8_TYPELESS`. `gpu_pipeline::output_copy_tests` pins the copy into the encode ring for both resources, and `native_export::gpu_encode_tests` exports a clip through the GPU encode path and decodes its mid-grey band back as mid-grey. Both need wgpu-core's debug assertions off; their module docs give the command.
- In a multi-clip auto-canvas sequence only the auto-source clip resolves the canvas from its own video; every other clip previews on that shared canvas. Clip loading and composition export both take a clip's canvas from `getCompositionResolvedBackgroundConfig` in [projectComposition.ts](../src/lib/projectComposition.ts), so mixed-resolution clips keep their style pixels.

## Change Procedure

1. Change preview math first.
2. Regenerate the golden; never hand-edit its numbers:

```powershell
Push-Location screen-record
npx vitest run --config vitest.gen.config.ts
Pop-Location
```

3. Port the same formula and parameters to Rust export.
4. Run the TypeScript golden/unit tests and Rust tests named beside the export implementations.
5. Compare real preview and exported frames at multiple aspect ratios before accepting the change.

Generator: [\_generateRenderGolden.gen.ts](../tests/unit/_generateRenderGolden.gen.ts). TypeScript assertion: [renderCameraCursorGolden.test.ts](../tests/unit/renderCameraCursorGolden.test.ts).
