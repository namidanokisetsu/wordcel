# Rust and HTML parity plan

The reference is Wordcel [`d3a356e`](https://github.com/namidanokisetsu/wordcel/commit/d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43). Develop on `experiment/rust-html-parity`. The standalone Rust application is the product. Use a separate, clean reference checkout for comparisons. Record the reference SHA on comparison artifacts and bring subsequent fixes on main into the parity cases.

## Standalone implementation

The native library opens schema-3 packs read-only, chooses installed revisions and applies dictionary order and enabled settings. The standalone reader compares normalized English, Turkish and Japanese entries, imported forms, Turkish accent recovery and Japanese pitch against the reference. The bundled Japanese deconjugator compares candidate text, rule tags and process labels for every rule ending. Run `test_standalone_library.py` and `test_deconjugator.py` after building both release binaries.

Launch `wordcel-web` without arguments for standalone Search. Use `--library DIRECTORY` to open existing packs read-only or `--data-dir DIRECTORY` for a disposable developer profile. The app reads and renders results on its own Rust thread. Manual Search covers dictionary direction, glosses, suggestions, Japanese prefix and inflection ranking, and romaji. The native smoke checks ordered IDs, source span and visible definition text for Turkish forms and glosses and Japanese romaji.

After a release-mode Cargo build, `python experiments/wordcel-web/package.py` creates a portable Windows EXE or an ad-hoc-signed macOS DMG in `dist/rust-dev`. It launches the EXE or mounts the DMG and opens the app through Launch Services. CI uploads the package after the reference and native smoke checks pass. The Windows EXE prints bundled font and conversion notices with `--licenses`.

For Turkish morphology, run `python experiments/wordcel-web/compile_turkish.py build/wordcel-rust/tr-graph.json.gz` before Cargo and set `WORDCEL_TURKISH_GRAPH` to the absolute output path. CI embeds this graph in every package. The app prepares the analyzer on its lookup thread and resolves dictionary misses offline. Set `WORDCEL_TURKISH_COUNTS` to the generated `tr-graph.json.counts.json` for context, phrase and ranked-path comparisons against the pinned analyzer. Set `WORDCEL_TURKISH_CORPUS=1` to replay the first-10K word list.

Open work includes remaining language and morphology paths, import and storage jobs, full dictionary rendering, desktop input, OCR, profiles, integrations, installation lifecycle and physical platform checks. The functional matrix below tracks the required workflows.

## Run the comparison host

From a source checkout with the desktop Python environment active and Rust installed:

```sh
cargo build --locked --release --manifest-path experiments/wordcel-web/Cargo.toml
python experiments/wordcel-web/run.py --query kitap
python experiments/wordcel-web/run.py --installed
python experiments/wordcel-web/run.py --profile ja --hover --vertical --query 前日本へ --offset 1
```

The default launcher imports disposable sample dictionaries. `--installed` reads desktop profiles and dictionaries. Both modes save layouts in the trial's own settings. The hover command replays recognized text at a character offset. Windows uses WebView2 and macOS uses WKWebView.

The trial requires the desktop Python environment and both Cargo binaries. Its Python Search worker starts `wordcel-lookup` for enabled English and Turkish packs and closes it on inventory refresh or exit. Lookup uses local packs and previously installed analysis resources.

| Lookup or data path | Current implementation |
| --- | --- |
| English and Turkish headwords, readings and imported form chains | Rust reads the exact indexes and resolves redirects across selected packs. |
| English glosses in Turkish definitions | Rust handles exact-gloss queries. Python handles broader gloss searches. |
| Turkish accent recovery | Rust reads the folded form and term indexes. Python supplies the same normalized keys used at import and merges the spelling and form results. |
| Suggestions and Turkish offline morphology | Python generates typo candidates and runs the installed analyzer. |
| Japanese | Rust reads kana alternatives and imported form chains. Python still supplies the kana keys, deconjugation, frequency ranking, pitch and kanji. |
| Arabic and remaining languages | Python handles indexed reads, spelling variants, prefix lookup and optional analysis. |
| Shared Search and data | Python selects packs and direction, normalizes keys, merges results, attaches frequency, pitch and kanji data, and renders the entry. Imports, indexing and pack updates also use Python. |

Look up a word, open **Layout**, then **Duplicate**. Choose a dictionary under **Style for** to change grammar labels, examples or CSS. **Template and styles** accepts layout elements around the `headword` and `dictionaries` slots. Use `:scope` to style the selected dictionary container. **Preview** uses the current entry. **Apply** saves the preset for the selected profile.

Run `python experiments/wordcel-web/smoke_native.py` to exercise the local native view. For the Windows visual and timing comparison, install the test dependencies `psutil` and `websocket-client`, create a clean reference worktree, then run:

```sh
git worktree add --detach build/parity-reference d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43
python experiments/wordcel-web/compare.py --reference build/parity-reference --output build/parity-comparison
python experiments/wordcel-web/parity/check_placement.py --reference build/parity-reference
```

The placement check uses [Rust Anything](https://github.com/erkamyaman/rust-anything) on the PATH with the Rust formatter and Clippy installed. It records the pinned Qt implementation, compares the same inputs to the host's Rust module and runs the tool's held-out gate.

## Remaining implementation order

Work in `experiments/wordcel-web`. Run the pinned checkout through `parity/library_oracle.py` on identical inputs. Use `test_standalone_library.py` for direct engine comparisons and `smoke_standalone.py` for the packaged app. The older bridge tests still exercise Python code. Compare the [language table](LANGUAGES.md), [user guide](USER_GUIDE.md) and [development contracts](DEVELOPMENT.md) when closing a workflow.

1. Finish dictionary management in the standalone app. Support explicit replacement of a resource across title changes. Test forced interruption, legacy pack repair, large archives and media formats. Keep external `--library` paths read-only. Exercise the native picker, cancellation, order, enabled state and removal on each platform.
2. Finish optional offline analyzers, Arabic context ranking and pointed spelling recovery. Keep Japanese lexical-group ranking after all sources are merged. Exercise Turkish graph builds with and without cached family counts.
3. Extend `render.rs` and the existing layout slots for tagged senses, ruby, pitch, kanji, media and morphology. Compare default and edited layouts in the same WebView. Keep original IDs and context outside editable markup. Preserve the visible text anchor, selection and bounds across disclosure, pin and Back.
4. Exercise Windows Scan with real Shift, click and Escape input. Check frozen-frame reuse across displays, popup exclusion and focus. Add macOS and optional providers using `ocr::Frame` and `Hit::resolve`. Prepare boxes once per recognized frame and keep pointer coordinates relative to the physical crop. One worker owns capture and provider lifetime. Reject stale generations on profile, provider or display changes. Verify clean-frame reuse, focus and permission denial on both systems.
5. Connect named profiles, resource jobs, shortcuts, tray and single instance to `desktop.rs`. Route activation and disabled bindings through one owner. Add opt-in history, cancellable translation, ordered audio and queued Anki saves with immutable snapshots. Compare under disposable settings and services.
6. Rehearse installation, interruption, rollback and old-version reopening on copied data. Run paired visuals and timings below and exercise all packages offline. Record physical acceptance separately.

## Functional acceptance matrix

Each family in the final column covers every test in the corresponding pinned module. All cases remain open for standalone acceptance until individually exercised. Partial candidate coverage includes `test_import` for formats 1–3, advisory CRCs, SQLite rows, FTS tokens and image pixels, `tests/import.rs` for cancellation and retry, `test_standalone_library` for inventory, direction, ranking, Arabic form paths and Russian/Persian spelling, `test_deconjugator` for Japanese rules, `test_turkish_graph` for ranked paths and context, and `test_ocr_frame` for synthetic geometry and pointed phrases. The package check imports fresh ZIPs, searches immediately, reopens those packs, checks image dimensions, Arabic direction, Japanese pitch and frequency, and replays hover. On Windows it also recognizes generated image files with installed system packs. Compare provider outputs using `parity/windows_ocr.py`. Live capture, provider accuracy, global input, installation and physical display behavior remain open. The Windows crop test uses an offscreen bitmap.

| Surface | Required scenarios and comparisons | Existing test families under `tests/` |
| --- | --- | --- |
| Search, shortcuts and lifecycle | Same shortcut for empty Search and selected text. Include clipboard restoration, slow selection arriving after typing, IME composition, rapid edits, stale suggestions, disabled shortcuts, OCR-only mode, tray reopen, second instance and quit. Assert the visible query, focus and last result. | `test_activation`, `test_commands`, `test_desktop_access`, `test_desktop_input`, `test_lookup_shortcuts`, `test_lookup_session`, `test_quick_lookup`, `test_single_instance`, `test_text_capture`, `test_text_shortcuts`, `test_tray_language` |
| Dictionaries and direction | Import old and new Yomitan packs with media, forms, frequency, pitch and kanji. Change order/enabled state. Cancel, retry, remove and interrupt an import. Compare exact ordered entry IDs, dictionary names, readings, source spans and media references. Exercise both directions inside one profile, including ambiguous words, missing packs and no match. | `test_definition_tags`, `test_dictionary_catalog`, `test_dictionary_controls`, `test_dictionary_import_jobs`, `test_dictionary_library`, `test_dictionary_media`, `test_dictionary_updates`, `test_language_profiles`, `test_library_metadata`, `test_library_refresh`, `test_metadata` |
| Language behavior | Japanese deconjugation, pointed-character lookup, ruby, pitch and vertical text. Turkish dotted/dotless I, suffixes, ranked lemmas and reverse English queries offline. Arabic vowels, spelling distinctions, mixed RTL/LTR and optional morphology fallback. Exercise installed and absent resources for other supported language paths. | `test_arabic_morphology`, `test_arabic_resources`, `test_arabic_support`, `test_japanese_library`, `test_morphology`, `test_reading_variants`, `test_turkish_morphology`, `test_turkish_ranking` |
| Popup and navigation | Compact hover, full preview, pinned and Search. Pin freezes results. Preserve content, selection, visible text anchor, scroll and geometry on disclosure, translation, Back, nested lookup, resizing and late results. Check audio/Anki buttons, shortcuts, zoom/font sizes, keyboard traversal and cursor-leave preference. | `test_application_style`, `test_dictionary_collapse`, `test_dictionary_presentation`, `test_gloss_rendering`, `test_kanji`, `test_pitch`, `test_popup_placement`, `test_popup_shortcuts`, `test_preview_senses`, `test_ruby`, `test_section_scroll`, `test_selection`, `test_smoothness`, `test_stroke_order_font`, `test_wiktionary_sections` |
| OCR and global input | Replay controlled OCR results first, then test each shipped capture/provider path on its actual OS. Cover game/video-like windows, frozen frames, popup exclusion, region and passage scans, copy-area, cancellation, fullscreen, focus, permission denial and stale frames after a profile change. Compare context, word spans, orientation and coordinate transforms. | `test_cached_frames`, `test_frozen_scan`, `test_macos_input`, `test_macos_permissions`, `test_meikiocr_provider`, `test_native_capture_workflow`, `test_ocr_boundaries`, `test_ocr_context`, `test_paddle_worker`, `test_pixel_frame_crop`, `test_region_capture`, `test_region_selector`, `test_scan_gestures`, `test_screenai`, `test_turkish_ocr`, `test_turkish_onnx`, `test_unified_ocr`, `test_window_capture`, `test_window_focus`, `test_windows_ocr` |
| Profiles, setup and storage | Select a profile in Settings and verify immediate activation. Reopen to check persistence. Preserve explicit theme/font choices, disabled options, shared packs and credentials. Cover first run, resets, simultaneous jobs, interrupted downloads, verification, archive restore and setup dismissal. | `test_data_assets`, `test_first_run`, `test_model_cache`, `test_named_profiles`, `test_profile_indicator`, `test_profile_preferences`, `test_profile_themes`, `test_resource_bundle`, `test_resource_jobs`, `test_resources`, `test_settings_navigation`, `test_setup_progress` |
| Translation, history, audio and Anki | Test offline translation after setup, cancellation and stale responses. Opt-in history records once and restores the correct span. Audio respects source order and readings. Anki snapshots the right entry, deck, fields, context, audio and screenshot. Test duplicate, offline, timeout, retry and concurrent saves against disposable services/decks. | `test_anki`, `test_anki_gui`, `test_audio_repository`, `test_custom_model_ui`, `test_history`, `test_local_translation`, `test_lookup_audio`, `test_lookup_history`, `test_online_audio`, `test_translation_models`, `test_translation_server`, `test_translation_stream`, `test_yomitan_audio` |
| Packaging and native integration | Windows EXE, macOS Apple silicon and Intel DMGs. Exercise permissions, tray/menu bar, login startup, update checking, model setup, offline restart, font/licence bundling and preserving data on reinstall. Track existing Linux/Flatpak workflows and smoke-test their supported behavior separately. | `test_app_updates`, `test_logger`, `test_macos_support`, `test_macos_tray`, `test_optional_runtimes`, `test_packaging`, `test_packaging_helpers`, `test_startup`, `test_windows_uninstall` |

## Visual and performance evidence

- **Visual fixtures.** Capture English Wiktionary `run` with nested senses and examples, Turkish TDK `kitap`, Turkish Wiktionary `yazmak`, a Japanese entry with ruby/pitch and vertical OCR, and a vowelled Arabic entry with LTR and RTL senses. Both sense numbers must be visible without horizontal scrolling. Include a long entry, empty result, multiple dictionaries and a saved custom theme. Capture hover, full preview, pinned and Search at identical widths, font files, palettes and scale.
- **Visual acceptance.** Diff paired images on the same OS. Measure window bounds, headline, definition and example left/right edges, wrap points, scroll anchor and action hit boxes. For matched fonts and scale, start with a two-logical-pixel tolerance for anchor positions. Review glyph antialiasing separately. Require all text and controls to remain reachable, no additional preview indentation, muted sense numbers, and inline examples when enabled in pinned entries. Review narrow windows, 100/125/150/200% Windows scale, Retina and mixed-DPI monitor edges. Keep an image pair and reason for each accepted deviation.
- **Performance.** Use identical dictionaries, settings and hardware. Measure shortcut event to first painted input, last keystroke to correct suggestions, selected text to definition, OCR frame to preview, pin to first full entry, import throughput, peak memory and idle CPU/RAM. Time acquisition, IPC, lookup, layout and paint separately. Use the existing `WORDCEL_TIMING=1` stages and add paint markers to the harness. Run at least ten fresh process launches and fifty warm interactions per common case, alternating builds. Report cold median/range, warm median/p95 and raw samples. Track empty Search and an ambiguous reverse query separately. Retest regressions outside repeated-reference variance before making a speed claim.
- **Gate each milestone.** Run affected reference tests, Rust unit/integration tests where Rust is present, web DOM/action tests and the paired fixtures. On a replacement candidate rerun the full reference suite, candidate suite, native interactions, installed builds and data migration round trip. Keep per-scenario results with commit, OS, inputs and reproduction steps. Mark mocked, real-provider and physical-desktop runs separately. Restore the reference build using the original data copy if the candidate corrupts state, loses a workflow or regresses latency.
