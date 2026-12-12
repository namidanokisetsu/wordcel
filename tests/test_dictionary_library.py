import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import Mock, patch
import zipfile

from wordcel.dictionary.library import Library, folded, import_yomitan, remove_dictionary, save_preferences
from wordcel.dictionary.search import SearchEngine


class LibraryTests(unittest.TestCase):
    def test_arabic_future_prefix_requires_dictionary_verbs_without_loading_models(self):
        self.pack("Arabic", [self.row("كتب", ["write"], "كَتَبَ", "v"),
                             self.row("أكتب", ["dictate"], "أَكْتَبَ", "v"),
                             self.row("أكتب", [["كتب", ["first-person"]]], rules="v"),
                             self.row("يكتبون", [["كتب", ["plural"]]], rules="v"),
                             self.row("يد", ["hand"], rules="n"),
                             self.row("سيارة", ["car"], rules="n")], language="ar")
        engine = SearchEngine(self.directory)
        try:
            with patch.object(engine, "_lemma_lookup", side_effect=AssertionError("Dictionary first")):
                for text in ("سيكتبون", "فسأكتب", "وسأكتب", "سَيَكْتُبُونَ"):
                    result = engine.search(text, source="ar", morphology=True)
                    self.assertEqual([entry.term for entry in result.entries], ["كتب"])
                    self.assertEqual(result.entries[0].inflection[0], "future")
                    self.assertEqual(result.matched_length, len(text))
                self.assertEqual(engine.search("سيارة", source="ar").entries[0].term, "سيارة")
            self.assertFalse(engine.search("سيد", source="ar").entries)
            self.assertFalse(engine.search("فسيد", source="ar").entries)
        finally:
            engine.close()

    def test_arabic_forms_keep_parts_of_speech_readings_and_terminal_headwords(self):
        self.pack("Arabic", [self.row("علم", ["knowledge"], "عِلْم", "n"),
                             self.row("علم", ["know"], "عَلِمَ", "v"),
                             self.row("كتب", ["write"], "كَتَبَ", "v"),
                             self.row("كتاب", ["book"], "كِتَاب", "n"),
                             self.row("العلم", [["علم", ["definite singular"]]], "الْعِلْم", "n"),
                             self.row("يكتبون", [["كتب", ["plural indicative active"]]], "يَكْتُبُونَ", "v"),
                             self.row("يكتبون", [["كتب", ["plural indicative passive"]]], "يُكْتَبُونَ", "v"),
                             self.row("كتب", [["كتاب", ["plural indefinite"]]], "كُتُب", "n"),
                             self.row("الكتب", [["كتب", ["definite plural"]]], "الْكُتُب", "n")], language="ar")
        self.library = Library(self.directory)
        self.assertEqual([(e.term, e.reading) for e in self.library.lookup("العلم", "ar")], [("علم", "عِلْم")])
        self.assertEqual([e.term for e in self.library.lookup("يكتبون", "ar")], ["كتب"])
        self.assertEqual([e.term for e in self.library.lookup("يَكْتُبُونَ", "ar")], ["كتب"])
        self.assertEqual(self.library.lookup("يَكْتُبُونَ", "ar")[0].inflection, ("plural indicative active",))
        self.assertEqual(self.library.lookup("يكتبون", "ar")[0].inflection,
                         ("plural indicative active OR plural indicative passive",))
        self.assertEqual([e.term for e in self.library.lookup("كُتُب", "ar")], ["كتاب"])
        self.assertEqual([e.term for e in self.library.lookup("كتب", "ar")], ["كتب", "كتاب"])
        self.assertEqual(self.library.lookup("الكتب", "ar")[0].inflection,
                         ("definite plural", "plural indefinite"))

    def test_legacy_arabic_packs_stay_readable_and_explicit_reimport_adds_form_metadata(self):
        import sqlite3
        path = self.pack("Arabic", [self.row("علم", ["knowledge"], "عِلْم", "n"),
                                    self.row("علم", ["know"], "عَلِمَ", "v"),
                                    self.row("العلم", [["علم", ["definite singular"]]], "الْعِلْم", "n")], language="ar")
        with sqlite3.connect(path) as db:
            db.execute("DROP INDEX form_reading_key")
            db.execute("ALTER TABLE forms DROP COLUMN reading_key")
            db.execute("ALTER TABLE forms DROP COLUMN rules")
            db.execute("DELETE FROM metadata WHERE key='form_metadata_version'")
        db.close()
        self.library = Library(self.directory)
        self.assertEqual([e.reading for e in self.library.lookup("العلم", "ar")], ["عِلْم"])
        self.assertFalse(self.library.errors)
        import_yomitan(self.root / "Arabic1.zip", self.directory)
        self.library.refresh()
        self.assertEqual([e.reading for e in self.library.lookup("الْعِلْم", "ar")], ["عِلْم"])

    def test_arabic_vocalization_recovery_preserves_exact_readings_letters_and_offsets(self):
        self.pack("Arabic", [self.row("كتاب", ["book"], "كِتَاب"),
                             self.row("كتب", ["wrote"], "كَتَبَ"),
                             self.row("أكل", ["ate"]), self.row("على", ["on"]),
                             self.row("كتبوا", [["كتب", ["plural"]]])], language="ar")
        engine = SearchEngine(self.directory)
        try:
            with patch.object(engine, "_lemma_lookup", side_effect=AssertionError("Dictionary first")):
                for text, expected in (("كِـتاب", "كتاب"), ("كـتاب", "كتاب"),
                                       ("كَتَبُوا", "كتب")):
                    original = "١٢، " + text + "."
                    result = engine.search(text, source="ar", morphology=True,
                                           context=(original, 4, 4 + len(text)))
                    self.assertEqual(result.entries[0].term, expected)
                    self.assertIn("spelling", result.entries[0].route)
                    self.assertEqual((result.text, result.matched_length), (text, len(text)))
                self.assertEqual(engine.search("كِتَاب", source="ar").entries[0].route, "exact")
            # The supplied vowels mean "books", not the attested verb "wrote".
            # Without a noun/form entry, vocalization recovery must not invent it.
            self.assertFalse(engine.search("كُتُب", source="ar").entries)
            for text in ("اكل", "علي", "والكتاب", "الكتاب"):
                self.assertFalse(engine.search(text, source="ar").entries)
        finally:
            engine.close()

    def test_unspaced_prefix_budget_is_configurable_and_does_not_cross_punctuation(self):
        word = "中" * 28
        self.pack("Chinese", [self.row(word, ["long headword"]), self.row("中文", ["Chinese"]),
                              self.row("中文。", ["punctuated entry"])], language="zh")
        engine = SearchEngine(self.directory)
        try:
            self.assertEqual(engine.search(word + "人", source="zh", max_lookup_length=30).matched_length, 28)
            self.assertFalse(engine.search(word + "人", source="zh", max_lookup_length=25).entries)
            self.assertEqual(engine.search("中文。人", source="zh").entries[0].term, "中文")
            self.assertFalse(engine.search("中。文", source="zh").entries)
        finally:
            engine.close()

    def test_han_detection_respects_pair_and_keeps_dictionary_languages_separate(self):
        for language in ("ja", "cmn", "zh", "yue", "zh-hant"):
            self.pack(language, [self.row("中文", [language])], language=language)
        engine = SearchEngine(self.directory)
        try:
            for language in ("ja", "cmn", "zh", "yue", "zh-hant"):
                result = engine.search("中文", foreign=language, pair=(language, "en"))
                self.assertEqual((result.source, result.entries[0].language), (language, language))
            self.assertEqual(engine.detect("中文", "cmn"), "cmn")
            self.assertEqual(engine.detect("かな中文", "cmn"), "ja")
        finally:
            engine.close()

    def test_manual_japanese_search_accepts_scripts_and_romaji(self):
        self.pack("Japanese", [self.row("猫", ["cat"], "ねこ"),
                               self.row("食べる", ["eat"], "たべる", "v1"),
                               self.row("東京", ["capital city"], "とうきょう"),
                               self.row("コーヒー", ["coffee"]),
                               self.row("新聞", ["newspaper"], "しんぶん"),
                               self.row("信用", ["trust"], "しんよう")], "ja")
        engine = SearchEngine(self.directory)
        try:
            cases = (("猫", "猫"), ("ねこ", "猫"), ("ネコ", "猫"), ("ﾈｺ", "猫"),
                     ("neko", "猫"), ("NEKO", "猫"), ("ｎｅｋｏ", "猫"),
                     ("tabemashita", "食べる"), ("食べmashita", "食べる"),
                     ("Tōkyō", "東京"), ("toukyou", "東京"),
                     ("kōhī", "コーヒー"), ("koohii", "コーヒー"), ("ko-hi-", "コーヒー"),
                     ("shinbun", "新聞"), ("sinbun", "新聞"), ("shin’you", "信用"))
            for text, expected in cases:
                with self.subTest(text=text):
                    result = engine.search(text, foreign="ja", pair=("ja", "en"), romaji=True)
                    self.assertEqual([e.term for e in result.entries], [expected])
                    self.assertEqual(result.text, text)
                    self.assertEqual(result.matched_length, len(text))
                    self.assertEqual((result.source, result.target), ("ja", "en"))
            self.assertFalse(engine.search("neko", source="ja").entries)
            self.assertFalse(engine.search("neko", source="en", romaji=True).entries)
            self.assertFalse(engine.search("neko", foreign="tr", romaji=True).entries)
        finally:
            engine.close()

    def test_romaji_keeps_english_results_and_rejects_partial_readings(self):
        self.pack("Japanese", [self.row("目的", ["sake"]), self.row("酒", ["rice wine"], "さけ"),
                               self.row("差", ["difference"], "さ"), self.row("猫", ["cat"], "ねこ")], "ja")
        engine = SearchEngine(self.directory)
        try:
            result = engine.search("sake", romaji=True)
            self.assertEqual([e.term for e in result.entries], ["目的", "酒"])
            self.assertEqual((result.source, result.target), ("en", "ja"))
            self.assertEqual([e.term for e in engine.search("sake", source="en", romaji=True).entries], ["目的"])
            self.assertFalse(engine.search("sakura", romaji=True).entries)
            self.assertFalse(engine.search("neko xyz", romaji=True).entries)
            self.assertFalse(engine.search("neko").entries)
            self.assertEqual([e.term for e in engine.search("neko", romaji=True).entries], ["猫"])
            self.assertEqual([e.term for e in engine.search("cat", romaji=True).entries], ["猫"])
        finally:
            engine.close()

    def test_romaji_phrase_headwords_and_english_translation_direction(self):
        self.pack("Japanese", [self.row("おはようございます", ["good morning"]),
                               self.row("食べる", ["eat"], "たべる", "v1")], "ja")
        translator = Mock(last_model="fixture")
        translator.translate.return_value = "日本語の訳"
        engine = SearchEngine(self.directory, translator)
        try:
            result = engine.search("ohayou gozaimasu", exact_only=True, romaji=True)
            self.assertEqual([e.term for e in result.entries], ["おはようございます"])
            self.assertEqual(result.matched_length, len(result.text))
            self.assertFalse(engine.search("tabemashita", exact_only=True, romaji=True).entries)
            translator.translate.assert_not_called()
            for text in ("eat", "good morning", "I would like some water"):
                result = engine.search(text, source="en", foreign="ja", pair=("ja", "en"),
                                       target="ja", translate=True, romaji=True)
                self.assertEqual(result.translation, "日本語の訳")
                translator.translate.assert_called_with(text, "en", "ja")
        finally:
            engine.close()

    def test_phrase_check_does_not_use_glosses_morphology_or_cached_word_results(self):
        self.pack("Turkish", [self.row("önünde", ["in front of"])])
        translator = Mock()
        engine = SearchEngine(self.directory, translator=translator)
        try:
            normal = engine.search("in front of", source="en", foreign="tr")
            self.assertEqual(normal.entries[0].term, "önünde")
            with patch.object(engine.library, "reverse", side_effect=AssertionError("Unexpected gloss lookup")), \
                    patch.object(engine.library, "suggest", side_effect=AssertionError("Unexpected suggestions")), \
                    patch.object(engine, "_lemma_lookup", side_effect=AssertionError("Unexpected morphology")):
                exact = engine.search("in front of", source="en", foreign="tr", exact_only=True, morphology=True)
            self.assertFalse(exact.entries)
            self.assertEqual(exact.matched_length, 0)
            translator.translate.assert_not_called()
        finally:
            engine.close()

    def test_phrase_check_keeps_bilingual_entries_in_the_selected_pair(self):
        self.pack("EN-TR", [self.row("as soon as", ["olur olmaz"])], "en", target_language="tr")
        self.pack("EN-JA", [self.row("as soon as", ["するとすぐに"])], "en", target_language="ja")
        engine = SearchEngine(self.directory)
        try:
            for foreign, source in (("tr", "EN-TR"), ("ja", "EN-JA")):
                result = engine.search("as soon as", foreign=foreign, pair=(foreign, "en"), exact_only=True)
                self.assertEqual([entry.source for entry in result.entries], [source])
                self.assertEqual(result.source, "en")
                self.assertEqual(result.target, foreign)
                self.assertEqual(result.matched_length, len("as soon as"))
        finally:
            engine.close()

    def test_english_profile_looks_up_entries_instead_of_reverse_glosses(self):
        self.pack("English", [self.row("cat", ["a feline animal"])], language="en")
        engine = SearchEngine(self.directory)
        try:
            result = engine.search("cat", source="en", foreign="en", pair=("en", "ja"))
            self.assertEqual([entry.term for entry in result.entries], ["cat"])
            self.assertFalse(engine.search("feline", source="en", foreign="en", pair=("en", "ja")).entries)
        finally:
            engine.close()

    def test_remove_dictionary_releases_readers_and_does_not_restore_old_revision(self):
        self.pack("Words", [self.row("eski", ["old"])], revision="1")
        current = self.pack("Words", [self.row("yeni", ["new"])], revision="2")
        other = self.pack("Keep", [self.row("ev", ["house"])])
        self.library = Library(self.directory)
        remove_dictionary(self.directory, current.name, self.library.refresh, threading.Event())
        self.assertEqual(list(self.directory.glob("*.sqlite3")), [other])
        self.assertEqual([meta["title"] for _, meta, _ in self.library.packs], ["Keep"])
        with self.assertRaises(ValueError):
            remove_dictionary(self.directory, "../outside.sqlite3", self.library.refresh, threading.Event())

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.directory = self.root / "library"
        self.library = None

    def tearDown(self):
        if self.library:
            self.library.close()
        self.temp.cleanup()

    def pack(self, name, rows, language="tr", revision="1", target_language=""):
        archive = self.root / (name + revision + ".zip")
        with zipfile.ZipFile(archive, "w") as zf:
            zf.writestr("index.json", json.dumps(dict(title=name, format=3, sourceLanguage=language,
                                                       targetLanguage=target_language, revision=revision)))
            zf.writestr("term_bank_1.json", json.dumps(rows))
        return import_yomitan(archive, self.directory)

    @staticmethod
    def row(term, definitions, reading="", rules=""):
        return [term, reading, "", rules, 0, definitions, -1, ""]

    def test_exact_and_arbitrary_diacritics_and_case(self):
        self.pack("Turkish", [self.row("araç", ["vehicle"]), self.row("oğul", ["son"]),
                              self.row("görüşürüz", ["see you"]), self.row("IŞIK", ["light"])])
        self.pack("Forms", [self.row("oğlum", [["oğul", []]])])
        self.library = Library(self.directory)
        for text, expected in (("arac", "araç"), ("oglum", "oğul"), ("GORUSURUZ", "görüşürüz"), ("ISIK", "IŞIK")):
            with self.subTest(text=text):
                entries = self.library.lookup(text, "tr")
                self.assertEqual(entries[0].term, expected)
        self.assertEqual(self.library.lookup("araç", "tr")[0].route, "exact")
        self.assertEqual(folded("I\u0307ŞIĞI"), "isigi")

    def test_bilingual_headword_lookup_precedes_reverse_gloss_search(self):
        self.pack("EN-TR", [self.row("dip", ["batırmak; daldırmak"])], "en", target_language="tr")
        self.pack("English", [self.row("dip", ["a brief descent"])], "en")
        self.pack("EN-JA", [self.row("dip", ["浸す"])], "en", target_language="ja")
        self.pack("TR-EN", [self.row("dalım", ["dip"]), self.row("ev", ["house"])])
        engine = SearchEngine(self.directory)
        try:
            for source in ("auto", "en"):
                result = engine.search("dip", source=source, foreign="tr", pair=("tr", "en"))
                self.assertEqual([(entry.term, entry.source) for entry in result.entries], [("dip", "EN-TR")])
                self.assertEqual(result.matched_length, 3)
            self.assertEqual(engine.search("house", foreign="tr").entries[0].term, "ev")
            self.assertEqual(engine.search("dip", source="en", foreign="ja").entries[0].source, "EN-JA")
        finally:
            engine.close()

    def test_unspaced_profiles_match_longest_source_prefix_and_keep_offsets(self):
        for language in ("cmn", "zh", "yue"):
            self.pack(language, [self.row("你", ["you"]), self.row("你好", ["hello"]),
                                 self.row("猫", ["cat"])], language=language)
        engine = SearchEngine(self.directory)
        try:
            for language in ("cmn", "zh", "yue"):
                with self.subTest(language=language):
                    result = engine.search("你好猫", source=language, foreign=language)
                    self.assertEqual([entry.term for entry in result.entries], ["你好"])
                    self.assertEqual(result.source, language)
                    self.assertEqual(result.matched_length, 2)
                    self.assertEqual(result.text[:result.matched_length], "你好")
                    tail = engine.search("猫", source=language, foreign=language)
                    self.assertEqual(tail.entries[0].term, "猫")
                    self.assertEqual(tail.matched_length, 1)
        finally:
            engine.close()

    def test_unspaced_prefixes_preserve_thai_marks_and_spaced_words(self):
        self.pack("Thai", [self.row("เก่ง", ["skillful"]), self.row("ก", ["letter"])], language="th")
        self.pack("English", [self.row("cat", ["feline"])], language="en")
        engine = SearchEngine(self.directory)
        try:
            result = engine.search("เก่งมาก", source="th", foreign="th")
            self.assertEqual(result.entries[0].term, "เก่ง")
            self.assertEqual(result.text[:result.matched_length], "เก่ง")
            self.assertFalse(engine.search("ก่ข", source="th", foreign="th").entries)
            self.assertFalse(engine.search("catapult", source="en", foreign="en").entries)
        finally:
            engine.close()

    def test_persian_spelling_variants_reuse_forms_before_models_and_keep_source(self):
        from unittest.mock import patch
        self.pack("Persian", [self.row("کتاب", ["book"]), self.row("رفتن", ["go"]),
                               self.row("میروم", [["رفتن", ["first-person singular present"]]]),
                               self.row("میرفتم", [["رفتن", ["first-person singular imperfect"]]])], language="fa")
        engine = SearchEngine(self.directory)
        try:
            with patch.object(engine, "_lemma_lookup", side_effect=AssertionError("Model must not be needed")):
                for text, expected, route in (("می‌روم", "رفتن", "form spelling"),
                                               ("می‌رفتم", "رفتن", "form spelling"),
                                               ("مي‌روم", "رفتن", "form spelling"),
                                               ("كتاب", "کتاب", "spelling")):
                    with self.subTest(text=text):
                        original = "من " + text + "."
                        context = (original, 3, 3 + len(text))
                        result = engine.search(text, source="fa", foreign="fa", morphology=True, context=context)
                        self.assertEqual((result.entries[0].term, result.entries[0].route), (expected, route))
                        self.assertEqual(result.text, text)
                        self.assertEqual(result.matched_length, len(text))
                        self.assertEqual(original[context[1]:context[2]], result.text)
                        if route == "form spelling":
                            self.assertTrue(result.entries[0].inflection)
            self.pack("Literal", [self.row("می‌روم", ["literal headword"])], language="fa")
            engine.refresh()
            result = engine.search("می‌روم", source="fa", foreign="fa")
            self.assertEqual([(entry.term, entry.route) for entry in result.entries], [("می‌روم", "exact")])
        finally:
            engine.close()

    def test_form_cycles_are_bounded_and_exact_precedes_lemma(self):
        self.pack("Words", [self.row("yaz", ["summer"]), self.row("yazmak", ["write"])])
        self.pack("Forms", [self.row("yaz", [["yazmak", []]]), self.row("yazmak", [["yaz", []]])])
        self.library = Library(self.directory)
        self.assertEqual([e.term for e in self.library.lookup("yaz", "tr")], ["yaz", "yazmak"])

    def test_russian_yo_recovery_reuses_forms_without_merging_exact_spellings(self):
        self.pack("Russian", [self.row("пойти", ["go"]), self.row("все", ["everyone"]),
                              self.row("всё", ["everything"]), self.row("берёза", ["birch"])], language="ru")
        self.pack("Forms", [self.row("пошёл", [["пойти", ["past", "masculine"]]])], language="ru")
        self.library = Library(self.directory)
        entry = self.library.lookup("ПОШЕЛ", "ru")[0]
        self.assertEqual((entry.term, entry.route, entry.inflection),
                         ("пойти", "form spelling", ("past", "masculine")))
        self.assertEqual(self.library.lookup("береза", "ru")[0].term, "берёза")
        self.assertEqual([e.term for e in self.library.lookup("все", "ru")], ["все"])
        self.assertEqual([e.term for e in self.library.lookup("всё", "ru")], ["всё"])
        self.assertFalse(self.library.lookup("пошел", "ru", tolerant=False))
        self.assertFalse(self.library.lookup("пошел", "uk"))
        self.assertFalse(self.library.lookup("е" * 2000, "ru"))

    def test_form_labels_keep_shortest_alternatives_without_homograph_cycles(self):
        self.pack("Russian", [self.row("большой", ["big"]), self.row("великий", ["great"])], language="ru")
        self.pack("Forms", [
            self.row("больших", [["большой", ["accusative plural animate"]],
                                  ["большой", ["genitive plural"]],
                                  ["большой", ["prepositional plural"]]]),
            self.row("большой", [["большой", ["genitive/dative feminine"]],
                                 ["великий", ["comparative"]]]),
            self.row("великий", [["большой", ["cycle"]]])], language="ru")
        self.library = Library(self.directory)
        entries = {e.term: e for e in self.library.lookup("больших", "ru")}
        self.assertEqual(entries["большой"].inflection,
                         ("accusative plural animate OR genitive plural OR prepositional plural",))
        self.assertEqual(entries["великий"].inflection,
                         ("accusative plural animate · comparative OR genitive plural · comparative OR "
                          "prepositional plural · comparative",))

    def test_turkish_form_labels_survive_import_and_accent_recovery(self):
        self.pack("Words", [self.row("oğul", ["son"]), self.row("gelmek", ["come"])])
        self.pack("Forms", [self.row("oğlum", [["oğul", ["my (possessive)"]]]),
                            self.row("geldim", [["gelmek", ["past", "I"]]])])
        self.library = Library(self.directory)
        for spelling in ("oğlum", "oglum", "OGLUM"):
            self.assertEqual(self.library.lookup(spelling, "tr")[0].inflection, ("my (possessive)",))
        self.assertEqual(self.library.lookup("geldim", "tr")[0].inflection, ("past", "I"))
        self.assertEqual(self.library.lookup("gelmek", "tr")[0].inflection, ())

    def test_form_paths_remain_alternatives_and_old_packs_can_be_reimported(self):
        import sqlite3
        self.pack("Words", [self.row("ev", ["house"])])
        path = self.pack("Forms", [self.row("evleri", [["ev", ["plural", "accusative"]],
                                                     ["ev", ["his/her", "plural"]]])])
        self.library = Library(self.directory)
        self.assertEqual(self.library.lookup("evleri", "tr")[0].inflection,
                         ("plural · accusative OR his/her · plural",))
        self.library.close()
        with sqlite3.connect(path) as db:
            db.execute("ALTER TABLE forms DROP COLUMN labels")
            db.execute("UPDATE metadata SET value='1' WHERE key='schema_version'")
        db.close()
        self.library.refresh()
        self.assertEqual(self.library.lookup("evleri", "tr"), ())
        self.assertTrue(any("reimport its ZIP" in error for error in self.library.errors))
        import_yomitan(self.root / "Forms1.zip", self.directory)
        self.library.refresh()
        self.assertEqual(self.library.lookup("evleri", "tr")[0].inflection,
                         ("plural · accusative OR his/her · plural",))

    def test_reverse_search_quotes_fts_and_supports_multiple_dictionaries(self):
        self.pack("A", [self.row("猫", ["cat; a domestic animal"], "ねこ")], "ja")
        self.pack("B", [self.row("猫", ["a cat"], "ねこ")], "ja")
        self.library = Library(self.directory)
        self.assertEqual(len(self.library.lookup("ネコ", "ja")), 2)
        self.assertEqual(len(self.library.reverse('"cat"', "ja")), 2)
        self.assertFalse(self.library.reverse('" OR * --', "ja"))
        self.assertIn("cat", self.library.lookup("猫")[0].glosses()[0])

    def test_failed_import_keeps_installed_pack_and_cleans_staging(self):
        installed = self.pack("Words", [self.row("araç", ["vehicle"])])
        before = installed.read_bytes()
        with self.assertRaises(ValueError):
            self.pack("Words", [["malformed"]], revision="2")
        self.assertEqual(installed.read_bytes(), before)
        self.assertEqual(list(self.directory.glob("*.tmp")), [])
        self.library = Library(self.directory)
        self.assertTrue(self.library.lookup("arac", "tr"))

    def test_reimport_idempotent_revisions_and_disable(self):
        self.pack("Words", [self.row("araç", ["old"])] )
        path = self.pack("Words", [self.row("araç", ["new"])], revision="2")
        self.assertEqual(import_yomitan(self.root / "Words2.zip", self.directory), path)
        self.library = Library(self.directory)
        self.assertEqual(len(self.library.packs), 1)
        self.assertEqual(self.library.lookup("araç", "tr")[0].definitions, ("new",))
        save_preferences(self.directory, [path.name], [])
        self.library.refresh()
        self.assertFalse(self.library.lookup("araç", "tr"))

    def test_new_revision_wins_when_windows_timestamps_tie(self):
        from unittest.mock import patch
        with patch("wordcel.dictionary.library.time_ns", return_value=100):
            self.pack("Words", [self.row("car", ["old"])])
            self.pack("Words", [self.row("car", ["new"])], revision="2")
        self.library = Library(self.directory)
        self.assertEqual(self.library.lookup("car", "tr")[0].definitions, ("new",))

    def test_typo_candidates_include_late_alphabet_replacements(self):
        self.pack("Words", [self.row("kitap", ["book"]), self.row("yüz", ["face"])])
        self.library = Library(self.directory)
        self.assertIn("kitap", self.library.suggest("kitpa"))
        self.assertIn("yüz", self.library.suggest("xuz"))

    def test_language_detection_reverse_and_translation_are_separate(self):
        self.pack("Words", [self.row("araç", ["vehicle"]), self.row("çat", ["crack"])])
        self.pack("Japanese", [self.row("猫", ["cat"], "ねこ"), self.row("食べる", ["eat"], "たべる", "v1")], "ja")
        from unittest.mock import Mock
        translator = Mock()
        translator.translate.return_value = "translation"
        engine = SearchEngine(self.directory, translator)
        try:
            self.assertEqual(engine.search("arac").source, "tr")
            self.assertEqual(engine.search("cat").entries[0].term, "猫")
            self.assertEqual(engine.search("食べました").entries[0].term, "食べる")
            translator.translate.assert_not_called()
            self.assertEqual(engine.search("hello", translate=True).translation, "translation")
            translator.translate.assert_called_once_with("hello", "en", "ja")
            engine.search("hello", translate=True)
            translator.translate.assert_called_once()
        finally:
            engine.close()

    def test_turkish_examples_do_not_override_accent_recovery(self):
        example = {"type": "structured-content", "content": [
            {"tag": "div", "content": "building"},
            {"tag": "div", "content": "Benim oğlum bina okur."}]}
        self.pack("Turkish", [self.row("oğul", ["son"]),
                              self.row("oğlum", [["oğul", ["my (possessive)"]]]),
                              self.row("bina", [example]), self.row("çat", ["crack"]),
                              self.row("kedi", ["cat; a domestic animal"])])
        engine = SearchEngine(self.directory)
        try:
            self.assertTrue(engine.library.reverse("oglum", "tr"))
            for spelling in ("oglum", "OGLUM", "oğlum"):
                with self.subTest(spelling=spelling):
                    result = engine.search(spelling, foreign="tr", pair=("tr", "en"))
                    self.assertEqual(result.source, "tr")
                    self.assertEqual([e.term for e in result.entries], ["oğul"])
                    self.assertEqual(result.entries[0].inflection, ("my (possessive)",))
            result = engine.search("cat", foreign="tr", pair=("tr", "en"))
            self.assertEqual(result.source, "en")
            self.assertEqual([e.term for e in result.entries], ["kedi"])
        finally:
            engine.close()

    def test_turkish_reverse_lookup_requires_a_direct_meaning(self):
        self.pack("Turkish", [self.row("ev", ["house"]),
                              self.row("burası benim evim", ["this is my house"]),
                              self.row("gitmek", ["go", "My friend left the house."]),
                              self.row("hoş geldin", ["welcome home"])])
        engine = SearchEngine(self.directory)
        try:
            for source in ("auto", "en"):
                with self.subTest(source=source):
                    result = engine.search("my house", source=source, foreign="tr", pair=("tr", "en"))
                    self.assertEqual((result.source, result.target), ("en", "tr"))
                    self.assertFalse(result.entries)
                    self.assertFalse(result.suggestions)
            for text, term in (("house", "ev"), ("welcome home", "hoş geldin")):
                self.assertEqual([e.term for e in engine.search(text, foreign="tr").entries], [term])
        finally:
            engine.close()

    def test_profile_pair_limits_detection_dictionaries_and_translation_direction(self):
        self.pack("Turkish", [self.row("am", ["Turkish entry"]), self.row("araç", ["vehicle"])])
        self.pack("Japanese", [self.row("猫", ["cat"], "ねこ")], "ja")
        from unittest.mock import Mock
        translator = Mock(last_model="fixture")
        translator.translate.return_value = "translated"
        engine = SearchEngine(self.directory, translator)
        try:
            with patch.object(engine.library, "reverse", side_effect=AssertionError("Unnecessary gloss search")):
                self.assertEqual(engine.detect("the", "tr", languages=("tr", "en")), "en")
            self.assertEqual(engine.search("am", foreign="ja", pair=("ja", "en")).source, "en")
            self.assertEqual(engine.search("cat", foreign="ja", pair=("ja", "en")).entries[0].source, "Japanese")
            self.assertEqual(engine.search("vehicle", foreign="tr", pair=("tr", "en")).entries[0].source, "Turkish")
            first = engine.search("猫", foreign="ja", pair=("ja", "en"), translate=True)
            second = engine.search("cat", foreign="ja", pair=("ja", "en"), translate=True)
            self.assertEqual((first.source, first.target), ("ja", "en"))
            self.assertEqual((second.source, second.target), ("en", "ja"))
            previous_target = engine.search("猫", target="ja", foreign="ja", pair=("ja", "en"), translate=True)
            self.assertEqual((previous_target.source, previous_target.target), ("ja", "en"))
            reversed_pair = engine.search("猫", target="ja", foreign="en", pair=("en", "ja"), translate=True)
            self.assertEqual((reversed_pair.source, reversed_pair.target), ("ja", "en"))
            self.assertEqual(first.entries, ())
            self.assertEqual(second.entries, ())
            manual = engine.search("Merhaba", source="tr", target="ru", foreign="ja",
                                   pair=("ja", "en"), translate=True)
            self.assertEqual((manual.source, manual.target), ("tr", "ru"))
            detected = engine.search("Привет", target="tr", foreign="ja", pair=("ja", "en"), translate=True)
            self.assertEqual((detected.source, detected.target), ("ru", "tr"))
            automatic_target = engine.search("Merhaba", source="tr", foreign="ja",
                                             pair=("ja", "en"), translate=True)
            self.assertEqual(automatic_target.target, "en")
            with self.assertRaisesRegex(ValueError, "different"):
                engine.search("cat", source="en", target="en", pair=("ja", "en"), translate=True)
        finally:
            engine.close()

    def test_other_languages_share_import_lookup_forms_and_reverse(self):
        self.pack("Deutsch", [self.row("Buch", ["book"]), self.row("Bücher", [["Buch", []]]),
                              self.row("für", ["for"])], "de")
        self.pack("한국어", [self.row("책", ["book"])], "ko")
        engine = SearchEngine(self.directory)
        try:
            self.assertEqual(engine.search("Bücher", source="de").entries[0].term, "Buch")
            self.assertEqual(engine.search("book", source="en", foreign="de").entries[0].term, "Buch")
            self.assertEqual(engine.search("Buch").source, "de")
            self.assertEqual(engine.search("für").source, "de")
            self.assertEqual(engine.search("책").source, "ko")
        finally:
            engine.close()

    def test_hebrew_script_respects_yiddish_profile_and_explicit_translation_target(self):
        self.pack("Yiddish", [self.row("הויז", ["house"])], "yi")
        self.pack("Hebrew", [self.row("בית", ["house"])], "he")
        from unittest.mock import Mock
        translator = Mock(last_model="fixture")
        translator.translate.return_value = "house"
        engine = SearchEngine(self.directory, translator)
        try:
            self.assertEqual(engine.detect("הויז", foreign="yi"), "yi")
            self.assertEqual(engine.detect("בית", foreign="he"), "he")
            self.assertEqual(engine.detect("בית"), "he")
            self.assertEqual(engine.detect("הויז", languages=("yi", "en")), "yi")
            self.assertEqual(engine.detect("בית", languages=()), "he")
            result = engine.search("הויז", foreign="yi")
            self.assertEqual((result.source, result.entries[0].term), ("yi", "הויז"))
            translated = engine.search("הויז", foreign="yi", pair=("yi", "en"),
                                       translate=True, target="en")
            self.assertEqual((translated.source, translated.target), ("yi", "en"))
            translator.translate.assert_called_once_with("הויז", "yi", "en")
        finally:
            engine.close()

    def test_translation_retry_and_model_change_do_not_reuse_stale_output(self):
        from unittest.mock import Mock
        translator = Mock(last_model="Hy-MT2-7B")
        translator.cache_key.return_value = ("quality",)
        translator.translate.side_effect = [RuntimeError("Server is starting."), "First", "Second"]
        engine = SearchEngine(self.directory, translator)
        try:
            failed = engine.search("hello", source="en", translate=True)
            self.assertFalse(failed.translation)
            self.assertIn("starting", failed.message)
            result = engine.search("hello", source="en", translate=True)
            self.assertEqual(result.translation, "First")
            self.assertEqual(result.translation_model, "Hy-MT2-7B")
            translator.cache_key.return_value = ("lightweight",)
            translator.last_model = "Hy-MT2-1.8B"
            result = engine.search("hello", source="en", translate=True)
            self.assertEqual(result.translation, "Second")
            self.assertEqual(result.translation_model, "Hy-MT2-1.8B")
        finally:
            engine.close()

    def test_corrupt_preferences_are_recoverable_and_unchanged_inventory_keeps_connections(self):
        self.pack("Words", [self.row("kitap", ["book"])])
        (self.directory / 'preferences.json').write_text('null', encoding='utf-8')
        self.library = Library(self.directory)
        connection = self.library.packs[0][2]
        self.assertFalse(self.library.refresh_if_changed())
        self.assertIs(self.library.packs[0][2], connection)
        self.assertTrue(self.library.lookup('kitap', 'tr'))

    def test_reverse_prefers_exact_meaning_over_incidental_mentions(self):
        self.pack("Words", [self.row("uzun bir kitap ifadesi", ["a book about a book"]),
                            self.row("kitap", [dict(type='structured-content',content=[
                                dict(tag='div',content='book'), dict(tag='div',content='Many other details and examples.')])])])
        self.library = Library(self.directory)
        self.assertEqual(self.library.reverse('book', 'tr')[0].term, 'kitap')


if __name__ == "__main__":
    unittest.main()
