WiFi Screen Streaming (Android) - licences and notices
======================================================

This folder holds the licence of WiFi Screen Streaming and the licences and
copyright notices of every third-party component inside the app (the APK).
In the app: Settings > About > Open-source licences. Paths are relative to
this folder. Every text copied from another project is pinned, by commit and
SHA-256, in scripts/licence-copies.lock of the source, and checked by the
build.

WiFi Screen Streaming
  Copyright (c) 2025-2026 Marco Morosi. EUPL-1.2.
  Files: wifi-screen-streaming/NOTICE.txt, wifi-screen-streaming/LICENSE.txt

Each component below keeps its own licence.


1. WFSS protocol library (libwfss_host.so, built from the source's native/wfss-host)
-----------------------------------------------------------------------------------
WFSS bundle 0.1.0 (wfss-core, wfss-wire, wfas3-sys), publication of
2 December 2026, used unmodified ........ MIT            WFSS-MIT.txt
WFAS v3 (draft 8) inside it, with HACL*, the KaRaMeL headers, libcrux
ML-KEM-768, fiat-crypto; zeroize 1.8.2; Unicode Character Database 18.0.0
(data) .................................. MIT, Apache-2.0, BSD-1-Clause,
                                          Unicode License v3, as the bundle's
                                          notices say:   WFSS-THIRD-PARTY.txt
Rust standard library (the Rust toolchain that builds the library)
                                          MIT or Apache-2.0, used under
                                          Apache-2.0:    Apache-2.0.txt
The C runtime it calls (bionic) is part of Android, not of the app.


2. Libraries of the app
-----------------------
Jetpack Compose (BOM 2026.02.01: UI and foundation 1.10.4, runtime 1.11.0), Material 3
1.5.0-alpha08, material-icons-extended 1.7.8, AndroidX Activity Compose,
Core KTX, Core SplashScreen, Lifecycle (runtime, compose), Graphics Shapes,
CameraX 1.5.0 (core, camera2, lifecycle, view), and the AndroidX libraries
they use ................................ Apache-2.0     Apache-2.0.txt
Kotlin 2.2.10 standard library .......... Apache-2.0     kotlin/LICENSE.txt,
                                                         kotlin/NOTICE.txt
kotlinx.coroutines 1.9.0 (through Compose) Apache-2.0   kotlinx-coroutines/LICENSE.txt
kotlinx.serialization core 1.7.3, AutoValue annotations 1.6.3, Guava
listenablefuture 1.0, JetBrains annotations 23.0.0, JSpecify 1.0.0
(through AndroidX) ...................... Apache-2.0     Apache-2.0.txt
ZXing core 3.5.3 ........................ Apache-2.0     zxing/LICENSE.txt
The Apache License 2.0, full text ....... Apache-2.0.txt

Every library of the APK, with its exact version, is in
licence-inventory.lock of the source; the build refuses a release APK with a
library that is not there (task checkLicenceInventory).
