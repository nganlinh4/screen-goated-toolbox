# Android WebView Overlay Rendering Parity

## Canonical Sources

- Windows result scene compositor: [src/overlay/result/scene_compositor](../../src/overlay/result/scene_compositor)
- Windows Phone Control orb: [src/overlay/computer_control/orb/orb.html](../../src/overlay/computer_control/orb/orb.html)
- Windows realtime overlay: [src/overlay/realtime_webview](../../src/overlay/realtime_webview)
- Windows selection badge: [src/overlay/text_selection/html.rs](../../src/overlay/text_selection/html.rs)
- Android shared rendering policy: [OverlayWebViewRendering.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/service/overlay/OverlayWebViewRendering.kt)
- Android Phone Control orb host: [PhoneControlOverlayController.kt](../../mobile/androidApp/src/main/java/dev/screengoated/toolbox/mobile/phonecontrol/overlay/PhoneControlOverlayController.kt)

## Rendering Contract

- Live and preset overlays expand named slots only in the source template.
  Inserted values stay literal, including names that contain two braces.
  The caller still owns escaping for HTML, CSS and JavaScript. See the
  [shared cases](../../parity-fixtures/android-webview-overlays/template-substitution.json).
- Android overlay windows request hardware acceleration before their WebView is
  attached. A WebView does not keep a persistent hardware view layer because
  continuously animated transparent content would invalidate that extra
  offscreen texture every frame.
- New and reset result overlays default to 90% opacity on both platforms.
  Persisted explicit values remain unchanged, and supported values are clamped
  to the shared 10–100% range.
- Phone Control, Live Translate, and preset overlay WebViews share this window
  rendering policy. Feature-specific window, focus, touch, capture, and
  lifecycle ownership remains unchanged.
- Latest-state visual updates that supersede older updates are conflated to at
  most one dispatch per display frame. Geometry changes are likewise applied at
  most once per display frame while a pointer gesture is active. Controls stay
  hidden through gesture completion and are revealed only after the terminal
  geometry has been committed, never from the pre-gesture layout.
- Phone Control keeps the canonical full-display renderer and separate orb touch
  shim. Dragging updates only the touch window and renderer placement; the
  full-display renderer window is resized only for attachment or configuration
  changes. Its durable normalized position is written only when the gesture
  ends outside the dismiss target.
- Performance work must preserve the canonical HTML, transparent pixels,
  visible blur treatment, animations, controls, capture exclusion, and touch
  regions. It cannot replace a WebView effect with a reduced native redesign.
- Overlays move when something happens and rest when nothing does, because any
  endless animation makes the browser and the desktop redraw at the display's
  full rate. A waveform stops drawing in silence or while paused and restarts on
  the next audible level. Slow continuous drawing is limited to 75 frames per
  second, and a dismissed renderer draws nothing.
- The selection badge can stay on screen for a whole working session. At rest it
  is still; a short glint plays when it appears, when a selection ends, and every
  8 seconds. Only the selecting state animates without end. Its keyframes use
  only `transform` and `opacity`, and selecting never changes the badge's size: a
  layer painted at another size makes the graphics driver build new programs first.
  Android builds its badge from the same page and
  calls only `updateTheme`, `hideImageBadge`, and `playEntry`.
- Authored result HTML stays inside the platform result renderer, fills its
  complete content surface, and is clipped and moved by the exact same rounded
  bounds as the result overlay. A nested native browser surface is reserved for
  external navigation and cannot host authored result HTML.
- External navigation remains a platform-native browser surface so arbitrary
  sites keep working when embedding is forbidden. It follows the same result
  geometry authority at display-frame cadence and uses the platform's
  antialiased rounded-window clip; it cannot maintain an independent drag,
  resize, opacity, or corner policy. Resize hit testing belongs to that result
  geometry authority rather than injected page content, so site scrollbars and
  layout cannot inset or disable an overlay edge. Browser content remains fully
  opaque while visible. Each navigation keeps the native surface hidden until
  its completed page load, while the result renderer retains the shell and
  canonical processing outline; the handoff cannot expose an empty native
  surface.
- Related preset result cards may later share one Android renderer only when the
  Windows scene protocol can be ported without changing independent card input,
  focus, navigation, and lifecycle behavior. Renderer consolidation is not a
  substitute for the shared per-window frame contract.

## Fixture

- [rendering-contract.json](../../parity-fixtures/android-webview-overlays/rendering-contract.json)

## Deviations

- Android uses platform overlay windows rather than the Windows child-process
  scene host. The visual and update contracts remain canonical.
