#!/bin/sh
# Build the Folio APK. Needs: Android SDK + NDK (ANDROID_HOME, default
# ~/Android/Sdk), `cargo install cargo-apk`, and the Rust targets
# aarch64-linux-android and x86_64-linux-android.
#   ./build.sh            release APK for phones and emulators
#   ./build.sh --debug    debug APK
set -e
cd "$(dirname "$0")"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
[ -f libs/arm64-v8a/libpdfium.so ] || ./fetch-pdfium.sh
# Release builds are signed with the key in keys/ (see keys/keystore.env;
# never committed). Without it, cargo-apk refuses to build a release APK.
if [ -f keys/keystore.env ]; then
    set -a; . ./keys/keystore.env; set +a
fi
if [ "$1" = "--debug" ]; then
    cargo apk build --lib
    ls -la target/debug/apk/folio.apk
else
    cargo apk build --lib --release
    ls -la target/release/apk/folio.apk
fi
