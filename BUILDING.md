# Building and releasing

How to build WiFi Screen Streaming for Android, and how releases are made.
The [README](README.md) has the short version.

## What you need

- JDK 21 and the Android SDK (Android Studio installs both; on the command
  line, point `ANDROID_HOME` at the SDK).
- The NDK `28.2.13676358`: `sdkmanager --install "ndk;28.2.13676358"`.
- Rust 1.97 or later with the Android targets:
  `rustup target add aarch64-linux-android x86_64-linux-android`.
- `git`, and Python 3 for the licence check.

## Build

```bash
git clone https://github.com/marcomorosi06/WiFiScreenStreaming-Android
cd WiFiScreenStreaming-Android
./gradlew assembleDebug        # APK in app/build/outputs/apk/debug/
./gradlew check                # also: wfss/ is exactly the published bundle
```

`./gradlew assembleRelease` makes an unsigned APK in
`app/build/outputs/apk/release/`, to sign with your own key.

## Licences: what the build checks

- **`verifyLicenceCopies`**, on every build: each licence text in
  `app/src/main/assets/licenses/` is the upstream file pinned in
  `scripts/licence-copies.lock`, and is listed in its `README.txt` and
  `files.txt`. To check them upstream too:
  `python3 -I scripts/check-licence-copies.py --online`.
- **`checkLicenceInventory`**, before every release build: each library of
  the APK is in `licence-inventory.lock`, with texts that exist. When a
  dependency changes, the build says what is missing: run
  `./gradlew checkLicenceInventory -PwriteLicenceInventory=true`, read the
  new lines, replace every `UNKNOWN` with the files of its licence (adding
  the text, its line in the lock, in `files.txt`, `README.txt` and
  `COMPONENTS` of `ui/Licenses.kt`), and commit.

## Releasing

Releases are **reproducible**: [IzzyOnDroid](https://izzyondroid.org/docs/reproducibleBuilds/)'s
builder rebuilds the APK from the tag and compares it with the published one,
byte for byte. The release key never leaves your computer.

### Once, before the first release

1. **Rust.** Set `RUSTUP_INIT_SHA256` in `scripts/install-rust.sh` to the
   content of
   `https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init.sha256`
   (compare it with a second source).
2. **Gradle's dependency verification.** `scripts/write-gradle-verification.sh`
   writes `scripts/gradle-verification-metadata.xml`: the SHA-256 of every
   file Gradle downloads for the release build. Read it, commit it. It lives
   in `scripts/`, not in `gradle/`, on purpose: Android Studio asks for files
   no release needs (sources, javadoc) that a file in `gradle/` would refuse.
   The release build copies it into `gradle/` and runs with
   `--dependency-verification=strict`: every file of the APK is checked, and
   nothing is trusted by name. Run the script again after changing a version
   on purpose, and read the diff.
3. **The licence inventory**, `licence-inventory.lock` (above).

### Each release

1. **Version.** `versionName` (plain numbers, MAJOR.MINOR.PATCH) and a higher
   `versionCode` in `app/build.gradle.kts`; a `## <version> - <date>` section
   in `CHANGELOG.md`.
2. **Tag.** `git tag v<version> && git push origin v<version>`. The
   *Reproducible APK* workflow checks the tag, the bundle, the licences and the
   pinned files; builds the unsigned APK in IzzyOnDroid's environment (Debian
   bookworm, OpenJDK 17, NDK 28.2.13676358, the Rust of
   `scripts/install-rust.sh`); has IzzyOnDroid's own builder
   ([rbtlog](https://codeberg.org/IzzyOnDroid/rbtlog)) rebuild it from
   `.github/izzyondroid/`; and only if both are byte-identical leaves the APK
   and the source in a **draft** release. Otherwise there is a diffoscope
   report and no draft.
3. **Sign, on your computer, without re-aligning the APK:**

   ```bash
   apksigner sign --alignment-preserved true --v1-signing-enabled false \
     --ks ~/keystores/wifiscreenstreaming-release.jks \
     --out wifi-screen-streaming-android-v<version>.apk \
     wifi-screen-streaming-android-v<version>-unsigned.apk
   apksigner verify --print-certs wifi-screen-streaming-android-v<version>.apk
   sha256sum wifi-screen-streaming-android-v<version>.apk wifi-screen-streaming-android-v<version>-source.tar.xz > SHA256SUMS
   ```

   Attach `wifi-screen-streaming-android-v<version>.apk` (the recipe looks
   for that name) and `SHA256SUMS` to the draft, delete the unsigned APK and
   publish the release (as a release, not a pre-release). Signing any other
   way (Android Studio, or `apksigner` without `--alignment-preserved true`)
   gives an APK IzzyOnDroid cannot reproduce. Keep a backup of the key: every
   later version must be signed with it.
4. **Check.** Publishing starts *Verify published release*: rbtlog downloads
   the published APK and repeats IzzyOnDroid's whole check.

**IzzyOnDroid.** To have the app verified there, send them
`.github/izzyondroid/com.cuscus.wifiscreenstreaming.yml`, once: their server
follows new releases by itself.

**What makes the APK reproducible.** Gradle's downloads are pinned; the NDK
and Rust are pinned; `native/wfss-host` is built with `--locked` and
`codegen-units = 1`, and the folders of the sources and of cargo are written
as `/src` and `/cargo` inside the library (`--remap-path-prefix`,
`-ffile-prefix-map`), so the same tag gives the same bytes in any folder.
