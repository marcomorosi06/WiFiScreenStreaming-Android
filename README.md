<div align="center">
  <h1>WiFi Screen Streaming (Android)</h1>

  <a href="https://github.com/marcomorosi06/WiFiScreenStreaming-Android/releases">  
    <img src="https://raw.githubusercontent.com/Kunzisoft/Github-badge/main/get-it-on-github.png" alt="Get it on GitHub" height="80">  
  </a>
</div>

Turn your Android device into a **versatile wireless screen transmitter or receiver**.  
This application allows you to send your phone's screen to any device on the local network (PC, browser), or view the screen from another device.

⚠️ **Note:** WiFi Screen Streaming is currently in **BETA**. Features may be incomplete or subject to change.

---

## 📸 Overview  

*Work in progress. Screenshots coming soon!*

---

## ✨ Key Features  

* **Watch** the screen of a PC or another phone of the local network, with its sound, and **control** it once the two are paired.
* **Share** this device's screen (Android 10 and later for the sound). Android asks which screen or app to share; a notification stays up the whole time.
* **Adaptive picture**: frame rate, size and bitrate follow the network; the profile says what matters most (reading, frame rate, smooth).
* **Modern Interface**: Built with Jetpack Compose and Material 3 guidelines.

---

## Privacy

* **Local network only.** The app listens only on Wi-Fi, Ethernet, USB tethering and the hotspot (never on mobile data, VPNs or IPv6) and talks only to numeric addresses of the local network. It never connects to the Internet and looks no name up. (Android asks for the "Internet" permission for any socket, the local network included.)
* **Nothing of a session is stored.** Screen, sound and input pass through memory and are gone when the session ends. No log, no history of devices or addresses.
* **What is stored:** the settings, the key of this device and the paired devices (key and name). The key is sealed by the Android Keystore, in the secure hardware when the device has it, so a copy of the file is useless anywhere else. Never backed up, never transferred. *Settings > Privacy* lists it and erases it.
* **Nobody watches without asking.** Paired devices prove who they are; others may watch only after a yes (or never, as you choose), and never while a pairing PIN is shown. Nobody can control this device.
* **A failed check stops, it never downgrades.** When a paired PC answers with a different key or no longer knows this device, the connection stops and the app says why. Watching without verification happens only when you choose it, and then the app says the sound is not encrypted (WFAS v2).
* The other device's picture and the PIN are kept out of screenshots and the recent apps.

How it is built: [ARCHITECTURE.md](ARCHITECTURE.md). The protocol: [WFSS_PROTOCOL.md](WFSS_PROTOCOL.md).

---

## 💻 Desktop Version  

Available for **Windows, macOS and Linux (Wayland only)**.  
Turn your computer into a wireless screen transmitter or receiver.  

---

## 🚀 Quick Start  

1. Watching: open the app, pick the transmitter from the list or type its address.
2. Sharing: tap **Share**, then **Start sharing**, and choose what to share in Android's dialog.
3. Pairing: on the transmitter press **Pair a device**, type the PIN here and check that both show the same code.

---

## 🛠️ Building from Source  

Open the project with [Android Studio](https://developer.android.com/studio?hl=en), sync the Gradle dependencies, and run.

```bash
./gradlew assembleDebug
```  

The `core` package is shared with the desktop and changed only there (see ARCHITECTURE.md).

The build takes libraries only from Google's Maven (for Google's own groups) and Maven Central, never downloads a Java runtime by itself (install JDK 21), and downloads Gradle only with the checksum in `gradle/wrapper/gradle-wrapper.properties`. To pin every library to the exact file you reviewed, generate the verification metadata once, on a machine you trust, and keep it with the sources:

```bash
./gradlew --write-verification-metadata sha256 help
```

From then on Gradle refuses any library whose checksum differs from `gradle/verification-metadata.xml`. Regenerate it only when you change a version on purpose, and read the diff.

The licences of the libraries the app ships with are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and in the app, under *Settings > About > Licences*.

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
