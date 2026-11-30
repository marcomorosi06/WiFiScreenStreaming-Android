# Third-party notices - WiFi Screen Streaming (Android)

WiFi Screen Streaming is licensed under the European Union Public Licence
1.2 (`LICENSE.md`). The application ships with the libraries below. The
same list, with the full licence texts, is inside the app (*Settings >
About > Open-source licences*, read from `app/src/main/assets/licenses/`:
nothing is fetched from the network).

| Component | Version (gradle/libs.versions.toml) | Author | Licence | Used for |
| --------- | ----------------------------------- | ------ | ------- | -------- |
| Bouncy Castle `bcprov-jdk18on` | 1.87 | The Legion of the Bouncy Castle Inc. | MIT (`licenses/BouncyCastle.txt`) | X25519, Ed25519, J-PAKE, ChaCha20-Poly1305, HKDF |
| Jetpack Compose (UI, graphics, Material 3, Material icons extended) | BOM 2026.02.01, material3 1.5.0-alpha08, icons 1.7.8 | Google / AOSP | Apache-2.0 | the interface |
| AndroidX Activity Compose, Core KTX, Lifecycle Runtime KTX, Core SplashScreen, Graphics Shapes | see the catalogue | Google / AOSP | Apache-2.0 | the application shell |
| Kotlin standard library, kotlinx.coroutines (through Compose) | Kotlin 2.2.10 | JetBrains | Apache-2.0 | the language runtime |

Libraries used only to build or test (not in the APK): the Android Gradle
plugin, JUnit 4 (EPL-1.0), AndroidX Test and Espresso (Apache-2.0),
Compose UI tooling and test manifest (debug builds only, Apache-2.0).

Licence texts:

- Apache License 2.0: `app/src/main/assets/licenses/Apache-2.0.txt`
- MIT (Bouncy Castle): `app/src/main/assets/licenses/BouncyCastle.txt`
- EUPL 1.2 (this application): `LICENSE.md`, copied verbatim to
  `app/src/main/assets/licenses/EUPL-1.2.txt`

The Apache-2.0 components carry no NOTICE file that has to be reproduced
here beyond their copyright lines (Copyright The Android Open Source
Project; Copyright JetBrains s.r.o. and Kotlin Programming Language
contributors).

Keeping this file true: a new dependency in `app/build.gradle.kts` goes
into this table, into `COMPONENTS` in `ui/Licenses.kt`, and, if its
licence is a new one, its text into `app/src/main/assets/licenses/`.
