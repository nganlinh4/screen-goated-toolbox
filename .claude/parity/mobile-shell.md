# Mobile Shell Parity

## Canonical Source
- Windows title-bar theme cycle + language switcher: [src/gui/app/rendering/title_bar.rs](../../src/gui/app/rendering/title_bar.rs)
- Windows config defaults for theme and UI language: [src/config/config.rs](../../src/config/config.rs)
- Windows theme and system-language enums/helpers: [src/config/types/enums.rs](../../src/config/types/enums.rs)
- Windows locale string bundles: [src/gui/locale/mod.rs](../../src/gui/locale/mod.rs), [src/gui/locale/en.rs](../../src/gui/locale/en.rs), [src/gui/locale/vi.rs](../../src/gui/locale/vi.rs), [src/gui/locale/ko.rs](../../src/gui/locale/ko.rs)
- Windows TTS settings preview behavior: [src/gui/settings_ui/global/tts_settings.rs](../../src/gui/settings_ui/global/tts_settings.rs)
- Windows credential card/toggle/field order: [src/gui/settings_ui/global/api_keys.rs](../../src/gui/settings_ui/global/api_keys.rs)
- Windows settings shortcuts and storage dialog: [global settings](../../src/gui/settings_ui/global/mod.rs) and [storage](../../src/gui/settings_ui/global/storage.rs)
- Windows app/tray icon assets: [assets/app-icon-small.png](../../assets/app-icon-small.png), [assets/app-icon-small-light.png](../../assets/app-icon-small-light.png), [assets/tray_icon.png](../../assets/tray_icon.png), [assets/tray_icon-light.png](../../assets/tray_icon-light.png)

## Behavior Contract
- Settings has a localized Storage button beside the other settings shortcuts.
  Windows orders these as Models, Tools, Voice, Storage and Help. Android
  groups the shortcut with its native settings actions. There is no inline
  storage panel. The button opens Storage & cleanup directly in a dialog.
  Keep its close button visible while the content scrolls. Dismissal returns
  to the same settings position. Opening and closing never edit a limit.
  On Windows, Manage tools replaces the dialog with the tools view.
- Measure file lengths off the UI thread on opening and on refresh. Keep the
  controls stationary during measurement. Show the largest categories first
  and mark incomplete results. Android measures private app files plus
  app-specific history and diagnostic folders. Never scan exports.
  Storage & cleanup owns the only sliders for Library, creation history and
  Translation Gummy transcripts. Show them first or alongside the breakdown
  when space allows. The small thumb keeps a full hit area. While dragging,
  show the selected count immediately and leave the saved count and files
  untouched. Release saves a changed value once without a review. A cancelled
  gesture never saves. Refresh measured sizes after the owning writer finishes
  cleanup, even if a scan was already running. Never guess bytes from counts.
  The note above the sliders explains when changes take effect, that lowering
  a limit can immediately delete older items and attachments, and that exports
  stay. Use the local screen name (Result Library on Windows, History on
  Android). Name 3D and SVG separately from transcripts, and keep the
  translated tool name with the explanation about paired translations.
  Manage tools takes the user directly from the breakdown to the
  existing downloaded tools dialog. Close Storage first and leave limits
  unchanged. The shortcut stays available when a scan finds no tools.
  Each collection still owns its persistence and cleanup. Never clear an
  entire browser profile, Android cache or clipboard to satisfy a slider.
- Android supplies its private app directory. System aliases above that
  directory are outside the app's control. Check the directory itself and
  every component below it without following links. Never use a child path
  or a cache record to select the boundary. Other paths still require
  full ancestor checks. Measurement, cache writes and history use the same
  rule in `parity-fixtures/mobile-shell/ui-language-theme.json`.
- After verifying a downloaded UI pack, keep the selected version and one
  previously verified version for that pack. A failed install cannot retire
  the last good copy. Require installer ownership, exact contents and regular
  files before removing older versions. Leave unrecorded, changed, redirected
  and busy data alone. The Android installer stores its own receipts in
  private app storage.
- Mobile keeps the same top-level UI language choices as Windows:
  - `en`
  - `vi`
  - `ko`
- Mobile keeps the same top-level theme choices as Windows:
  - `System`
  - `Dark`
  - `Light`
