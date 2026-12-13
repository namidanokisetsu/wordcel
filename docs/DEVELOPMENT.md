# Development

Repository rules: [AGENTS.md](../AGENTS.md). Usage: [user guide](USER_GUIDE.md).

## Run from source

The product lives in [experiments/wordcel-web](../experiments/wordcel-web).
Use stable Rust on Windows or macOS. Python 3.12 prepares Turkish data and runs
comparisons. The executable runs independently. Use the build dependencies in
[developer CI](../.github/workflows/rust-dev.yml) in a virtual environment.

```sh
git worktree add --detach build/parity-reference d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43
python experiments/wordcel-web/compile_turkish.py build/wordcel-rust/tr-graph.json.gz
```

Set `WORDCEL_TURKISH_GRAPH` to the absolute path of that file before building.
Set `WORDCEL_TURKISH_COUNTS` to the adjacent `tr-graph.json.counts.json` for tests.

```sh
cargo build --locked --release --manifest-path experiments/wordcel-web/Cargo.toml
experiments/wordcel-web/target/release/wordcel-web --data-dir build/dev-profile
```

The developer app has its own data directory. Use `--library DIRECTORY` for
read-only dictionary access. Run comparisons against the clean worktree.

## Code map

- `src/main.rs`, `desktop.rs`, `instance.rs`, `tray.rs` and `ui/` own desktop actions, settings and presentation.
- `src/import/`, `inventory.rs`, `lookup.rs`, `search.rs` and language modules own packs and ranking.
- `src/scan/`, `ocr/`, `shortcuts.rs` and `selection.rs` own capture and native input.
- `src/render/`, `history.rs`, `audio.rs`, `translation.rs` and `desktop/anki.rs` consume lookup results.
- `parity/` and `src/bin/wordcel-lookup/` exercise replacements against the reference.

## Core contracts

- **Lookup:** exact entries and imported forms precede analysis. Preserve source
  spans, dictionary order and original records for audio and Anki. Unspaced lookup
  starts at the pointed character. Definitions come only from dictionaries;
  LLM output is restricted to translation, never lookup ranking.
- **Language analysis:** preserve Japanese deconjugation. Turkish uses
  a compiled Zeyrek graph and precomputed rankings. Keep optional resources
  explicit and analysis offline. Arabic matching preserves spelling distinctions
  and supplied vowels. Roots never replace lemmas.
- **Workers:** capture, OCR, lookup, downloads, history and Anki preparation stay
  off the UI thread. Reuse analyzers/providers and reject stale results by request,
  profile and resource revision. Preloading uses installed resources and yields
  to scans. Publish dictionary results before optional analysis updates.
- **Capture and input:** Windows OCR previews preserve source-app focus. Clicking
  while holding the scan key consumes the click and focuses the pinned popup.
  Exclude the popup from capture. If exclusion fails, keep the frame until dismissal
  or source input. Other captures mask popup bounds. Window-capture fallback keeps
  screen coordinates and masks pixels outside the source window. Release capture
  resources on their worker. One owner manages global shortcuts. Text shortcuts
  remain independently disableable. Passage capture uses frozen
  per-display images and a separate OCR mailbox; provider/profile changes discard
  pending clipboard results. Navigation never requests permissions.
- **Rendering:** pinning freezes results. Preserve selection, scroll, visible text
  anchors and geometry during disclosure, resizing, translation and Back. Derive
  layout from content and batch updates without rebuilding unchanged content.
  Preserve writing orientation and a reachable path to vertical popups. Suspend
  cursor-leave dismissal during resizing until the pointer returns inside.
  Autoplay runs only for new results or the explicit pin preference.
- **Definitions:** keep each dictionary's content in preference order. Normalize
  recognized structured senses while preserving unrecognized text and raw Anki
  records. Part of speech stays with its entry or sense group; its visibility is
  configured separately from grammar details. Preview budgets apply per headword
  and source. Compact previews show
  complete top-level senses without examples, synonyms or form supplements, even with an
  unlimited budget. Japanese readings share headings only when full dictionary
  content, rules and analyses match; retain original word/reading choices.
  Arabic headings use compatible vowelled readings, with direction per block.
  Anki Word uses the displayed Arabic heading; audio/history retain original IDs.
- **Shared UI:** use bundled fonts, shared
  drawn icons, layout metrics and palettes. Preserve explicit profile fonts and
  popup themes. Register fonts once at startup without downloads. Keep native
  tray, permissions, focus and shortcut integration.
- **Translation:** edits invalidate work and dismissal cancels it. Respect IME
  composition, passage limits and the separate 2,000-character dictionary limit.
  Automatic translation alongside dictionary results is opt-in and runs on
  submission, not typing or OCR hover. The Translate panel translates as you type.
  Custom servers stay loopback-only. The catalog owns model revisions, hashes and memory budgets;
  probe devices during setup, never inference. Runtime identity includes backend.
  Custom GGUFs use verified hashes, sizes and safe managed paths.
- **Profiles and resources:** choosing a profile in Settings activates it. Keep
  `settings.json` and managed resources separate from the installed Qt app.
  Profiles share downloaded resources. Resets use explicit key sets and preserve
  identity, enabled features, connections, credentials, resources, history and
  Anki notes. Setup is explicit, cancellable and keyed by resource across profile
  switches. Closing setup does not cancel it. Verify sizes/hashes before activation,
  delete only owned paths and invalidate caches when resources change.
- **History:** recording is opt-in. Visits use language, encountered form, context
  and span; repeated OCR does not restart the hover timer. Rendering, Back and
  restoration never record visits. A serial worker owns `history.sqlite3` and its
  search engine; use ordinary SQLite indexes, without FTS extensions.
- **Audio and Anki:** preserve configured source order and attribution; no hidden
  fallback providers. The Anki integration owns save queues and duplicate state. Snapshot
  each save's word group, context and settings; prepare mapped fields only. Use
  exact deck IDs and native `dupe:` queries, checking before preparation and after
  uploads while retaining Anki's final guard. Failures must not block lookup or
  permanently disable saving.

## OCR providers

Initialize providers on the scan worker. Preserve language offsets, boxes and
Latin spaces. [Paragraph and Word](../experiments/wordcel-web/src/ocr.rs) carry
text and normalized bounds. Convert pixel rectangles `(x, y, w, h)` in an image
of size `(W, H)` to `((x+w/2)/W, (y+h/2)/H, w/W, h/H)`. Preserve actual writing
orientation. A tall box alone does not establish vertical text.

## Validation

```sh
cargo test --locked --release --manifest-path experiments/wordcel-web/Cargo.toml
python -m unittest discover -s experiments/wordcel-web -p "test_*.py"
```

Run the original suite from `build/parity-reference` with its dependencies
and `python -m unittest discover -s tests`. See the [parity plan](RUST_HTML_PARITY_PLAN.md)
for visual comparisons, timing and physical acceptance.

## Packaging

Run `python experiments/wordcel-web/package.py` on each target after the release
build. It launches the portable EXE or mounted macOS app and writes developer
packages to `dist/rust-dev`. Keep signing credentials outside Git. Bundle font
licenses and data attribution from `experiments/wordcel-web/resources/licenses/`.
Preserve settings and data across upgrades. Verify storage archives against
platform, manifest, paths and hashes before replacing any resources.
