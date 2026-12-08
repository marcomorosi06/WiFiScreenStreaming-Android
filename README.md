<div align="center">
  <h1>WiFi Screen Streaming (Android)</h1>

  <a href="https://github.com/marcomorosi06/WiFiScreenStreaming-Android/releases">  
    <img src="https://raw.githubusercontent.com/Kunzisoft/Github-badge/main/get-it-on-github.png" alt="Get it on GitHub" height="80">  
  </a>
</div>

Turn your Android device into a **versatile wireless screen transmitter or receiver**.  
This application allows you to send your phone's screen to any device on the local network (PC, browser), or view the screen from another device.

⚠️ **Note:** WiFi Screen Streaming is currently in **BETA**. Features may be incomplete or subject to change.

**Protocol.** The app speaks **WFSS** and **WFSS-control** on **WFAS v3** (pairing, keys and probes), from the bundle in [`wfss/`](wfss/) (specification `wfss/spec/WFSS_PROTOCOL.md` and reference implementation), used unmodified and checked byte for byte against `wfss.sha256`, the same as the desktop. It no longer speaks the previous protocol (WSS and WFAS v2): devices paired with an older version must pair again. As section 0.3 of the specification says, WFSS is experimental, and no release build should rely on it yet. What this app does differently from the specification is in [DEVIATIONS.md](DEVIATIONS.md).

---

## 📸 Overview  

*Work in progress. Screenshots coming soon!*

---

## ✨ Key Features  

* **Watch** the screen of a paired PC or phone of the local network, with its sound, and ask to **control** it (the person there types a code shown here, unless that PC lets this device in without confirmation: *Settings > Receiving > Ask for control by itself* then gives you control as soon as the picture opens, and again when a grant expires).
* **Share** this device's screen to paired devices (Android 10 and later for the sound; turn on *Sound* before starting, and the device silences its own speakers while it sends). Android asks which screen or app to share; a notification stays up the whole time.
* **Pair once** by scanning a QR code, typing a code, or with a PIN; after that a paired device is found on the network by itself.
* **Adaptive picture**: the sharing device chooses size, frame rate and bitrate for the network and the viewers.
* **A screen of your own**: when a PC gives every device its own screen (One each, on the desktop app for Linux with KDE Plasma), this device shows only its own, finds it by itself, and lets you look at the others or at all of them.
* **Modern Interface**: Built with Jetpack Compose and Material 3 guidelines.

---

## Privacy

* **Local network only.** The app uses only Wi-Fi, Ethernet, USB tethering and the hotspot (never mobile data or VPNs): TCP 14114 and UDP 14114 and 14115. It never connects to the Internet and looks no name up. (Android asks for the "Internet" permission for any socket, the local network included.)
* **Nothing is announced.** A paired device finds this one with probes only the two of them can make; only a pairing window with a PIN sends a beacon, for two minutes.
* **Nothing of a session is stored.** Screen, sound and input pass through memory and are gone when the session ends. No log, no history of devices or addresses.
* **What is stored:** the settings (with, for One each, a few numbers per paired PC: how many screens it had and whether you chose to see them all), and the archive of WFSS (the pairs: their keys, chains, permissions and the names you gave them), encrypted with a key wrapped by the Android Keystore, in the secure hardware when the device has it. A guest pair is never written. Never backed up, never transferred. *Settings > Privacy* lists the files and erases them.
* **Nobody watches without your say.** Only paired devices (or a guest you approve for one session) can ask, each as you decided: never, ask every time, or always. A Yes works only after a second; no answer in 30 s is a no. Nobody can control this device.
* **Encrypted and authenticated:** picture, sound and control (WFSS).
* The other device's picture, the code and the PIN of a pairing are kept out of screenshots and the recent apps.
* **The camera** is used only while you scan a pairing code: frames are looked at in memory and never kept, and the permission is asked only then.

How it is built: [ARCHITECTURE.md](ARCHITECTURE.md). The protocol: [WFSS_PROTOCOL.md](WFSS_PROTOCOL.md).

