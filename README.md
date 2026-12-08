# Folio

A PDF reader and library for Linux, macOS, Windows and Android. Written in Rust (egui, pdfium).

![Folio](docs/screenshots/library.png)

- Library of covers, sorted into topics and tags
- Highlights in five colours, saved into the PDF
- Find, table of contents, page previews
- Dark, light and sepia themes; English and Spanish
- Google Drive (invite only for now)

## Download

[Releases](https://github.com/HanielUlises/folio/releases): `.tar.gz` for Linux, `.dmg` for macOS, `.exe` for Windows, `.apk` for Android. No installer. Folio adds itself to the app menu the first time it runs.

## Build

```sh
cd src-tauri && cargo build --release   # Linux, Windows
scripts/bundle-macos.sh --dmg           # macOS
cd android && ./build.sh                # Android (needs the Android SDK, NDK and cargo-apk)
```

pdfium goes in `src-tauri/pdfium/` ([how](src-tauri/pdfium/README.md)). For Drive, put your Google OAuth client in `src-tauri/drive-credentials.json` before building.

MIT licence.