- Locale data is composed from cohesive sections instead of one flat string catalog:
  - locale identity comes from `localeCode`; it must never be inferred from translated copy
    such as a preview-action label
  - compatibility helpers project data from their owning section. Copying an `appearance`,
    `help`, or `ttsVoice` section into another locale root must copy the corresponding helper
    behavior without changing that root's explicit locale identity
- Theme-cycle behavior matches Windows exactly:
  - `System -> Dark -> Light -> System`
- The launcher and main TTS settings UI must read visible labels from the active UI language bundle rather than from hard-coded English strings.
- TTS preview behavior matches the Windows contract:
  - preview text comes from the active locale bundle's `tts_preview_texts`
  - `{}`
  placeholders are replaced with the selected voice name
  - preview selection should avoid repeating the immediately previous preview entry when multiple entries exist
- Mobile in-app branding uses the Windows light/dark app-icon pair:
  - dark surfaces use the dark Windows icon asset
  - light surfaces use the light Windows icon asset
  - launcher resources may stay Android-stable, but in-app shell, dialogs, and notification branding must come from the Windows asset pair
- Mobile shell layout stays Windows-structured but uses Android-native expressive composition:
  - top command bar for language, theme, and branding
  - global settings surface for credentials, live control, and TTS settings
  - credentials provider toggle and field order follows the Windows global settings order exactly:
    - `Groq`
    - `Gemini`
    - `OpenRouter`
    - `NVIDIA`
    - `Ollama`
  - tools uses a page-scoped footer for preset actions; its preset rows scroll independently beneath that footer instead of owning the footer position
  - nested horizontal carousels in apps/tools own touch gestures for the full gesture whenever they have horizontal scroll available; the shell tab pager must not compete for drags that start inside a scrollable inner carousel
- Mobile may keep Android-native rendering, but the language/theme state model and localized preview text source must match Windows.
- Reset defaults follows the Windows settings selection for presets, theme, result overlay opacity, preset runtime, global TTS settings and Live Translate audio settings. Both platforms preserve retention limits, UI language, API keys and saved results. Android also keeps display-mode and notification settings. Windows local data deletion is a separate, one-time choice. Android has no category picker or local data deletion step in settings reset.

## Android Implementation Guard
- The Android root owns `localeCode` plus `shell`, `history`, `help`,
  `translationGummy`, `providers`, `presetRuntime`, `updates`, `customModels`,
  `appearance`, `ttsSettings`, `ttsVoice`, `download`, `downloadOptions`, and
  `downloader`.
- The root constructor has at most 16 parameters and every recursively owned locale
  section has at most 32 constructor parameters. This prevents generated Kotlin
  data-class methods from exceeding JVM signature limits.
- These Android-only shape constraints live in
  [`MobileLocaleArchitectureTest.kt`](../../mobile/androidApp/src/test/java/dev/screengoated/toolbox/mobile/ui/i18n/MobileLocaleArchitectureTest.kt),
  not in the shared behavior fixture.

## Failure And Recovery
- Unsupported or unknown UI language codes fall back to `en`.
- The fallback bundle reports its explicit locale code as `en`; it does not retain the
  unsupported input code.
- Theme `System` resolves from the current Android system dark-mode state.
- Existing persisted settings from older mobile builds must still load with safe defaults.

## Fixtures
- Shared fixtures: [parity-fixtures/mobile-shell/ui-language-theme.json](../../parity-fixtures/mobile-shell/ui-language-theme.json)
- Shared fixtures: [parity-fixtures/mobile-shell/credentials-provider-order.json](../../parity-fixtures/mobile-shell/credentials-provider-order.json)
- Android unit tests must at minimum cover theme-cycle order, explicit locale resolution,
  locale-preview lookup/non-repetition, section-copy helper behavior, and the constructor
  limits that keep generated Kotlin data-class methods valid on the JVM.
- Windows locale tests must cover the same supported/unknown locale resolution and localized
  preview-template contract from the shared fixture.

## Deviations
- Mobile uses Android-native Compose controls instead of egui widgets.
- Windows currently maps some non-`en/vi/ko` system locales such as `ja` and `zh` internally; mobile launcher selection remains the same three-option UI requested for parity with the visible Windows title bar.
- Screen Translate is intentionally desktop-only. Android already provides the
  OS-owned Circle to Search flow for that role, so the app does not duplicate a
  second capture/translation surface or carry inert Screen Translate controls.