---

## 💻 Desktop Version  

Available for **Windows, macOS and Linux (Wayland only)**.  
Turn your computer into a wireless screen transmitter or receiver.  

---

## 🚀 Quick Start  

1. **Pair once.** On the device to watch, show a code or a PIN (on the PC: *Share* > *Show a code*). Here: *Receive* > *With a code* and type it, or *With a PIN*, pick the device and type the eight digits, then check that both show the same six digits. To be watched instead, start sharing here and tap *Show a code* or *Show a PIN*.
2. **Watch:** *Receive*, tap a paired device: it is found on the network by itself.
3. **Share:** *Send* > **Start sharing**, and choose what to share in Android's dialog. Paired devices can then ask to watch.

---

## 🛠️ Building from Source  

Open the project with [Android Studio](https://developer.android.com/studio?hl=en), sync the Gradle dependencies, and run.

The protocol runs in `native/wfss-host`, a Rust library built by Gradle with cargo and the NDK. It needs **Rust 1.97 or later** with the Android targets, and the **NDK** from the SDK manager:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
./gradlew assembleDebug
```  

The NDK is looked for in `-PwfssNdk=/path/to/ndk`, then `ANDROID_NDK_HOME`, then the newest version under `<sdk>/ndk/` (install it from Android Studio: *SDK Manager > SDK Tools > NDK (Side by side)*, or `sdkmanager --install "ndk;28.2.13676358"`). `-PwfssAbis=arm64-v8a` builds one ABI only; `-Pcargo=/path/to/cargo` picks another cargo. `./gradlew check` also verifies that `wfss/` is exactly the published bundle.

The `core` package and `native/wfss-host` are shared with the desktop and changed only there (see ARCHITECTURE.md).

The build takes libraries only from Google's Maven (for Google's own groups) and Maven Central, never downloads a Java runtime by itself (install JDK 21), and downloads Gradle only with the checksum in `gradle/wrapper/gradle-wrapper.properties`. To pin every library to the exact file you reviewed, generate the verification metadata once, on a machine you trust, and keep it with the sources:

```bash
scripts/write-gradle-verification.sh
```

It writes `scripts/gradle-verification-metadata.xml`; the release build (and IzzyOnDroid's reproducible rebuild) copies it into `gradle/` and refuses any library whose checksum differs. Releases are reproducible: see [BUILDING.md](BUILDING.md). Regenerate it only when you change a version on purpose, and read the diff.

The licences of the libraries the app ships with are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), with the complete list and every text in [`app/src/main/assets/licenses/`](app/src/main/assets/licenses/README.txt), also in the app under *Settings > About > Open-source licences*. How releases are built, checked and signed: [BUILDING.md](BUILDING.md). Security reports: [SECURITY.md](SECURITY.md).

---

## ☕ Support the Project

This project is free and open-source. If it helped you as much as it helped me, consider buying me a coffee to support its ongoing development!

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/marcomorosi)

---

## ⚠️ Disclaimer

The author is not responsible for any improper or potentially malicious use of this application by third parties. This software is provided "as is" and the author assumes no liability for any security vulnerabilities, data leaks, or damages that may arise from its use.

---

# 📄 License

This project is licensed under the **European Union Public Licence v1.2 (EUPL v1.2)**.

You are free to:

- **Use**: use the software in any circumstances and for all usage types.
- **Modify**: adapt, transform, or modify the software.
- **Distribute**: distribute, lend, or communicate the software to the public.
- **Commercial use**: use the software for commercial purposes.

**Key Obligations:**

- **Copyleft**: If you modify and distribute the software, you must release it under the same EUPL license.
- **Attribution**: You must retain all copyright, patent, and trademark notices.
- **No Warranty**: The software is provided **"as is"**, without any warranties.

For the full legal text, see the `LICENSE.md` file included in this repository or visit the [official EUPL website](https://joinup.ec.europa.eu/collection/eupl/eupl-text-eupl-12).
