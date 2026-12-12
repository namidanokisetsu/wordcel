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

## Implementation sequence

| Milestone | Work and review evidence |
| --- | --- |
| 1. Capture the reference | For each supported command, setting, provider and window, map its entry point to an existing test or named manual scenario. Include the features below, the [language table](LANGUAGES.md), [user guide](USER_GUIDE.md) and [development contracts](DEVELOPMENT.md). Capture Qt fixtures and timings from the pinned SHA. Use temporary profiles, redistributable dictionary fragments and synthetic screenshots. Record pack revision, fonts, platform, DPI and output. |
| 2. First runnable Wordcel slice | A Rust desktop host opens one bundled HTML popup. Feed it a versioned result from the current engine over local IPC. First drive the same English and Turkish words through real manual Search. Add a Japanese hover result and Arabic RTL entry before choosing the host. Exercise preview, pin, select, Back, resize and dismissal. Compare against the actual Qt windows. Test WebView2 on Windows and WKWebView on macOS, with a retained view and after a cold launch. Decide whether this is already enough to deliver customization. |
| 3. Editable templates | Define headwords/readings, dictionary/source identity, nested senses, examples, grammar, media, writing direction and named actions. Keep original entry IDs and source spans outside display HTML. Ship a Qt-matching preset first. A user can duplicate, edit, preview, switch and reset a preset per profile. Render imported dictionary text as data. Bind recognized actions in the host, keep credentials outside templates, block unexpected navigation and recover from an invalid template. Verify keyboard interaction, selection, wrapping and scroll restoration with the default and an edited preset. |
| 4. Port lookup and data | Read copies of existing SQLite packs. Shadow the Python engine on the same queries and diff ordered results before switching readers. Port import and indexes separately. Reuse prepared data and isolate writes. Promote one language path at a time. Explicitly record any Python provider still shipped, its lifecycle, packaging and offline requirements. |
| 5. Port native input and remaining features | Move the shortcut, capture and popup state machines, then profiles/settings, lookup integrations and remaining windows. Keep one owner for each hook, worker and write queue. Run matched native workflows on each platform as soon as a feature lands. A Rust host that still calls Python is an intermediate milestone. |
| 6. Package and evaluate | Build side-by-side developer packages with separate app IDs, single-instance keys, caches, settings, updates and startup registration. Rehearse upgrade, interruption, rollback and old-version reopening using copied data. Publish the evidence per platform and obtain hands-on acceptance before considering a default switch or release. |

## Functional acceptance matrix

Use the test families named below as starting points. For every current test, record its corresponding candidate test, a documented platform limitation, or the open case that still needs a test. Keep failures and untested combinations visible. Passing the Python suite establishes the reference only.

