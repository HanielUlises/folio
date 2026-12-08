#!/bin/sh
# Download pdfium for Android (arm64 phones, x86_64 emulators) into libs/.
set -e
cd "$(dirname "$0")"
for pair in arm64:arm64-v8a x64:x86_64; do
    src=${pair%%:*}; abi=${pair##*:}
    mkdir -p "libs/$abi"
    curl -sfL "https://github.com/bblanchon/pdfium-binaries/releases/latest/download/pdfium-android-$src.tgz" \
        | tar -xz -C "libs/$abi" --strip-components=1 lib/libpdfium.so
    echo "libs/$abi/libpdfium.so"
done
