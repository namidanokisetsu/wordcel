# Using Wordcel

[Download](https://github.com/namidanokisetsu/wordcel/releases) · [Supported languages](LANGUAGES.md)

Having trouble? See [Troubleshooting](#troubleshooting).

## Get started

Choose your profile language in **Quick Setup**. Wordcel activates the bundled
Wiktionary for Turkish or Japanese. Use **Dictionaries > Import ZIPs…** to select
one or more Yomitan dictionary archives. Set dictionary order in **Dictionaries**
for each profile. For Turkish, choose the OCR model in **Screen OCR**.

For Turkdict's ranked English lookup and related entries, place the matching
release's `reverse-en-tr-v1.sqlite.gz` (decompressed as `turkdict-reverse.sqlite`)
and `related-entries.json` (renamed `turkdict-related.json`) in Wordcel's
`dictionaries` data directory. Update both files with the dictionary release.

## Look up words

Open **Search** from the tray or menu bar and type or paste a word. To look up
selected text in another app, press **Ctrl+Shift+D** on Windows or
**Cmd+Shift+D** on macOS. Change or disable the binding in **Shortcuts**. If Search
finds no match, choose **Search other profiles** to check their dictionaries.

For text in a game, image or video, hold **Shift** and point at a word.
Point at the first character of Japanese or Chinese words. The lookup follows
changing text by default. For one screenshot per hold, choose **Keep one
screenshot per hold** in **Screen OCR > Scan options**.

Click while holding **Shift** to pin the popup and read the full definitions.
Press **Escape** to close it. Select text and use the **Search** shortcut for a
nested lookup. In non-Japanese results, you can also right-click the selection
and choose **Look up**. **Back** restores the earlier result, scroll position
and selection. Open kanji details from the kanji cards.

For subtitles, enable **Hover scan** in the tray menu, select an area, then
hover over words. Use **Copy hover area** from the tray or assign it a shortcut
in **Shortcuts** to copy the current text in that area. For a one-off area,
choose **Grab text** and drag over it. In **Screen OCR**, enable **Copy text
from the hover area automatically** to copy each stable change in that area.

Click the tray/menu-bar icon to open Search; right-click for the menu.
Closing Search leaves Wordcel running. Choose **Quit** in the menu to exit.

## Listen to results

Right-click a word, definition, example or selection and choose **Read aloud**.
Tab to a block and press **Enter** or **Space** to play. In Japanese results,
you can also click the text to play or stop. Choose a voice in **Audio**.

In **Audio**, choose **Open audio database**, set the volume, and pick a voice.
Wordcel searches all sources in the database and uses speech when it finds no
matching word and reading. **Preferred recording source** sets which source
Wordcel checks first. Turkish profiles use **EMA Lightning** by default when
available. Choose **System default** to use the operating system's voice.

## Essential settings

Use **Active profile** in Settings to switch profiles. Changes save automatically.

| Setting | Where |
| --- | --- |
| OCR model, hover-area copying and OCR startup | **Screen OCR** |
| Keyboard and mouse shortcuts, and selection in Japanese results | **Shortcuts** |
| Import one or more ZIPs, remove dictionaries, or check their sizes | **Dictionaries** |
| Theme, text size and cursor grace area | **Popup** |
| Recording database and voice | **Audio** |
| Start at login | Bottom of **Settings** |
| Dictionary backups | **Dictionaries > Backup and restore** |

Popups stay open when the cursor leaves unless you enable **Close popup when
cursor leaves**. Set **Cursor grace area** under **Advanced**.
Turn on **Show parts of speech** to see grammar labels beside the entries they describe.
Choose **Dictionary layout** in **Popup** to see dictionaries in a list or
switch between them with tabs along the bottom.

## Popup CSS

Choose **Popup > Advanced > Open popup.css** to override the popup’s
appearance. Save your changes, then return to Settings. Use `body.preview` for the hover preview,
`body.from-hover:not(.preview)` for the pinned popup, and
`body:not(.from-hover)` for Search. Back restores the previous lookup in the
current popup or Search layout.

```css
/* Hide parts of speech while keeping the definitions. */
article .dictionary .part-of-speech { display: none; }

/* Set font sizes for this profile. */
:root { --body-size: 17px; --heading-size: 23px; }
article { line-height: 1.45; }

/* Show the captured sentence in pinned results. */
:root { --captured-sentence: block; }

/* Show one example in each example group. */
article .example-item:nth-child(n+2 of .example-item) { display: none; }

/* Style a single dictionary by its imported title. */
article .dictionary[data-dictionary="wty-ja-en"] { color: #b9d8ff; }
```

Other selectors include `.headword`, `.entry-senses`, `.sense`,
`.grammar-label`, `.example-original`, and `.example-translation`.
Style the tab layout with `.lookup-frame.with-dictionary-tabs`, `.dictionary-tabs`
and `.lookup-entries`.
The stock stylesheet shows the first headword and dictionary and up to three
top-level meanings in previews. Pinned results show supplied examples inline.

## Troubleshooting

**Screen lookup does nothing:** check **Shortcuts > Hold to scan**.
For Turkish, check **Screen OCR > OCR model**. Windows OCR
requires the relevant Windows language pack. Manual Search works without OCR.

**macOS won't open Wordcel:** move it from the DMG to **Applications**, then use
**System Settings > Privacy & Security > Open Anyway** if blocked.
[Apple's instructions](https://support.apple.com/en-us/102445).

**macOS scanning or shortcuts fail:** enable these permissions in
**System Settings > Privacy & Security**, then quit and reopen Wordcel:

| Permission | Needed for |
| --- | --- |
| Screen Recording / Screen & System Audio Recording | Capture |
| Input Monitoring | Scan keys, mouse buttons and shortcuts |
| Accessibility | Scan controls and copying selected text |

If needed, toggle the permission or remove and re-add Wordcel. Source runs need
permissions for the launching terminal or app. Manual Search needs none.

[Report an issue](https://github.com/namidanokisetsu/wordcel/issues/new) with your
Wordcel version, operating system, steps to reproduce, and what you expected
versus what happened.
