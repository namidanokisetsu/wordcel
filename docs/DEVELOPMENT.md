# Development

See [AGENTS.md](../AGENTS.md) and the [user guide](USER_GUIDE.md).

## Run from source

Use stable Rust on Windows x64 or Apple Silicon macOS. The app lives in
[experiments/wordcel-web](../experiments/wordcel-web). Python 3.12 runs the
packaging and comparison tools.

```sh
git submodule update --init experiments/wordcel-web/vendor/zeyrek
cargo build --locked --release --manifest-path experiments/wordcel-web/Cargo.toml
experiments/wordcel-web/target/release/wordcel-web --data-dir build/dev-profile
```

Use a fresh `--data-dir` for dev testing. Use `--library DIRECTORY` to consult
an external dictionary directory in read-only mode.

## Code map

- `main.rs`, `desktop.rs`, `tray.rs` and `ui/` own native actions and presentation.
- `import/`, `inventory.rs`, `lookup.rs`, `search.rs` and language modules own dictionary import and ranking.
- `turkish-search/` owns Turkish search keys and suggestion ranking. Turkdict Android vendors this crate.
- `scan/`, `ocr/`, `shortcuts.rs` and `selection.rs` own capture and input.
- `render/`, `audio.rs` and `desktop/audio/` own popup markup, recordings and speech.

## Core contracts

- **Lookup:** exact surface entries precede imported forms and language analysis.
  Preserve source spans, dictionary order, Japanese deconjugation and Turkish
  form links. Reuse the offline Zeyrek analyzer and disambiguation model.
- **Workers:** initialize OCR and analysis providers off the UI thread. Reuse
  providers and reject stale results by request and profile. Keep SQLite audio
  reads and EMA model loading and inference off the UI thread.
- **Capture:** preserve source focus during OCR preview and focus the popup when
  a click pins it. Exclude the popup from capture. Keep fixed hover areas and
  passage capture independent of pointer-based lookup. Text shortcuts remain
  independently disableable.
- **Rendering:** pinning freezes results. Preserve selection, scroll, visible
  anchors and geometry during disclosure and Back. Keep labels with their senses
  and retain the text and supported formatting of unfamiliar dictionary records.
  Load the stock stylesheet, the profile's managed appearance and then
  `popup.css`. Reuse the same DOM when changing appearance or pin state.
- **Resources:** Quick Setup imports the matching bundled Wiktionary ZIP
  through the normal importer. Keep per-profile preferences and resources
  separate from the installation. Verify packaged data and models against the
  pinned checksums in their staging scripts.

## Validation and packaging

```sh
cargo test --locked --release --manifest-path experiments/wordcel-web/Cargo.toml
python -m unittest discover -s experiments/wordcel-web -p "test_*.py"
python experiments/wordcel-web/package.py
```

The [developer workflow](../.github/workflows/rust-dev.yml) sets up the reference
lookup checks, stages dictionaries, EMA Lightning and the Paddle runtime, and
builds the Windows installer and Apple Silicon DMG. Both packages stage data
outside Git and validate lookup against fresh profiles.
