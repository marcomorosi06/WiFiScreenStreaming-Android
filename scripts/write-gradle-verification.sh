#!/usr/bin/env bash
# Writes scripts/gradle-verification-metadata.xml: the SHA-256 of every file
# Gradle downloads for the release build (plugins, libraries, their metadata),
# starting from the one already there, so that only what is new is added.
#
# The file lives in scripts/, not in gradle/: Gradle reads gradle/verification-
# metadata.xml on every build, and an IDE asks for files no release needs
# (sources, javadoc) that it would refuse. The release build (and IzzyOnDroid's
# rebuild) copies it into gradle/ and runs with --dependency-verification=strict:
# every file of the APK is checked there, and nothing is trusted by name.
#
# Run it after changing a version on purpose, read the diff, then commit it.

set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
KEPT="scripts/gradle-verification-metadata.xml"
USED="gradle/verification-metadata.xml"
trap 'rm -f "$USED"' EXIT
rm -f "$USED"
[[ -f "$KEPT" ]] && cp "$KEPT" "$USED"
./gradlew --write-verification-metadata sha256 clean checkLicenceInventory assembleRelease \
    --no-build-cache --no-configuration-cache --no-daemon
cp "$USED" "$KEPT.part"
mv "$KEPT.part" "$KEPT"
echo "Written: $KEPT. Read it (git diff $KEPT), then commit it."
