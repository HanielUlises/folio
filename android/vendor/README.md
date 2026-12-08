# Vendored crates

`egui-winit` 0.31.1, unchanged except for one line in `src/lib.rs` (marked
"Folio"): Android's Back button arrives from winit as `NamedKey::BrowserBack`,
which egui 0.31 drops. It is mapped to `Key::Escape`, which Folio already uses
to close sheets, dialogs and the open document. Only the Android build uses
this copy (see `[patch.crates-io]` in `../Cargo.toml`).