| Surface | Required scenarios and comparisons | Existing test families under `tests/` |
| --- | --- | --- |
| Search, shortcuts and lifecycle | Same shortcut for empty Search and selected text. Include clipboard restoration, slow selection arriving after typing, IME composition, rapid edits, stale suggestions, disabled shortcuts, OCR-only mode, tray reopen, second instance and quit. Assert the visible query, focus and last result. | `test_lookup_shortcuts`, `test_text_capture`, `test_quick_lookup`, `test_lookup_session`, `test_single_instance` |
| Dictionaries and direction | Import old and new Yomitan packs with media, forms, frequency, pitch and kanji. Change order/enabled state. Cancel, retry, remove and interrupt an import. Compare exact ordered entry IDs, dictionary names, readings, source spans and media references. Exercise both directions inside one profile, including ambiguous words, missing packs and no match. | `test_dictionary_library`, `test_dictionary_import_jobs`, `test_dictionary_media`, `test_library_refresh`, `test_language_profiles` |
| Language behavior | Japanese deconjugation, pointed-character lookup, ruby, pitch and vertical text. Turkish dotted/dotless I, suffixes, ranked lemmas and reverse English queries offline. Arabic vowels, spelling distinctions, mixed RTL/LTR and optional morphology fallback. Exercise installed and absent resources for other supported language paths. | `test_japanese_library`, `test_reading_variants`, `test_turkish_ranking`, `test_turkish_morphology`, `test_arabic_support`, `test_morphology` |
| Popup and navigation | Compact hover, full preview, pinned and Search. Pin freezes results. Preserve content, selection, visible text anchor, scroll and geometry on disclosure, translation, Back, nested lookup, resizing and late results. Check audio/Anki buttons, shortcuts, zoom/font sizes, keyboard traversal and cursor-leave preference. | `test_preview_senses`, `test_dictionary_presentation`, `test_selection`, `test_section_scroll`, `test_popup_placement`, `test_popup_shortcuts` |
| OCR and global input | Replay controlled OCR results first, then test each shipped capture/provider path on its actual OS. Cover game/video-like windows, frozen frames, popup exclusion, region and passage scans, copy-area, cancellation, fullscreen, focus, permission denial and stale frames after a profile change. Compare context, word spans, orientation and coordinate transforms. | `test_unified_ocr`, `test_native_capture_workflow`, `test_window_focus`, `test_region_capture`, `test_macos_input`, `test_macos_permissions` |
| Profiles, setup and storage | Select a profile in Settings and verify immediate activation. Reopen to check persistence. Preserve explicit theme/font choices, disabled options, shared packs and credentials. Cover first run, resets, simultaneous jobs, interrupted downloads, verification, archive restore and setup dismissal. | `test_named_profiles`, `test_profile_preferences`, `test_profile_themes`, `test_resource_jobs`, `test_resource_bundle`, `test_first_run` |
| Translation, history, audio and Anki | Test offline translation after setup, cancellation and stale responses. Opt-in history records once and restores the correct span. Audio respects source order and readings. Anki snapshots the right entry, deck, fields, context, audio and screenshot. Test duplicate, offline, timeout, retry and concurrent saves against disposable services/decks. | `test_translation_stream`, `test_local_translation`, `test_lookup_history`, `test_lookup_audio`, `test_anki_gui`, `test_anki` |
| Packaging and native integration | Windows EXE, macOS Apple silicon and Intel DMGs. Exercise permissions, tray/menu bar, login startup, update checking, model setup, offline restart, font/licence bundling and preserving data on reinstall. Track existing Linux/Flatpak workflows and smoke-test their supported behavior separately. | `test_packaging`, `test_app_updates`, `test_windows_uninstall`, `test_optional_runtimes`, `test_macos_support`, `test_startup` |

## Visual and performance evidence

- **Visual fixtures.** Capture English Wiktionary `run` with nested senses and examples, Turkish TDK `kitap`, Turkish Wiktionary `yazmak`, a Japanese entry with ruby/pitch and vertical OCR, and a vowelled Arabic entry with LTR and RTL senses. Both sense numbers must be visible without horizontal scrolling. Include a long entry, empty result, multiple dictionaries and a saved custom theme. Capture hover, full preview, pinned and Search at identical widths, font files, palettes and scale.
- **Visual acceptance.** Diff paired images on the same OS. Measure window bounds, headline, definition and example left/right edges, wrap points, scroll anchor and action hit boxes. For matched fonts and scale, start with a two-logical-pixel tolerance for anchor positions. Review glyph antialiasing separately. Require all text and controls to remain reachable, no additional preview indentation, muted sense numbers, and inline examples when enabled in pinned entries. Review narrow windows, 100/125/150/200% Windows scale, Retina and mixed-DPI monitor edges. Keep an image pair and reason for each accepted deviation.
- **Performance.** Use identical dictionaries, settings and hardware. Measure shortcut event to first painted input, last keystroke to correct suggestions, selected text to definition, OCR frame to preview, pin to first full entry, import throughput, peak memory and idle CPU/RAM. Time acquisition, IPC, lookup, layout and paint separately. Use the existing `WORDCEL_TIMING=1` stages and add paint markers to the harness. Run at least ten fresh process launches and fifty warm interactions per common case, alternating builds. Report cold median/range, warm median/p95 and raw samples. Track empty Search and an ambiguous reverse query separately. Retest regressions outside repeated-reference variance before making a speed claim.
- **Gate each milestone.** Run affected reference tests, Rust unit/integration tests where Rust is present, web DOM/action tests and the paired fixtures. On a replacement candidate rerun the full reference suite, candidate suite, native interactions, installed builds and data migration round trip. Keep per-scenario results with commit, OS, inputs and reproduction steps. Mark mocked, real-provider and physical-desktop runs separately. Restore the reference build using the original data copy if the candidate corrupts state, loses a workflow or regresses latency.
