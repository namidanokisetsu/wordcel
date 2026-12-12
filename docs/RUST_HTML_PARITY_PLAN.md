# Rust and HTML parity plan

The reference is Wordcel [`d3a356e`](https://github.com/namidanokisetsu/wordcel/commit/d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43). Develop on `experiment/rust-html-parity`. Keep the Python/Qt build runnable at each milestone. Record the reference SHA on comparison artifacts and bring subsequent fixes on main into the parity cases.

## First decision

| What the user wants | Smallest experiment that answers it |
| --- | --- |
| A Wordcel-looking Japanese popup on Windows | Apply the [Chibipop preset](../experiments/chibipop/popup.css) in Popup Studio. Test it on a real reading session before starting a port. |
| Wordcel's language profiles and lookup with editable layouts | Keep Wordcel's engine and render the same results in a Rust-hosted web view. Measure the shortcut and hover paths including IPC and painting. |
| A standalone Rust Wordcel | Move subsystems one at a time after the web view passes visual and native interaction tests. Compare each replacement with the Python implementation on identical inputs. |

Chibipop already supplies Japanese OCR lookup, dictionary search, selected-text lookup, Anki and a Windows Rust/Tauri/Svelte popup with HTML/CSS/JS customization. Its Linux popup has a separate renderer. Its documented platforms are Windows and Linux. A theme can reorder existing controls and style dictionary content. Turkish word-form analysis, bidirectional profile lookup, Wordcel data compatibility and a macOS app require implementation and tests. Consult the live implementation for popup measurement, focus, custom assets and action dispatch. Keep Wordcel's lookup contracts as the reference for results. [Chibipop at the inspected revision](https://github.com/stellarie/chibipop/tree/13c3139026e67c9c1137b488f572d05c33b5f049) · [Windows popup](https://github.com/stellarie/chibipop/blob/13c3139026e67c9c1137b488f572d05c33b5f049/crates/chibipop-windows/ui/src/PopupApp.svelte)

### Try the reference preset

In the Windows app select the **Custom** popup theme, paste the preset into Popup Studio's **CSS** tab and use **Save & Apply**. Start with the stock HTML so readings, drill-down, selection, Anki and the contextual buttons remain available. The file sets the dark palette, type sizes, flat plain-sense layout and bottom action row. The popup uses the fonts installed on that machine. Chibipop still controls which words it finds and which actions it offers.

The [renderer check](../experiments/chibipop/renderer-check.ts) runs the upstream Svelte popup with fixture payloads and a mocked native bridge. To reproduce it in a disposable checkout of the linked revision:

1. In `crates/chibipop-windows/ui`, install with `pnpm install --frozen-lockfile`. Copy the experiment's CSS and TypeScript files to `src/`. In the checkout's `popup.html`, change the entry from `/src/popup-main.ts` to `/src/renderer-check.ts`.
2. Run `pnpm check` and `pnpm build`. Serve `dist` locally with `python -m http.server 8760 --bind 127.0.0.1 --directory dist`.
3. Open `http://127.0.0.1:8760/popup.html?word=日本` in Chromium. Repeat for `run` and `kitap`, then repeat all three with `&default`. The page sets `document.documentElement.dataset.result` to `pass` after checking content and action dispatch. The custom cases also check computed styles and footer placement. English and Turkish are rendering fixtures. Live lookup quality, pinning and focus need the native app.

### Run the Wordcel web popup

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
| Japanese, Arabic and remaining languages | Python handles dictionary reads, spelling variants, prefix lookup, deconjugation and optional analysis as applicable. |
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

## Decision after the trial

If the Chibipop preset covers the intended Windows Japanese workflow, it is ready for that user to try independently. If editable layouts are the main gain, ship the Wordcel web presentation milestone only after it passes parity. Continue the full Rust port when measurements or deployment results justify the next subsystem. Keep open visual, functional, performance and platform differences on the experiment branch until reviewed.
