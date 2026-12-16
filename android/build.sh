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
# provider and the launcher entries to the manifest cargo-apk wrote, package the manifest and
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
# The launcher icon follows the accent: the activity isn't in the launcher
# itself; one alias of it per accent is, each with its icon, and Folio
# turns on the one matching the accent (FolioActivity.setLauncherIcon).
LAUNCH='<intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter>'
# NativeActivity reads which library to load from the entry it was started
# through, so each alias names it too (without, it looks for "libmain.so"
# and Folio closes as it opens).
LIB='<meta-data android:name="android.app.lib_name" android:value="folio_android"/>'
grep -q "$LIB" "$APKDIR/AndroidManifest.xml"
ALIASES=''
for a in Gold:ic_launcher:true Teal:ic_launcher_teal:false Slate:ic_launcher_slate:false Lavender:ic_launcher_lavender:false Terracotta:ic_launcher_terracotta:false; do
    n="${a%%:*}"; rest="${a#*:}"; icon="${rest%%:*}"; on="${rest#*:}"
    ALIASES="$ALIASES<activity-alias android:name=\"com.folio.pdf.Launcher$n\" android:targetActivity=\"com.folio.pdf.FolioActivity\" android:icon=\"@mipmap/$icon\" android:roundIcon=\"@mipmap/$icon\" android:enabled=\"$on\" android:exported=\"true\">$LIB$LAUNCH</activity-alias>"
done
sed -e "s#$LAUNCH##" -e "s#</application>#$PROVIDER$ALIASES</application>#" "$APKDIR/AndroidManifest.xml" > "$OUT/AndroidManifest.xml"
grep -q ShareProvider "$OUT/AndroidManifest.xml"
# Exactly the five aliases reach the launcher, and each knows its library.
[ "$(grep -o 'category.LAUNCHER' "$OUT/AndroidManifest.xml" | wc -l)" = 5 ]
[ "$(grep -o 'android.app.lib_name' "$OUT/AndroidManifest.xml" | wc -l)" = 6 ]
"$BT/aapt" package -f -M "$OUT/AndroidManifest.xml" -S res -I "$JAR" -F "$OUT/unsigned.apk"
ROOT="$PWD"
(cd "$APKDIR" && zip -q -r "$ROOT/$OUT/unsigned.apk" lib)
(cd "$OUT" && zip -q -j unsigned.apk classes.dex)
"$BT/zipalign" -f -p 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"
KS_PASS="$KS_PASS" "$BT/apksigner" sign --ks "$KS" --ks-pass env:KS_PASS --out "$APK" "$OUT/aligned.apk"
ls -la "$APK"
