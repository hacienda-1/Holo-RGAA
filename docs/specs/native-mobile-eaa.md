# Native Android/iOS EAA coverage

The `rgaa_core::native_mobile` contract records platform, app and OS versions, locale,
assistive configuration, journey state, screens, screen events, roles, names, states,
focus order, actions, local hashed evidence and EAA mapping references.

`NativeMobileAdapter` keeps both platforms at `RequiresReview`. The orchestrator has a small
external mobile-agent CLI adapter, but `Collected` still requires platform hardware tests; this
pilot never reports conformity. Chromium mobile viewport emulation, browser CDP, WebView
observations and vendor SDK observations are not native evidence.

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
observation contract with no production dependency. Its documented surfaces are a CLI and an
MCP stdio server; this adapter uses the CLI's `MOBILE_AGENT_JSON=1` envelope, runs `open`,
`snapshot -i` and `screenshot`, then writes the response, tree, frame and provenance to
`EvidenceStore`. The observation enters `EaaDossierContext`, whose native mapping keeps every
linked requirement at `RequiresReview`; archive creation re-verifies each local SHA-256. A
fixture contract test covers this path and is explicitly not a live collection test. `open`'s
target is passed explicitly to `snapshot` and `screenshot`, returned target IDs are checked, and
CLI warnings, unsettled opens and degraded verdicts are retained as review limitations.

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

For a live Android run, the host needs `mobile-agent` and its Android SDK `platform-tools`/`adb`,
plus an attached emulator or authorized device. The documented iOS Simulator path needs macOS,
Xcode 26 or 27 and a booted Simulator. Physical iPhone collection additionally needs the
mobile-agent XCTest runner signed for a development team and a paired, trusted phone with
Developer Mode and UI Automation enabled. This Linux host has no `mobile-agent` binary, `adb`
or Xcode, so only the fixture contract is locally testable; Android, Simulator and physical
iPhone collection remain untested and unsupported by this pilot. A live target must be a
public/synthetic app in a logged-out state; the adapter only opens and observes one screen and
does not type or activate controls.
