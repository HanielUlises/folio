#!/bin/sh
# Build the Folio APK. Needs: Android SDK (platform, build-tools, NDK) at
# ANDROID_HOME (default ~/Android/Sdk), a JDK, `cargo install cargo-apk`, and
# the Rust targets aarch64-linux-android and x86_64-linux-android.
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
    APK=target/debug/apk/folio.apk
    KS="$HOME/.android/debug.keystore"
    KS_PASS=android
else
    cargo apk build --lib --release
    APK=target/release/apk/folio.apk
    KS="$CARGO_APK_RELEASE_KEYSTORE"
    KS_PASS="$CARGO_APK_RELEASE_KEYSTORE_PASSWORD"
fi

# cargo-apk can't compile Java or declare a content provider, so finish
# the APK here: build Folio's classes (java/) into classes.dex, add the share
# provider to the manifest cargo-apk wrote, package the manifest and
# resources again with it, add the native libraries and the classes, then
# align and sign.
BT="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
JAR="$(ls -d "$ANDROID_HOME"/platforms/android-* | sort -V | tail -1)/android.jar"
OUT=target/java
APKDIR="$(dirname "$APK")"
rm -rf "$OUT" && mkdir -p "$OUT/classes"
javac --release 11 -classpath "$JAR" -d "$OUT/classes" java/com/folio/pdf/*.java
"$BT/d8" --release --min-api 30 --lib "$JAR" --output "$OUT" $(find "$OUT/classes" -name '*.class')
PROVIDER='<provider android:name="com.folio.pdf.ShareProvider" android:authorities="com.folio.pdf.share" android:exported="false" android:grantUriPermissions="true"/>'
sed "s#</application>#$PROVIDER</application>#" "$APKDIR/AndroidManifest.xml" > "$OUT/AndroidManifest.xml"
grep -q ShareProvider "$OUT/AndroidManifest.xml"
"$BT/aapt" package -f -M "$OUT/AndroidManifest.xml" -S res -I "$JAR" -F "$OUT/unsigned.apk"
ROOT="$PWD"
(cd "$APKDIR" && zip -q -r "$ROOT/$OUT/unsigned.apk" lib)
(cd "$OUT" && zip -q -j unsigned.apk classes.dex)
"$BT/zipalign" -f -p 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"
KS_PASS="$KS_PASS" "$BT/apksigner" sign --ks "$KS" --ks-pass env:KS_PASS --out "$APK" "$OUT/aligned.apk"
ls -la "$APK"
