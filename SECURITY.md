# Security

## Reporting a vulnerability

Please report it privately, by email to **marcomorosi.dev@gmail.com**, with a
subject that starts with `[SECURITY ISSUE]`. Say what you found, how to see it
happen, and the version of the app. Please do not open a public issue for it.

WiFi Screen Streaming is made by one person in spare time: you will get an
answer as soon as possible. Once a fix is released, it is named in the
release notes, with your name if you wish.

## Supported versions

Only the latest release gets fixes.

## What the app can and cannot reach

- **Local network only.** It talks only to devices on the local network,
  with WFSS on WFAS v3 (encrypted, post-quantum hybrid handshake), only
  with devices paired by a code you see on both sides. No Internet
  connection of any kind: no updates, no statistics, no crash reports.
- **The camera only to scan a pairing code**, and only while the scanner is
  open. Nothing it sees is stored or sent.
- **The screen and its sound only while you share**, after Android's own
  question (screen capture, "record audio" for the sound of the phone),
  and only to the devices you accept. The INTERNET permission is the one
  Android requires for any network socket, local ones included: the app
  uses it only on the local network.
- **Few files.** Only its settings and the archive of pairs, whose key is in
  the Android Keystore; erasing the app's data removes them.
- **Checked inputs.** The WFSS bundle is checked file by file against
  `wfss.sha256`; licence texts against `scripts/licence-copies.lock`;
  Gradle's downloads against `gradle/verification-metadata.xml`.

## Known limits

- The APK is published on GitHub, signed with the author's key; check a
  download against `SHA256SUMS` of its release, and the certificate with
  `apksigner verify --print-certs`.
