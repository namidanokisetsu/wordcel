import base64
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from PIL import Image
from PyQt6.QtCore import QSettings
from PyQt6.QtWidgets import QApplication

from fixtures import create_library
from trial_engine import PopupLookup, _images, profile_menu
from wordcel.dictionary.media import resolve_image
from wordcel.dictionary.search import SearchEngine


class TrialEngineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.packs = root / "packs"
        create_library(self.packs)
        self.settings_path = root / "profiles.ini"
        self.settings = QSettings(str(self.settings_path), QSettings.Format.IniFormat)
        self.engine = SearchEngine(self.packs)
        self.addCleanup(self.engine.close)
        models = patch("trial_engine.model_available", return_value=False)
        self.models = models.start()
        self.addCleanup(models.stop)
        self.worker = PopupLookup(self.engine, self.settings)

    def lookup(self, identity, text="kitap", preview=False):
        return self.worker.lookup(dict(language=identity, text=text, offset=0, id=1, preview=preview))

    def test_legacy_and_fixture_profiles_use_separate_defaults(self):
        self.settings.setValue("profile", "de")
        self.settings.setValue("removed_profiles", ["ar"])
        names, selected = profile_menu(self.engine, self.settings, None, installed=True)
        self.assertIn("de", names)
        self.assertNotIn("ar", names)
        self.assertEqual(selected, "de")
        names, selected = profile_menu(self.engine, self.settings, None, installed=False)
        self.assertIn("ar", names)
        self.assertEqual(selected, "tr")
        self.assertFalse(self.settings.contains("profiles_version"))

    def test_browser_owns_font_loading_and_honors_explicit_family(self):
        self.settings.setValue("profiles/tr/font_family", "Custom Sans")
        with patch("wordcel.gui.typography.register_fonts", side_effect=AssertionError("Qt loaded fonts")):
            for identity, expected in (("ja", "Noto Sans JP"), ("ar", "Noto Naskh Arabic"), ("tr", "Custom Sans")):
                self.worker.select(identity)
                self.assertEqual(self.worker.appearance["font"], expected)

    def test_selected_text_and_keyboard_back_follow_each_profile(self):
        self.settings.setValue("profiles/tr/selection_lookup", True)
        self.settings.setValue("profiles/tr/popup/back_shortcut", "Alt+Left")
        for profile in ("tr", "ja"):
            result = self.lookup(profile, "kitap" if profile == "tr" else "日本")
            self.assertEqual(result["backShortcut"], ["left", False, False, True, False] if profile == "tr" else None)
            self.assertEqual(result["selectionLookup"], profile == "tr")

    def test_named_profiles_apply_order_disabled_appearance_and_render_settings_read_only(self):
        ids = {meta["title"]: meta["resource_id"] for _, meta, _ in self.engine.library.packs}
        order = [ids["Turkish Wiktionary"], ids["TDK"]]
        for identity in ("travel", "reading"):
            self.settings.setValue(f"profiles/{identity}/language", "tr")
            self.settings.setValue(f"profiles/{identity}/name", identity.title())
            self.settings.setValue(f"profiles/{identity}/dictionaries/order", order)
        self.settings.setValue("profile", "reading")
        self.settings.setValue("profile_order", ["reading", "travel"])
        self.settings.setValue("profiles/reading/collapsed_dictionaries", [ids["TDK"]])
        self.settings.setValue("profiles/reading/compact_preview", False)
        self.settings.setValue("profiles/reading/pinned_grammar", True)
        self.settings.setValue("profiles/reading/font_size_definitions", 19)
        self.settings.setValue("profiles/travel/dictionaries/disabled", [ids["Turkish Wiktionary"]])
        self.settings.setValue("profiles/travel/parts_of_speech", False)
        self.settings.setValue("profiles/travel/target", "de")
        self.settings.setValue("profiles/travel/anki/api_key", "test-secret")
        self.settings.sync()
        settings_before = self.settings_path.read_bytes()
        packs_before = {p.name: p.read_bytes() for p in self.packs.iterdir() if p.is_file()}

        names, selected = profile_menu(self.engine, self.settings, None, installed=True)
        self.assertEqual(list(names.items()), [("reading", "Reading"), ("travel", "Travel")])
        self.assertEqual(selected, "reading")
        with self.assertRaisesRegex(ValueError, "Unknown installed profile"):
            profile_menu(self.engine, self.settings, "tr", installed=True)

        result = self.lookup(selected, preview=True)
        self.assertEqual([entry["source"] for entry in result["entries"]], ["Turkish Wiktionary", "TDK"])
        self.assertEqual(result["appearance"]["bodySize"], 19)
        self.assertEqual(result["full"].count("metadata grammar-label"), 2)
        self.assertNotIn("metadata grammar-label", result["preview"])
        self.assertEqual(result["preview"].count('class="dictionary"'), 2)
        self.assertRegex(result["full"], r'data-dictionary="TDK".*?<details><summary')
        self.assertIn("Ciltli", result["full"])
        self.assertIn("anchor", result)

        result = self.lookup("travel")
        self.assertEqual([entry["source"] for entry in result["entries"]], ["TDK"])
        self.assertEqual((result["source"], result["target"]), ("tr", "de"))
        self.assertNotIn('class="part-of-speech"', result["full"])
        self.assertNotIn("test-secret", json.dumps(result))
        self.lookup("travel")
        self.assertEqual(self.models.call_count, 2)
        self.assertEqual(len(self.lookup("reading")["entries"]), 2)
        self.assertEqual(self.settings_path.read_bytes(), settings_before)
        self.assertEqual({p.name: p.read_bytes() for p in self.packs.iterdir() if p.is_file()}, packs_before)

    def test_only_declared_archive_images_reach_webview(self):
        result = self.lookup("tr", "resim")
        [(uri, data)] = result["images"].items()
        self.assertIn(f'src="{uri}"', result["full"])
        header, encoded = data.split(",", 1)
        self.assertEqual(header, "data:image/png;base64")
        with Image.open(BytesIO(base64.b64decode(encoded, validate=True))) as image:
            self.assertEqual((image.format, image.size), ("PNG", (48, 32)))
        library = self.engine.library
        image_path = resolve_image(self.packs, uri)
        entries = self.engine.search("resim", foreign="tr").entries
        self.assertEqual(_images(library, self.engine.search("yazmak", foreign="tr").entries, result["full"]), {})
        undeclared = image_path.with_name("0" * 64 + ".png")
        undeclared.write_bytes(image_path.read_bytes())
        self.assertEqual(_images(library, entries, result["full"].replace(image_path.name, undeclared.name)), {})
        for html in ('<img src="file:///private.png">', '<img src="https://invalid/img">',
                     '<img src="wordcel-image:/../outside.png">'):
            self.assertEqual(_images(library, entries, html), {})
        image_path.write_bytes(b"broken")
        self.assertEqual(self.lookup("tr", "resim")["images"], {})
        image_path.unlink()
        self.assertEqual(self.lookup("tr", "resim")["images"], {})


if __name__ == "__main__":
    unittest.main()
