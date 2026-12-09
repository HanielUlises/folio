# Vendored crates

`egui-winit` 0.31.1, unchanged except for two spots in `src/lib.rs` (marked
"Folio"):

- Android's Back button arrives from winit as `NamedKey::BrowserBack`, which
  egui 0.31 drops. It is mapped to `Key::Escape`, which Folio already uses to
  close sheets, dialogs and the open document.
- It doesn't call winit's `set_ime_allowed`, which on Android shows or hides
  the on-screen keyboard every time a text field gains or loses focus, even for
  a single frame. Folio shows and hides the keyboard itself
  (`platform::set_keyboard`).

Only the Android build uses this copy (see `[patch.crates-io]` in
`../Cargo.toml`).
