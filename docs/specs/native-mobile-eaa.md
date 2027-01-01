# Native Android/iOS EAA coverage

The `rgaa_core::native_mobile` contract records platform, app and OS versions, locale,
assistive configuration, journey state, screens, screen events, roles, names, states,
focus order, actions, local hashed evidence and EAA mapping references.

`NativeMobileAdapter` currently reports both Android and iOS as `RequiresReview` because no
native collector is configured. It does not use Chromium mobile viewport emulation, browser
CDP, WebView observations or vendor SDK observations as native evidence. A `Collected` status
requires a real-device collector and tests; until then observations remain `RequiresReview`.

Authenticated journeys require an explicit mandate and synthetic data. The contract carries
neither credentials nor account data, and payment fixtures are simulation-only. Evidence
references are store-local artifact IDs plus SHA-256 hashes. The obscura evidence store
resolves and re-hashes every native reference before it can enter an archive; mapping references
are traceability links, not legal verdicts.

The artifact inventory keeps `native_app`, `browser`, `web_view` and `vendor_sdk` distinct.
No Android or iOS hardware collector is included in this change, so hardware-dependent
gaps remain: system accessibility tree capture, TalkBack/VoiceOver interaction, native
focus traversal, OS-version coverage, and vendor SDK/secure payment surfaces.

## Collector research and host requirements

The selected pilot path is the external
[gesposito/mobile-agent](https://github.com/gesposito/mobile-agent), kept behind this
observation contract rather than added as a production dependency. Its runner/protocol is
host-specific (daemon/CLI/MCP rather than a CDP assumption); the adapter writes returned
journey actions, accessibility trees, screenshots and metadata to `EvidenceStore`, builds
`NativeEvidenceRef` values from the returned SHA-256 filenames, calls
`verify_native_mobile_observation`, then passes the observation through
`assemble_eaa_dossier`. Missing or unsupported steps remain `RequiresReview`.

Other candidates were reviewed but are not integrated here:

* [simonspoon/qorvex](https://github.com/simonspoon/qorvex) has Swift XCTest and Kotlin agents,
  including physical iOS paths, but needs macOS/Xcode, signing/team IDs, and device setup.
* [fllaa/uiautomator2-rs](https://github.com/fllaa/uiautomator2-rs) is a focused Android client
  that requires `adb` and its on-device `u2.jar`; it cannot cover iOS.
* [multicatch/appium-client](https://github.com/multicatch/appium-client) is a Rust client,
  not a collector; Appium plus UiAutomator2/XCUITest drivers must be installed and configured.
* [DioxusLabs/accessibility-cli](https://github.com/DioxusLabs/accessibility-cli) is a useful
  Rust-facing fallback for Android `adb`/`uiautomator dump` and iOS Simulator trees, but it
  does not cover physical iOS and is not selected for this pilot.
No candidate is added as a production dependency in this change: the existing adapter contract
is the smallest integration surface and keeps host-specific runners replaceable.

For the selected pilot, Android needs a host with the Android SDK/`adb`, an emulator or
authorized device, and ADB debugging enabled; iOS Simulator needs macOS, Xcode and a booted
simulator. Physical iOS additionally needs a signed XCTest runner, a development team ID, a
paired device with Developer Mode, and VoiceOver enabled for the assistive-technology journey.
The exact remaining blockers are focused Android and iOS collector tests, physical-iOS signing,
and VoiceOver/device coverage; no platform is claimed as supported until those collectors
produce and verify local tree/event evidence.
