# Native Android/iOS EAA coverage

The `rgaa_core::native_mobile` contract records platform, app and OS versions, locale,
assistive configuration, journey state, screens, screen events, roles, names, states,
focus order, actions, local hashed evidence and EAA mapping references.

`NativeMobileAdapter` currently reports both Android and iOS as `unsupported`. It does not
use Chromium mobile viewport emulation, browser CDP, WebView observations or vendor SDK
observations as native evidence. A future `Collected` status requires a real-device
collector and tests; until then observations remain `RequiresReview`.

Authenticated journeys require an explicit mandate and synthetic data. The contract carries
neither credentials nor account data, and payment fixtures are simulation-only. Evidence
references are local paths plus SHA-256 hashes; mapping references are traceability links,
not legal verdicts.

The artifact inventory keeps `native_app`, `browser`, `web_view` and `vendor_sdk` distinct.
No Android or iOS hardware collector is included in this change, so hardware-dependent
gaps remain: system accessibility tree capture, TalkBack/VoiceOver interaction, native
focus traversal, OS-version coverage, and vendor SDK/secure payment surfaces.
