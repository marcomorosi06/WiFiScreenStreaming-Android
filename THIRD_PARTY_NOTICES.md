# Third-party notices - WiFi Screen Streaming (Android)

WiFi Screen Streaming is licensed under the European Union Public Licence
1.2 (`LICENSE.md`). The application ships with the libraries below. The
same list, with the full licence texts, is inside the app (*Settings >
About > Open-source licences*, read from `app/src/main/assets/licenses/`:
nothing is fetched from the network).

| Component | Version (gradle/libs.versions.toml) | Author | Licence | Used for |
| --------- | ----------------------------------- | ------ | ------- | -------- |
| WFSS protocol library: `wfss-core`, `wfss-wire`, `wfas3-sys` (the bundle in `wfss/`, used unmodified) | 0.1.0, publication of 2 December 2026 (every file in `wfss.sha256`) | Marco Morosi | MIT (`licenses/WFSS-MIT.txt`) | WFSS, WFSS-control and WFAS v3: pairs, keys, handshake, records, media |
| WFAS v3 (draft 8) and its third-party primitives: HACL*, KaRaMeL headers, libcrux ML-KEM-768, fiat-crypto | in `wfss/crates/wfas3-sys/wfas-v3/` | Marco Morosi; the HACL* and KaRaMeL authors, Cryspen, the fiat-crypto authors | MIT, Apache-2.0, BSD-1-Clause, as its `NOTICE` says (all texts in `licenses/WFSS-THIRD-PARTY.txt`) | X25519, ML-KEM-768, ChaCha20-Poly1305, HKDF, the pairing of WFAS v3 |
| zeroize | 1.8.2 | the RustCrypto developers | Apache-2.0 OR MIT, used under MIT (`licenses/WFSS-THIRD-PARTY.txt`) | erasing secrets from memory |
| Unicode Character Database 18.0.0 (data, in the tables of `wfss-wire`) | 18.0.0 | Unicode, Inc. | Unicode License v3 (`licenses/WFSS-THIRD-PARTY.txt`) | the classes of TEXT of WFSS-control |
| Rust standard library (inside `libwfss_host.so`, built from `native/wfss-host`) | the Rust toolchain used to build, 1.97 or later | the Rust project developers | MIT OR Apache-2.0, used under Apache-2.0 (`licenses/Apache-2.0.txt`) | the runtime of the native protocol library |
| Jetpack Compose (UI, graphics, Material 3, Material icons extended) | BOM 2026.02.01, material3 1.5.0-alpha08, icons 1.7.8 | Google / AOSP | Apache-2.0 | the interface |
| AndroidX Activity Compose, Core KTX, Lifecycle Runtime KTX, Core SplashScreen, Graphics Shapes | see the catalogue | Google / AOSP | Apache-2.0 | the application shell |
| AndroidX CameraX: camera-camera2, camera-lifecycle, camera-view (and camera-core through them); Lifecycle Runtime Compose | camerax 1.5.0; lifecycle 2.11.0 | Google / AOSP | Apache-2.0 | the camera of the scanner of a pairing code, only while it is open |
| ZXing core (`com.google.zxing:core`) | 3.5.3 | the ZXing authors | Apache-2.0 (`licenses/Apache-2.0.txt`) | drawing the QR code of a pairing window and reading one with the camera; pure Java, no network |
| Kotlin standard library, kotlinx.coroutines (through Compose) | Kotlin 2.2.10 | JetBrains | Apache-2.0 | the language runtime |

Libraries used only to build or test (not in the APK): the Android Gradle
plugin, the Android NDK (its clang and llvm-ar build WFAS v3 and link the
native library; nothing of it is shipped but the C runtime of Android,
which is part of the system), JUnit 4 (EPL-1.0), AndroidX Test and Espresso
(Apache-2.0), Compose UI tooling and test manifest (debug builds only,
Apache-2.0).

Licence texts:

- Apache License 2.0: `app/src/main/assets/licenses/Apache-2.0.txt`
- MIT (the WFSS protocol library): `app/src/main/assets/licenses/WFSS-MIT.txt`,
  a copy of `wfss/LICENSE`
- The third-party notices of the WFSS protocol library, with the full texts
  of WFAS v3, HACL*, KaRaMeL, libcrux, fiat-crypto (MIT, Apache-2.0,
  BSD-1-Clause), zeroize (MIT) and the Unicode License v3:
  `app/src/main/assets/licenses/WFSS-THIRD-PARTY.txt`, a copy of
  `wfss/THIRD_PARTY_NOTICES.md`
- EUPL 1.2 (this application): `LICENSE.md`, copied verbatim to
  `app/src/main/assets/licenses/wifi-screen-streaming/LICENSE.txt`, with the
  app's notice next to it (`NOTICE.txt`)
- Kotlin (its licence and the NOTICE the Apache License asks to keep),
  kotlinx.coroutines, ZXing: `kotlin/`, `kotlinx-coroutines/`, `zxing/`

The complete list, with versions, is
`app/src/main/assets/licenses/README.txt`. Every copied text is pinned by
commit and SHA-256 in `scripts/licence-copies.lock`; every library of the
APK, with its exact version, is in `licence-inventory.lock`. The build
checks both (`verifyLicenceCopies` on every build, `checkLicenceInventory`
before a release build); `scripts/check-licence-copies.py --online` reads
every text upstream again, for each release.

Of the Apache-2.0 components, only Kotlin carries a NOTICE file; it is in
`kotlin/NOTICE.txt`. The others carry no NOTICE beyond their copyright
lines (Copyright The Android Open Source Project; Copyright JetBrains s.r.o.
and Kotlin Programming Language contributors).

Keeping this file true: a new dependency in `app/build.gradle.kts` or in
`native/wfss-host/Cargo.toml` goes into this table, into `COMPONENTS` in
`ui/Licenses.kt` and into `licenses/README.txt`; its licence text, copied
from its repository at a commit, into `app/src/main/assets/licenses/`, with
its line in `scripts/licence-copies.lock` and in `files.txt`; the build then
asks for its line in `licence-inventory.lock`
(`-PwriteLicenceInventory=true`). A new publication of the WFSS bundle
replaces `wfss/`, `wfss.sha256` and the two `WFSS-*.txt` copies together.
