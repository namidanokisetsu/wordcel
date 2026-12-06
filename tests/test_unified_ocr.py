import os
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from queue import Queue
import threading
import sys
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt6.QtCore import QPoint, QRect, QSettings, Qt, pyqtSignal
from PyQt6.QtGui import QImage, QPixmap
from PyQt6.QtWidgets import QApplication, QCheckBox, QLineEdit, QToolButton, QWidget

from wordcel.dictionary.search import SearchResult
from wordcel.gui.unified_ocr import HitWorker, PaddleScan, ScanWorker, UnifiedOCR
from wordcel.ocr.context import ContextHit
from wordcel.ocr.interface import BoundingBox, Paragraph, Word


def image_bytes():
    image = QImage(100, 50, QImage.Format.Format_RGB32)
    image.fill(0xffffffff)
    return image


def recognized():
    first = Word("kitap", " ", BoundingBox(0.2, 0.5, 0.3, 0.3))
    second = Word("ev", "", BoundingBox(0.7, 0.5, 0.3, 0.3))
    return [Paragraph("kitap ev", [first, second], BoundingBox(0.5, 0.5, 1, 0.5), False)]


class ScanWorkerTests(unittest.TestCase):
    def test_idle_capture_session_is_released_on_its_worker_after_invalidation(self):
        from wordcel.utils.capture import CaptureRequest, PixelFrame
        request = CaptureRequest(1, "screen", (0, 0, 10, 10), (0, 0, 10, 10), 1, 1, source_window=123)
        captured, released = threading.Event(), threading.Event()
        threads = []
        backend = Mock()
        backend.capture.side_effect = lambda r: PixelFrame(r, (10, 10), bytes(300), 0)
        backend.reset.side_effect = lambda: (threads.append(threading.get_ident()), released.set())
        backend.close.side_effect = lambda: threads.append(threading.get_ident())
        frames = SimpleNamespace(emit=lambda *args: captured.set())
        worker = ScanWorker(Mock(), frames=frames)
        with patch("wordcel.gui.unified_ocr.RegionCapture", return_value=backend), \
                patch.object(worker, "provider", return_value=lambda image: []):
            worker.start()
            try:
                worker.queue.put((1, request, (.2, .5), "ja", ("meikiocr", ""), False, None, 0))
                self.assertTrue(captured.wait(2))
                worker.invalidate(2)
                self.assertTrue(released.wait(2))
            finally:
                worker.stop()
                worker.join(2)
        self.assertFalse(worker.is_alive())
        self.assertEqual(threads, [worker.ident, worker.ident])

    def test_preload_and_first_scan_share_provider(self):
        worker, sink = self.make_worker(["preload", (1, image_bytes(), (0.2, 0.5), "tr", ("paddle", "")), None])
        worker.queue.put_if_empty = Mock()
        worker._preload = ("tr", "paddle", "")
        provider = Mock(return_value=recognized())
        with patch("wordcel.gui.resources.ocr_ready", return_value=True), \
                patch.object(worker, "provider", return_value=provider) as factory, \
                patch("wordcel.dictionary.search.SearchEngine", return_value=self.empty_engine()):
            worker.run()
        factory.assert_called_once_with("tr", "paddle", "")
        provider.assert_called_once()
        self.assertEqual(sink.emit.call_args.args[-1], "")

    def test_failed_preload_retries_on_scan(self):
        worker, sink = self.make_worker(["preload", (1, image_bytes(), (0.2, 0.5), "tr", ("paddle", "")), None])
        worker.queue.put_if_empty = Mock()
        worker._preload = ("tr", "paddle", "")
        with patch("wordcel.gui.resources.ocr_ready", return_value=True), \
                patch.object(worker, "provider", side_effect=[RuntimeError("fixture"), Mock(return_value=recognized())]) as factory, \
                patch("wordcel.dictionary.search.SearchEngine", return_value=self.empty_engine()):
            worker.run()
        self.assertEqual(factory.call_count, 2)
        self.assertEqual(sink.emit.call_count, 1)
        self.assertEqual(sink.emit.call_args.args[-1], "")

    def test_paddle_restarts_after_timeout_or_exit_and_reuses_successful_scan(self):
        from pathlib import Path
        from wordcel.ocr.paddle_worker import PaddleWorker
        from wordcel.ocr.turkish_paddle import LocalOCR

        for failure in ("timeout", "exit"):
            with self.subTest(failure=failure):
                clients = []
                for _ in range(2):
                    client = PaddleWorker.__new__(PaddleWorker)
                    client._lock = threading.Lock()
                    client._process = None
                    client._connection = Mock()
                    clients.append(client)
                failed, recovered = clients
                failed._connection.poll.return_value = failure != "timeout"
                failed._connection.recv.side_effect = EOFError
                connection = recovered._connection
                connection.poll.return_value = True
                connection.recv.return_value = ("result", [dict(
                    rec_texts=["kitap"], text_word=[["kitap"]], text_word_boxes=[[[0, 0, 100, 50]]])])
                image = image_bytes()
                worker, sink = self.make_worker([
                    (revision, image, (.2, .5), "tr", ("paddle", "")) for revision in (1, 2, 3)] + [None])
                with patch("wordcel.ocr.turkish_paddle.validate_models", return_value={"files": {}}) as validate, \
                        patch("wordcel.ocr.turkish_paddle.prepare_environment"), \
                        patch("wordcel.optional_runtimes.runtime_site", return_value=Path("runtime")), \
                        patch("wordcel.ocr.turkish_paddle.PaddleWorker", side_effect=clients) as factory, \
                        patch("wordcel.dictionary.search.SearchEngine"):
                    provider = LocalOCR(Path("models"))
                    try:
                        with patch.object(worker, "provider", return_value=PaddleScan(provider, "tr")) as load:
                            worker.run()
                    finally:
                        provider.close()
                errors = [call.args[-1] for call in sink.emit.call_args_list]
                self.assertEqual(errors, ["Paddle OCR worker timed out." if failure == "timeout"
                                          else "Paddle OCR worker stopped.", "", ""])
                self.assertEqual(factory.call_count, 2)
                self.assertEqual(factory.call_args_list[0], factory.call_args_list[1])
                validate.assert_called_once_with(Path("models"))
                load.assert_called_once()
                self.assertEqual(sum(call.args[0][0] == "predict" for call in connection.send.call_args_list), 1)

    def test_preloaded_paddle_is_shared_after_language_switch(self):
        worker, _ = self.make_worker(["preload", (1, image_bytes(), (0.2, 0.5), "en", ("paddle", "")), None])
        worker.queue.put_if_empty = Mock()
        worker._preload = ("tr", "paddle", "")
        provider = PaddleScan(Mock(), "tr")
        with patch("wordcel.gui.resources.ocr_ready", return_value=True), \
                patch.object(worker, "provider", return_value=provider) as factory, \
                patch.object(provider, "scan", return_value=recognized()) as scan, \
                patch("wordcel.dictionary.search.SearchEngine"):
            worker.run()
        factory.assert_called_once_with("tr", "paddle", "")
        self.assertEqual(scan.call_args.args[1], "en")

    def test_missing_models_skip_preload(self):
        worker, _ = self.make_worker(["preload", None])
        worker.queue.put_if_empty = Mock()
        worker._preload = ("tr", "paddle", "")
        with patch("wordcel.gui.resources.ocr_ready", return_value=False), patch.object(worker, "provider") as factory:
            worker.run()
        factory.assert_not_called()

    def test_preload_does_not_replace_pending_scan(self):
        worker = ScanWorker(Mock())
        job = (1, image_bytes(), (0.2, 0.5), "tr")
        worker.queue.put(job)
        worker.preload("tr", "paddle")
        self.assertIs(worker.queue.get(), job)
        worker.preload()
        self.assertIsNone(worker._preload)
    def test_chinese_ocr_lookup_starts_at_the_pointed_character(self):
        import json
        from pathlib import Path
        import zipfile
        from wordcel.dictionary.library import import_yomitan
        from wordcel.ocr.context import fragment_paragraphs, hit_paragraphs

        text = "学习中文。"
        with tempfile.TemporaryDirectory() as folder:
            archive = Path(folder) / "dictionary.zip"
            with zipfile.ZipFile(archive, "w") as bundle:
                bundle.writestr("index.json", json.dumps({"title": "Chinese", "format": 3, "sourceLanguage": "cmn"}))
                bundle.writestr("term_bank_1.json", json.dumps([
                    ["中文", "zhōngwén", "", "", 0, ["Chinese"], -1, ""],
                    ["文", "wén", "", "", 0, ["writing"], -1, ""]]))
            library = Path(folder) / "library"
            import_yomitan(archive, library)
            paragraphs = fragment_paragraphs([(text, [(text, (0, 0, 100, 20))])], 100, 20, "cmn")
            sink = SimpleNamespace(emit=Mock())
            worker = HitWorker(sink, library)
            worker.queue = Queue()
            frame = SimpleNamespace(language="cmn", request=SimpleNamespace(revision=1))
            for generation, point in enumerate(((.5, .5), (.7, .5)), 1):
                worker.queue.put((generation, frame, hit_paragraphs(paragraphs, point, "cmn"), False))
            worker.queue.put(None)
            worker.run()
            self.assertEqual(len(sink.emit.call_args_list), 2)
            for call, term, reading, start in zip(sink.emit.call_args_list, ("中文", "文"), ("zhōngwén", "wén"), (2, 3)):
                _, result, (_, hit), error = call.args
                self.assertEqual(error, "")
                self.assertEqual([(e.term, e.reading) for e in result.entries], [(term, reading)])
                self.assertEqual((hit.text, hit.start, hit.end, hit.sentence), (text, start, 4, (text, start, 4)))

    def test_turkish_ocr_checks_phrase_headwords_at_the_hovered_word(self):
        import json
        from pathlib import Path
        import zipfile
        from wordcel.dictionary.library import import_yomitan
        from wordcel.ocr.context import hit_paragraphs

        cases = (
            ('neden "tam olarak"', .2, "tam olarak", 7, 17),
            ("tam olarak ne", .2, "tam olarak", 0, 10),
            ("tam olarak böyle", .2, "tam olarak böyle", 0, 16),
            ("tam\n  olarak ne", .2, "tam olarak", 0, 12),
            ("tam\n  olarak ne", .7, "tam olarak", 0, 12),
            ("tam, olarak ne", .2, "tam", 0, 3),
            ("tam olarak ne", .7, "tam olarak", 0, 10),
        )
        with tempfile.TemporaryDirectory() as folder:
            archive = Path(folder) / "dictionary.zip"
            with zipfile.ZipFile(archive, "w") as bundle:
                bundle.writestr("index.json", json.dumps({"title": "Turkish", "format": 3, "sourceLanguage": "tr"}))
                bundle.writestr("term_bank_1.json", json.dumps([
                    [term, "", "", "", 0, ["fixture meaning"], -1, ""]
                    for term in ("tam", "olarak", "tam olarak", "tam olarak böyle")]))
            library = Path(folder) / "library"
            import_yomitan(archive, library)
            sink = SimpleNamespace(emit=Mock())
            worker = HitWorker(sink, library)
            worker.queue = Queue()
            frame = SimpleNamespace(language="tr", request=SimpleNamespace(revision=1))
            anchors = []
            for generation, (text, x, _, _, _) in enumerate(cases, 1):
                words = [Word("tam", " ", BoundingBox(.2, .5, .3, .3)),
                         Word("olarak", " ", BoundingBox(.7, .5, .3, .3))]
                paragraph = Paragraph(text, words, BoundingBox(.5, .5, 1, .5), False)
                hit = hit_paragraphs([paragraph], (x, .5), "tr")
                anchors.append(hit.anchor)
                worker.queue.put((generation, frame, hit, False))
            worker.queue.put(None)
            worker.run()
        for outcome, (text, _, term, start, end), anchor in zip(sink.emit.call_args_list, cases, anchors, strict=True):
            with self.subTest(text=text, term=term):
                _, result, (_, hit), error = outcome.args
                self.assertEqual(error, "")
                self.assertEqual(result.text, term)
                expected = [term, "tam", "olarak"] if " " in term else [term]
                self.assertEqual([entry.term for entry in result.entries], expected)
                self.assertEqual(hit.sentence, (text, start, end))
                self.assertEqual(hit.anchor, anchor)

    def make_worker(self, jobs):
        sink = SimpleNamespace(emit=Mock())
        worker = ScanWorker(sink)
        worker.queue = Queue()
        for job in jobs:
            worker.queue.put(job)
        return worker, sink

    @staticmethod
    def empty_engine():
        engine = Mock()
        engine.search.side_effect = lambda text, **_: SearchResult(text, "tr", "en")
        return engine

    def test_failed_engine_initialization_reports_error_and_can_retry(self):
        image = image_bytes()
        worker, sink = self.make_worker([(1, image, (0.2, 0.5), "tr"), (2, image, (0.2, 0.5), "tr"), None])
        engine = self.empty_engine()
        with patch("wordcel.dictionary.search.SearchEngine", side_effect=[RuntimeError("fixture init"), engine]), \
                patch.object(worker, "provider", return_value=lambda image: recognized()):
            worker.run()
        self.assertEqual(sink.emit.call_args_list[0].args, (1, None, None, "fixture init"))
        self.assertEqual(sink.emit.call_args_list[1].args[0], 2)
        self.assertEqual(sink.emit.call_args_list[1].args[2].query, "kitap")
        engine.close.assert_called_once_with()

    def test_pointer_moves_reuse_recognition_and_lookup_uses_current_word(self):
        image = image_bytes()
        worker, sink = self.make_worker([(1, image, (0.2, 0.5), "tr"), (2, None, (0.7, 0.5), "tr"), None])
        engine, provider = Mock(), Mock(return_value=recognized())
        engine.search.return_value = SimpleNamespace(entries=())
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=provider):
            worker.run()
        provider.assert_called_once()
        self.assertEqual([call.args[0] for call in engine.search.call_args_list], ["kitap ev", "kitap", "kitap ev", "ev"])
        self.assertEqual([call.args[2].text for call in sink.emit.call_args_list], ["kitap ev", "kitap ev"])
        engine.refresh.assert_not_called()

    def test_model_reset_survives_a_replaced_queue_marker(self):
        image = image_bytes()
        worker, sink = self.make_worker([(1, image, (.2, .5), "tr"), (2, image, (.2, .5), "tr"), None])
        sink.emit.side_effect = lambda revision, *_: worker.refresh_models() if revision == 1 else None
        with patch("wordcel.dictionary.search.SearchEngine"), \
                patch.object(worker, "provider", return_value=Mock(return_value=recognized())) as factory:
            worker.run()
        self.assertEqual(factory.call_count, 2)
        self.assertFalse(worker._reset_models.is_set())

    def test_paddle_profiles_share_model_but_keep_language_frame_caches(self):
        image = image_bytes()
        worker, sink = self.make_worker([
            (1, image, (.2, .5), "tr", ("paddle", "")),
            (2, image, (.2, .5), "en", ("paddle", "")),
            (3, image, (.7, .5), "tr", ("paddle", "")), None])
        provider, engine = Mock(return_value=recognized()), Mock()
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=provider) as factory:
            worker.run()
        factory.assert_called_once_with("tr", "paddle", "")
        self.assertEqual(provider.call_count, 2)
        self.assertEqual(sink.emit.call_count, 3)

    def test_unrelated_component_setting_does_not_duplicate_meiki_model(self):
        for default in ("meikiocr", "vision"):
            with self.subTest(default=default):
                image = image_bytes()
                worker, sink = self.make_worker([
                    (1, image, (.2, .5), "ja", ("meikiocr", "")),
                    (2, image, (.2, .5), "ja", ("meikiocr", "screenai/component")),
                    (3, image, (.7, .5), "ja"), None])
                provider, engine = Mock(return_value=recognized()), Mock()
                engine.search.return_value = SimpleNamespace(entries=())
                with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                        patch("wordcel.language.support.default_ocr_provider", return_value=default), \
                        patch("wordcel.language.support.ocr_supported", return_value=True), \
                        patch.object(worker, "provider", return_value=provider) as factory:
                    worker.run()
                self.assertEqual(factory.call_args_list[0].args, ("ja", "meikiocr", ""))
                if default == "meikiocr":
                    factory.assert_called_once()
                    provider.assert_called_once()
                else:
                    self.assertEqual(factory.call_count, 2)
                    self.assertEqual(factory.call_args_list[1].args, ("ja",))
                    self.assertEqual(provider.call_count, 2)
                self.assertEqual(sink.emit.call_count, 3)

    def test_capture_precedes_slow_model_loading(self):
        from wordcel.utils.capture import CaptureRequest, PixelFrame
        request = CaptureRequest(1, "fixture", (0, 0, 100, 50), (0, 0, 100, 50), 1, 1, True)
        worker, _ = self.make_worker([(1, request, (.2, .5), "tr", ("paddle", "")), None])
        worker.frames = SimpleNamespace(emit=Mock())
        order = []
        capture = Mock()
        capture.capture.side_effect = lambda request: (order.append("capture") or PixelFrame(request, (100, 50), bytes(15000), 1))
        provider = Mock(return_value=recognized())
        with patch("wordcel.gui.unified_ocr.RegionCapture", return_value=capture), \
                patch.object(worker, "provider", side_effect=lambda *args: (order.append("model") or provider)):
            worker.run()
        self.assertEqual(order, ["capture", "model"])
        capture.close.assert_called_once()

    def test_hover_retains_full_screen_for_anki_while_reusing_area_recognition(self):
        from dataclasses import replace
        from io import BytesIO
        from PIL import Image
        from wordcel.anki import AnkiSettings
        from wordcel.dictionary.library import Entry
        from wordcel.gui.anki import export_note
        from wordcel.utils.capture import CaptureRequest, PixelFrame

        request = CaptureRequest(1, "fixture", (-20, 0, 40, 20), (-10, 5, 10, 5), 2, 1,
                                 full_snapshot=True)
        for native in (True, False):
            with self.subTest(native=native):
                snapshots, jobs = [], []
                for revision, color in enumerate(("red", "blue"), 1):
                    current = replace(request, revision=revision)
                    image = Image.new("RGB", (80, 40), color)
                    image.paste((0, 255, 0), (20, 10, 40, 20))
                    snapshots.append(PixelFrame(replace(current, crop=current.geometry), image.size,
                                                image.tobytes(), revision, physical_crop=(-20, 0, 80, 40)))
                    pixels = current if native else QImage(
                        image.tobytes(), 80, 40, 80 * 3, QImage.Format.Format_RGB888).copy()
                    jobs.append((1, pixels, (.2, .5), "tr", ("paddle", ""), False, current, revision))
                worker, _ = self.make_worker([*jobs, None])
                worker.frames = SimpleNamespace(emit=Mock())
                capture = Mock()
                capture.capture.side_effect = snapshots
                provider = Mock(return_value=recognized())
                with patch("wordcel.gui.unified_ocr.RegionCapture", return_value=capture), \
                        patch.object(worker, "provider", return_value=provider):
                    worker.run()
                frames = [call.args[1] for call in worker.frames.emit.call_args_list]
                self.assertEqual(len(frames), 2)
                provider.assert_called_once()
                self.assertEqual(provider.call_args.args[0].size, (20, 10))
                self.assertEqual(provider.call_args.args[0].getpixel((0, 0)), (0, 255, 0))
                for frame, color, timestamp in zip(frames, ((255, 0, 0), (0, 0, 255)), (1, 2)):
                    self.assertEqual(frame.request.crop, request.crop)
                    self.assertEqual(frame.pixel_size, (20, 10))
                    self.assertEqual(frame.snapshot.image().size, (80, 40))
                    self.assertEqual(frame.snapshot.image().getpixel((79, 39)), color)
                    self.assertEqual(frame.captured_at, frame.snapshot.captured_at)
                    self.assertEqual(frame.captured_at, timestamp)
                if native:
                    self.assertEqual(capture.capture.call_count, 2)
                    self.assertTrue(all(call.args[0].crop == request.geometry
                                        for call in capture.capture.call_args_list))
                    self.assertEqual(frames[-1].physical_crop, (0, 10, 20, 10))
                entry = Entry("1", "kitap", "", "Words", "tr", ("book",))
                with patch("wordcel.gui.anki.AnkiClient") as client:
                    export_note([entry], "kitap ev", "", AnkiSettings(True, fields={"Image": "picture"}),
                                screenshot=frames[-1].snapshot)
                picture = client.return_value.add.call_args.args[0]["_media"]["picture"]["data"]
                exported = Image.open(BytesIO(picture))
                self.assertEqual(exported.size, (80, 40))
                self.assertEqual(exported.getpixel((79, 39)), (0, 0, 255))

    def test_stop_during_model_loading_skips_inference(self):
        worker, sink = self.make_worker([(1, image_bytes(), (.2, .5), "tr"), None])
        provider = Mock(return_value=recognized())
        def load(*args):
            worker.stop()
            return provider
        with patch("wordcel.dictionary.search.SearchEngine", return_value=Mock()), \
                patch.object(worker, "provider", side_effect=load):
            worker.run()
        provider.assert_not_called()
        sink.emit.assert_not_called()

    def test_optional_morphology_receives_original_ocr_context(self):
        worker, _ = self.make_worker([(1, image_bytes(), (.2, .5), "tr", ("paddle", ""), True), None])
        engine = Mock()
        engine.search.return_value = SimpleNamespace(entries=())
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=lambda image: recognized()):
            worker.run()
        engine.search.assert_called_with("kitap", source="tr", foreign="tr", morphology=True,
                                         context=("kitap ev", 0, 5))

    def test_receiver_deleted_during_inference_does_not_crash_worker(self):
        worker, sink = self.make_worker([(1, image_bytes(), (0.2, 0.5), "tr"), None])
        sink.emit.side_effect = RuntimeError("wrapped C++ object has been deleted")
        engine = Mock()
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=lambda image: recognized()):
            worker.run()
        engine.close.assert_called_once_with()

    def test_stop_during_inference_suppresses_late_delivery_and_closes_engine(self):
        entered, release = threading.Event(), threading.Event()
        worker, sink = self.make_worker([(1, image_bytes(), (0.2, 0.5), "tr")])
        engine = Mock()

        def recognize(image):
            entered.set()
            if not release.wait(3):
                raise RuntimeError("test inference timed out")
            return recognized()

        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=recognize):
            worker.start()
            try:
                self.assertTrue(entered.wait(2))
                worker.stop()
            finally:
                release.set()
                worker.join(3)
        self.assertFalse(worker.is_alive())
        sink.emit.assert_not_called()
        engine.search.assert_not_called()
        engine.close.assert_called_once_with()

    def test_selected_provider_and_component_have_independent_recognition_caches(self):
        image = image_bytes()
        worker, sink = self.make_worker([
            (1, image, (0.2, 0.5), "ja", ("meikiocr", "")),
            (2, image, (0.2, 0.5), "ja", ("screenai", "component")),
            (3, image, (0.2, 0.5), "ja", ("screenai", "component")),
            (4, image, (0.2, 0.5), "ja", ("meikiocr", "")), None])
        engine = Mock()
        engine.search.return_value = SimpleNamespace(entries=())
        first, second = Mock(return_value=recognized()), Mock(return_value=recognized())
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", side_effect=[first, second]) as factory:
            worker.run()
        self.assertEqual([call.args for call in factory.call_args_list],
                         [("ja", "meikiocr", ""), ("ja", "screenai", "component")])
        first.assert_called_once()
        second.assert_called_once()
        self.assertEqual(sink.emit.call_count, 4)

    def test_screenai_can_be_selected_on_macos_without_vision_route(self):
        provider = Mock()
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch("wordcel.ocr.providers.screenai.provider.ScreenAiOcr", return_value=provider) as factory:
            scan = ScanWorker.provider("ja", "screenai", "/local/component")
        self.assertEqual(scan, provider.scan)
        factory.assert_called_once_with("/local/component", language="ja")

    def test_japanese_meiki_route_explicitly_uses_cpu(self):
        provider = Mock()
        factory = Mock(return_value=provider)
        with patch.dict(sys.modules, {"wordcel.ocr.providers.meikiocr.provider": SimpleNamespace(MeikiOcrProvider=factory)}):
            scan = ScanWorker.provider("ja", "meikiocr")
        self.assertEqual(scan, provider.scan)
        factory.assert_called_once_with(execution_provider="CPUExecutionProvider")

    def test_russian_defaults_to_screenai_and_rejects_incompatible_paddle(self):
        provider = Mock()
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch("wordcel.ocr.providers.screenai.provider.ScreenAiOcr", return_value=provider) as factory:
            self.assertEqual(ScanWorker.provider("ru"), provider.scan)
            factory.assert_called_once_with(None, language="ru")
            with self.assertRaisesRegex(RuntimeError, "does not support this language"):
                ScanWorker.provider("ru", "paddle")

    def test_yiddish_uses_verified_screenai_without_japanese_route(self):
        provider = Mock()
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch("wordcel.ocr.providers.screenai.provider.ScreenAiOcr", return_value=provider) as factory:
            self.assertEqual(ScanWorker.provider("yi"), provider.scan)
        factory.assert_called_once_with(None, language="yi")

    def test_unverified_language_does_not_load_native_component(self):
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch("wordcel.ocr.providers.screenai.provider.ScreenAiOcr") as factory:
            with self.assertRaisesRegex(RuntimeError, "unverified"):
                ScanWorker.provider("ang")
            with self.assertRaisesRegex(RuntimeError, "does not support"):
                ScanWorker.provider("ang", "screenai")
        factory.assert_not_called()

    def test_invalid_selection_on_mac_cannot_fall_through_to_vision(self):
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch("wordcel.ocr.macos_vision.recognize") as recognize:
            with self.assertRaisesRegex(RuntimeError, "does not support"):
                ScanWorker.provider("tr", "meikiocr")
        recognize.assert_not_called()

    def test_reusing_paddle_model_does_not_bypass_language_coverage(self):
        image = image_bytes()
        worker, sink = self.make_worker([
            (1, image, (.2, .5), "tr", ("paddle", "")),
            (2, image, (.2, .5), "ru", ("paddle", "")), None])
        provider = Mock(return_value=recognized())
        with patch("wordcel.dictionary.search.SearchEngine", return_value=Mock()), \
                patch.object(worker, "provider", return_value=provider):
            worker.run()
        provider.assert_called_once()
        self.assertIn("does not support", sink.emit.call_args_list[1].args[-1])

    def test_shared_paddle_uses_current_profile_character_geometry(self):
        result = {"rec_texts": ["中文"], "text_word": [["中", "文"]],
                  "text_word_boxes": [[(10, 10, 30, 30), (40, 10, 60, 30)]]}
        model = Mock()
        model.recognize.return_value = [result]
        scanner = PaddleScan(model, "tr")
        image = image_bytes()
        worker, sink = self.make_worker([
            (1, image, (.5, .4), "tr", ("paddle", "")),
            (2, image, (.5, .4), "cmn", ("paddle", "")), None])
        engine = Mock()
        engine.search.return_value = SimpleNamespace(entries=(), matched_length=0)
        with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                patch.object(worker, "provider", return_value=scanner) as factory:
            worker.run()
        factory.assert_called_once_with("tr", "paddle", "")
        self.assertEqual(model.recognize.call_count, 2)
        self.assertEqual([call.args[2].query for call in sink.emit.call_args_list], ["中文", "文"])

    def test_paddle_reuses_unchanged_pixels_when_pointer_moves(self):
        scanner = PaddleScan(Mock(), 'tr')
        scanner.scan = Mock(return_value=recognized())
        image = image_bytes()
        worker, sink = self.make_worker([
            (1, image, (.2, .5), 'tr', ('paddle', '')),
            (2, image, (.7, .5), 'tr', ('paddle', '')), None])
        with patch('wordcel.dictionary.search.SearchEngine', return_value=self.empty_engine()), \
                patch.object(worker, 'provider', return_value=scanner):
            worker.run()
        scanner.scan.assert_called_once()
        self.assertEqual([call.args[2].query for call in sink.emit.call_args_list], ['kitap', 'ev'])

    def test_arabic_paddle_rejected_before_loading_latin_model(self):
        with patch("wordcel.ocr.turkish_paddle.LocalOCR") as factory:
            with self.assertRaisesRegex(RuntimeError, "does not support"):
                ScanWorker.provider("ar", "paddle")
        factory.assert_not_called()

    def test_unspaced_matched_prefix_highlight_uses_original_source_length(self):
        from wordcel.dictionary.search import SearchResult

        for language, text, term, matched, expected_end in [
            ("cmn", "你好猫", "你好", 2, 2),
            ("ja", "食べています", "食べる", 6, 1),
        ]:
            with self.subTest(language=language):
                sink = SimpleNamespace(emit=Mock())
                worker = HitWorker(sink)
                worker.queue = Queue()
                frame = SimpleNamespace(language=language, request=SimpleNamespace(revision=1))
                hit = ContextHit(text, text, 0, 1, language)
                worker.queue.put((1, frame, hit, False))
                worker.queue.put(None)
                engine = Mock()
                engine.search.return_value = SearchResult(text, language, "en", (SimpleNamespace(term=term),), matched_length=matched)
                with patch("wordcel.dictionary.search.SearchEngine", return_value=engine), \
                        patch("wordcel.gui.unified_ocr.config.max_lookup_length", 100):
                    worker.run()
                delivered = sink.emit.call_args.args[2][1]
                self.assertEqual((delivered.query, delivered.text, delivered.start, delivered.end),
                                 (text, text, 0, expected_end))
                self.assertEqual(engine.search.call_args.kwargs["max_lookup_length"], 100)


class FakeWindow(QWidget):
    dictionaries_changed = pyqtSignal()
    ocr_enabled_changed = pyqtSignal(bool)
    mode_changed = pyqtSignal(str)
    scan_settings_changed = pyqtSignal()

    def __init__(self):
        super().__init__()
        self.search = QLineEdit(self)
        self.scan_toggle = QCheckBox(self)
        self.source = SimpleNamespace(currentData=lambda: "tr")
        self.preferred_foreign = "tr"
        self.is_pinned = False
        self.pin = QCheckBox(self)
        self.pin.toggled.connect(lambda checked: setattr(self, "is_pinned", checked))
        self._peek = True
        self._place = Mock()
        self.dismiss_button = QToolButton(self)
        self.show_message = Mock()
        self.show_entries = Mock(return_value=True)
        self.set_context = Mock()
        self.lookup_history = Mock()
        self.record_encounter = Mock()
        self.lookup_entry_path_contains = Mock(return_value=False)

    def hideEvent(self, event):
        if not getattr(self, '_capture_visibility', False):
            self.pin.setChecked(False)
        super().hideEvent(event)


class UnifiedOCRLifecycleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        self.window = FakeWindow()
        self.controller = UnifiedOCR(self.window)
        self.controller.enabled = self.controller.holding = True

    def tearDown(self):
        self.controller.shutdown()
        self.window.hide()
        self.window.deleteLater()
        self.app.processEvents()

    def enable_hover(self):
        self.controller.holding = False
        self.controller.hover_enabled = True
        self.controller.hover_region = QRect(50, 50, 300, 150)
        self.controller.hover_screen = self.controller._screen_key(QApplication.primaryScreen())

    def test_preload_default_and_disabled_setting_do_not_enable_scanning(self):
        with tempfile.TemporaryDirectory() as directory:
            self.window.settings = QSettings(os.path.join(directory, "settings.ini"), QSettings.Format.IniFormat)
            self.controller.enabled = False
            with patch.object(self.controller, "_ensure_scan_worker") as ensure:
                self.controller.worker = Mock()
                self.controller.preload()
                ensure.assert_called_once_with()
                self.controller.worker.preload.assert_called_once_with("tr", self.controller.profile_ocr_provider, "")
                self.assertFalse(self.controller.enabled)
                self.assertIsNone(self.controller.input)
                self.window.settings.setValue("ocr/preload", False)
                self.controller.preload()
                self.controller.worker.preload.assert_called_with()
                self.assertEqual(ensure.call_count, 1)
            self.controller.worker = None

    def test_scan_area_survives_settings_reload_and_hover_toggle(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "settings.ini")
            self.window.settings = QSettings(path, QSettings.Format.IniFormat)
            screen = QApplication.primaryScreen()
            region = QRect(screen.geometry().topLeft() + QPoint(20, 20), QRect(0, 0, 100, 50).size())
            with patch("wordcel.gui.region_selector.RegionSelector.get_region", return_value=region):
                self.assertTrue(self.controller.select_scan_area())
            self.window.settings.sync()
            window = FakeWindow()
            window.settings = QSettings(path, QSettings.Format.IniFormat)
            with patch.object(UnifiedOCR, "reload_settings"):
                controller = UnifiedOCR(window)
            try:
                self.assertEqual(controller.hover_region, region)
                self.assertEqual(controller.hover_screen, controller._screen_key(screen))
                self.assertFalse(controller.hover_enabled)
                with patch.object(controller, "reload_settings"), \
                        patch("wordcel.gui.region_selector.RegionSelector.get_region", return_value=None) as selector:
                    controller.set_hover_enabled(True)
                    controller.set_hover_enabled(False)
                    controller.set_hover_enabled(True)
                    selector.assert_not_called()
                with patch("wordcel.gui.region_selector.RegionSelector.get_region", return_value=None):
                    self.assertFalse(controller.select_scan_area())
                self.assertEqual(window.settings.value("hover_scan/region"), region)
            finally:
                controller.shutdown()
                window.deleteLater()

    def test_hover_startup_requires_valid_saved_area_without_opening_selector(self):
        with tempfile.TemporaryDirectory() as directory:
            settings = QSettings(os.path.join(directory, "startup.ini"), QSettings.Format.IniFormat)
            settings.setValue("hover_scan/startup", True)
            settings.setValue("hover_scan/region", QRect(50, 50, 100, 50))
            screen = QApplication.primaryScreen()
            for key, expected in ((self.controller._screen_key(screen), True),
                                  (("missing", 0, 0, 800, 600, 1), False)):
                settings.setValue("hover_scan/screen", list(key))
                window = FakeWindow()
                window.settings = settings
                with patch.object(UnifiedOCR, "reload_settings"), \
                        patch("wordcel.gui.region_selector.RegionSelector.get_region") as selector:
                    controller = UnifiedOCR(window)
                try:
                    self.assertEqual(controller.hover_enabled, expected)
                    selector.assert_not_called()
                finally:
                    controller.shutdown()
                    window.deleteLater()

    def test_saved_scan_area_requires_valid_bounds_and_matching_display(self):
        with tempfile.TemporaryDirectory() as directory:
            self.window.settings = QSettings(os.path.join(directory, "settings.ini"), QSettings.Format.IniFormat)
            screen = QApplication.primaryScreen()
            key = list(self.controller._screen_key(screen))
            region = QRect(screen.geometry().topLeft() + QPoint(20, 20), QRect(0, 0, 100, 50).size())
            moved, scaled, removed = key.copy(), key.copy(), key.copy()
            moved[1] += 1
            scaled[-1] *= 2
            removed[0] = "removed display"
            for saved_region, saved_key in ((None, key), ("invalid", key), (QRect(0, 0, 1, 1), key),
                                            (region, "invalid"), (region, moved), (region, scaled),
                                            (region, removed), (screen.geometry().adjusted(-1, 0, 0, 0), key)):
                with self.subTest(region=saved_region, screen=saved_key):
                    self.window.settings.setValue("hover_scan/region", saved_region)
                    self.window.settings.setValue("hover_scan/screen", saved_key)
                    self.controller._restore_scan_area()
                    self.assertIsNone(self.controller.hover_region)
                    self.assertIsNone(self.controller.hover_screen)

    def test_scan_area_restores_from_another_process(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "settings.ini")
            screen = QApplication.primaryScreen()
            key = self.controller._screen_key(screen)
            region = QRect(screen.geometry().topLeft() + QPoint(20, 20), QRect(0, 0, 100, 50).size())
            subprocess.run([sys.executable, "-c", "\n".join((
                "from PyQt6.QtCore import QRect, QSettings",
                "import sys",
                "settings = QSettings(sys.argv[1], QSettings.Format.IniFormat)",
                f"settings.setValue('hover_scan/region', QRect{region.getRect()!r})",
                f"settings.setValue('hover_scan/screen', {list(key)!r})",
                "settings.sync()",
            )), path], check=True, capture_output=True, text=True)
            self.window.settings = QSettings(path, QSettings.Format.IniFormat)
            self.controller._restore_scan_area()
            self.assertEqual(self.controller.hover_region, region)
            self.assertEqual(self.controller.hover_screen, key)

    def test_hover_capture_requests_full_snapshot_with_area_for_recognition(self):
        from PyQt6.QtGui import QPixmap
        from wordcel.utils.capture import CaptureRequest

        self.enable_hover()
        point = QPoint(100, 100)
        screen = QApplication.primaryScreen()
        geometry = screen.geometry()
        pixmap = QPixmap(geometry.size())
        pixmap.fill()
        self.controller.worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        for platform, excluded in (("win32", True), ("win32", False), ("darwin", False)):
            with self.subTest(platform=platform, excluded=excluded), \
                    patch("wordcel.gui.unified_ocr.sys.platform", platform), \
                    patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=point), \
                    patch.object(QApplication, "activeWindow", return_value=None), \
                    patch("wordcel.utils.capture.windows_screen_geometry", return_value=geometry.getRect()), \
                    patch("wordcel.utils.window_capture.window_at_point", return_value=123), \
                    patch.object(type(screen), "grabWindow", return_value=pixmap):
                native = platform == "win32"
                self.controller._capture_excluded = excluded
                self.controller._update_hover(point)
                self.controller.capture(self.controller.generation, point)
                job = self.controller.worker.queue.get_nowait()
                pixels, request = job[1], job[-2]
                request = pixels if native else request
                self.assertTrue(request.full_snapshot)
                self.assertFalse(request.frozen)
                self.assertEqual(QRect(*request.crop), self.controller.hover_region)
                if native:
                    self.assertIsInstance(pixels, CaptureRequest)
                    self.assertEqual(pixels.source_window, 0)
                    self.assertEqual(pixels.mask_window, 0 if excluded else int(self.window.winId()))
                else:
                    self.assertEqual(pixels.size(), geometry.size())

    def test_hover_refreshes_stationary_area_every_half_second_without_overlapping_jobs(self):
        self.enable_hover()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.gui.unified_ocr.monotonic", return_value=10) as clock, \
                patch.object(self.controller, "hit_latest") as hit, \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.scan()
            self.assertFalse(self.controller.freeze_capture)
            capture.assert_called_once()
            self.controller._last_capture_at = 10
            clock.return_value = 10.3
            self.controller.scan()
            capture.assert_called_once()
            clock.return_value = 10.5
            self.controller.busy = True
            self.controller.scan()
            capture.assert_called_once()
            self.controller.busy = False
            self.controller.scan()
            self.assertEqual(capture.call_count, 2)
            self.assertEqual(hit.call_count, 4)

    def test_hover_exit_rejects_old_results_and_shift_still_scans_outside(self):
        self.enable_hover()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(self.controller, "_request_capture"):
            self.controller.scan()
        generation = self.controller.generation
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(400, 300)), \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.deliver(generation, Mock(), Mock(), "")
            self.window.show_entries.assert_not_called()
            self.controller.scan()
            capture.assert_not_called()
            self.controller.hold_changed(True)
            capture.assert_called_once()
            self.assertTrue(self.controller.freeze_capture)

    def test_hover_bounds_are_fixed_and_never_expand_for_clipped_context(self):
        self.enable_hover()
        point = QPoint(100, 100)
        self.controller._update_hover(point)
        screen = QApplication.primaryScreen()
        self.assertEqual(self.controller._capture_bounds(point, screen.geometry(), self.controller.hover_screen),
                         self.controller.hover_region)
        frame = SimpleNamespace(request=SimpleNamespace(revision=1))
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=point), \
                patch.object(self.controller, "hit_latest"), \
                patch("wordcel.ocr.boundaries.expanded_crop") as expand:
            self.controller.accept_frame(self.controller.generation, frame, "")
        expand.assert_not_called()

    def test_pinned_popup_and_menu_pause_hover(self):
        self.enable_hover()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(self.controller, "_request_capture") as capture:
            self.window.is_pinned = True
            self.controller.scan()
            capture.assert_not_called()
            self.window.is_pinned = False
            with patch.object(QApplication, "activePopupWidget", return_value=Mock()):
                self.controller.scan()
                capture.assert_not_called()
            self.controller.scan()
            capture.assert_called_once()

    def test_cancelled_reselection_retains_area_and_invalidates_pending_work(self):
        self.enable_hover()
        old = self.controller.generation
        region = QRect(self.controller.hover_region)
        self.controller.busy = True
        def cancel(**options):
            self.assertEqual(options, {})
            self.assertTrue(self.controller.session.suspended)
            self.assertFalse(self.controller.timer.isActive())
            self.assertFalse(self.controller.session.accepts(old))
            return None
        with patch("wordcel.gui.region_selector.RegionSelector.get_region", side_effect=cancel):
            self.assertFalse(self.controller.select_scan_area())
        self.assertEqual(self.controller.hover_region, region)
        self.assertTrue(self.controller.timer.isActive())
        self.assertFalse(self.controller.session.suspended)
        self.assertGreater(self.controller.generation, old)
        self.assertFalse(self.controller.busy)

    def test_reselection_replaces_area_and_display_changes_pause_hover(self):
        self.enable_hover()
        replacement = QRect(400, 200, 100, 50)
        with patch("wordcel.gui.region_selector.RegionSelector.get_region", return_value=replacement):
            self.assertTrue(self.controller.select_scan_area())
        self.assertEqual(self.controller.hover_region, replacement)
        self.controller._update_hover(replacement.center())
        self.assertTrue(self.controller.session.scanning())
        self.controller.hover_screen = ("removed display",)
        self.controller._update_hover(replacement.center())
        self.assertFalse(self.controller.session.scanning())

    def test_copy_hover_area_captures_fresh_saved_rectangle_without_the_picker(self):
        controller = self.controller
        controller.hover_enabled = True
        controller.hover_region = QRect(-180, 130, 40, 20)
        screen = Mock()
        screen.name.return_value = "secondary"
        screen.geometry.return_value = QRect(-200, 100, 200, 100)
        screen.devicePixelRatio.return_value = 1.5
        controller.hover_screen = controller._screen_key(screen)
        frames = [QPixmap(300, 150), QPixmap(300, 150)]
        frames[0].fill(Qt.GlobalColor.red)
        frames[1].fill(Qt.GlobalColor.blue)
        screen.grabWindow.side_effect = frames
        controller.worker = Mock()
        with patch.object(QApplication, "screens", return_value=[screen]), \
                patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(500, 300)), \
                patch("wordcel.gui.region_selector.TextRegionSelector.get_image") as picker:
            for color in ("#ff0000", "#0000ff"):
                controller.copy_hover_area()
                revision, image, *_ = controller.worker.copy_passage.call_args.args[0]
                self.assertLess(revision, 0)
                self.assertEqual((image.width(), image.height()), (60, 30))
                self.assertEqual(image.pixelColor(0, 0).name(), color)
                self.assertTrue(controller._copy_pending[3])
                controller._cancel_passage()
        picker.assert_not_called()
        self.assertEqual(screen.grabWindow.call_count, 2)

    def test_tray_enable_cancel_is_unchecked_and_reselection_is_disabled(self):
        from PyQt6.QtWidgets import QMenu
        menu = QMenu()
        self.controller.holding = False
        before = menu.addAction("Translate")
        self.controller.add_tray_actions(menu, before)
        copy, hover, area, copy_hover, _ = menu.actions()
        self.assertEqual([action.text() for action in menu.actions()[:-1]],
                         ["Grab text…", "Hover scan", "Select hover scan area…", "Copy hover area"])
        self.assertTrue(copy.isEnabled())
        self.assertFalse(hover.isChecked())
        self.assertFalse(area.isEnabled())
        self.assertFalse(copy_hover.isEnabled())
        with patch("wordcel.gui.region_selector.RegionSelector.get_region", return_value=None):
            hover.trigger()
            self.app.processEvents()
        menu.aboutToShow.emit()
        self.assertFalse(hover.isChecked())
        self.assertFalse(self.controller.hover_enabled)
        self.assertFalse(area.isEnabled())
        menu.deleteLater()

    def test_visible_manual_search_pauses_hover(self):
        self.enable_hover()
        self.window._peek = False
        self.window.show()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.scan()
        capture.assert_not_called()
        self.assertFalse(self.controller.session.scanning())

    def test_macos_hidden_search_with_stale_focus_allows_hover_scan(self):
        self.enable_hover()
        self.window._peek = False
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(QApplication, "activeWindow", return_value=self.window), \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.scan()
        capture.assert_called_once()

    def test_hover_can_run_with_all_scan_shortcuts_disabled(self):
        self.enable_hover()
        self.controller.input = SimpleNamespace(activation=Mock(), pin_ready=threading.Event(),
                                               pin_pending=threading.Event(), shutdown=Mock(),
                                               set_pin_shortcut=Mock())
        self.window.settings = SimpleNamespace(value=lambda name, default, kind=None:
                                             "" if name.endswith("/scan_bindings") else default,
                                             contains=lambda name: False)
        self.controller.reload_settings()
        self.assertTrue(self.controller.enabled)
        self.controller.input.activation.set_bindings.assert_called_once_with("")
        self.controller.set_hover_enabled(False)
        self.assertFalse(self.controller.enabled)

    def test_hover_dismissal_stays_closed_until_pointer_leaves_and_returns(self):
        self.enable_hover()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.scan()
            self.controller.dismiss()
            self.controller.scan()
            capture.assert_called_once()
            self.assertTrue(self.controller.timer.isActive())
            with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(400, 300)):
                self.controller.scan()
            self.controller.scan()
            self.assertEqual(capture.call_count, 2)

    def test_outside_click_resumes_hover_at_same_word_and_other_words_in_zone(self):
        self.enable_hover()
        self.window.setGeometry(400, 300, 200, 100)
        with patch('wordcel.gui.unified_ocr.QCursor.pos', return_value=QPoint(100, 100)) as cursor, \
                patch.object(self.controller, '_request_capture') as capture:
            self.controller._update_hover(cursor.return_value)
            self.window.show()
            self.window.pin.setChecked(True)
            self.controller.scan()
            capture.assert_not_called()
            self.controller.outside_click()
            self.assertFalse(self.window.isVisible())
            self.assertFalse(self.window.is_pinned)
            self.assertFalse(self.controller.session.hover_dismissed)
            for point in (QPoint(100, 100), QPoint(200, 100)):
                cursor.return_value = point
                self.controller.scan()
            self.assertEqual(capture.call_count, 2)

    def test_popup_hide_keeps_hover_scanning_inside_area(self):
        self.enable_hover()
        self.controller.input = SimpleNamespace(visible=threading.Event(), pin_ready=threading.Event(),
                                               pin_pending=threading.Event(), shutdown=Mock())
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)) as cursor, \
                patch.object(self.controller, "_request_capture") as capture:
            self.controller.scan()
            self.window.show()
            old = self.controller.generation
            self.window.hide()
            self.assertGreater(self.controller.generation, old)
            self.assertTrue(self.controller.session.scanning())
            cursor.return_value = QPoint(200, 100)
            self.controller._last_capture_at = 0
            self.controller.scan()
            self.assertEqual(capture.call_count, 2)
            self.assertTrue(self.controller.session.accepts(self.controller.generation))

    def test_programmatic_search_invalidates_pending_ocr(self):
        generation = self.controller.generation
        self.window.search.setText("typed lookup")
        self.assertGreater(self.controller.generation, generation)
        with patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.deliver(generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()
        self.window.set_context.assert_not_called()

    def test_old_frame_completion_cannot_unlock_new_capture(self):
        old = self.controller.generation
        self.controller.busy = True
        self.controller.invalidate()
        self.controller.busy = True
        self.controller.accept_frame(old, None, "obsolete error")
        self.assertTrue(self.controller.busy)
        self.window.show_message.assert_not_called()

    def test_cancelled_capture_clears_temporary_hide_without_touching_new_work(self):
        old = self.controller.generation
        self.controller._capture_hidden = self.window._capture_visibility = True
        self.controller.invalidate()
        self.assertFalse(self.controller._capture_hidden)
        self.assertFalse(self.window._capture_visibility)
        self.controller.busy = True
        self.controller.capture(old, QPoint(10, 10))
        self.assertTrue(self.controller.busy)

    def test_fresh_hold_from_pinned_result_is_not_a_user_dismissal(self):
        self.controller.input = SimpleNamespace(visible=threading.Event(), pin_ready=threading.Event(),
                                               pin_pending=threading.Event(), shutdown=Mock())
        self.window.show()
        self.window.pin.setChecked(True)
        self.controller.holding = False
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(self.controller, "scan") as scan:
            self.controller.hold_changed(True)
            self.assertFalse(self.window.is_pinned)
            self.assertTrue(self.controller.holding)
            self.assertFalse(self.controller._dismissed_hold)
            scan.assert_called_once()

    def test_boundary_recovery_looks_up_each_frame_before_two_retries(self):
        frame = SimpleNamespace(request=SimpleNamespace(revision=1))
        events = []
        with patch.object(self.controller, "_valid_frame", return_value=True), \
                patch("wordcel.ocr.boundaries.expanded_crop", return_value=(0, 0, 1800, 720)), \
                patch.object(self.controller, "_request_capture", side_effect=lambda *args: events.append("capture")) as capture, \
                patch.object(self.controller, "hit_latest", side_effect=lambda *args: events.append("hit")) as hit:
            for _ in range(4):
                self.controller.accept_frame(self.controller.generation, frame, "")
            self.assertEqual(capture.call_count, 2)
            self.assertEqual(hit.call_count, 4)
            self.assertEqual(events, ["hit", "capture", "hit", "capture", "hit", "hit"])
            self.controller.invalidate()
            self.assertEqual(self.controller._crop_retries, 0)

    def test_stale_or_pinned_delivery_preserves_context(self):
        self.controller.deliver(-1, Mock(), Mock(), "")
        self.window.is_pinned = True
        self.controller.deliver(self.controller.generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()
        self.window.set_context.assert_not_called()

    def test_active_manual_search_cannot_be_replaced_by_ocr(self):
        self.window._peek = False
        self.window.show()
        with patch.object(QApplication, "activeWindow", return_value=self.window):
            self.controller.deliver(self.controller.generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()

    def test_macos_hidden_search_with_stale_active_window_accepts_ocr(self):
        self.window._peek = False
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch.object(QApplication, "activeWindow", return_value=self.window):
            self.controller.deliver(self.controller.generation, Mock(entries=(Mock(),)),
                                    ContextHit("kitap", "kitap ev", 0, 5), "")
        self.window.show_entries.assert_called_once()

    def test_windows_active_search_guard_is_preserved_when_hidden(self):
        self.window._peek = False
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch.object(QApplication, "activeWindow", return_value=self.window):
            self.controller.deliver(self.controller.generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()

    def test_ocr_miss_hides_previous_preview_without_ending_hold(self):
        from wordcel.dictionary.search import SearchResult
        self.window.show()
        with patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.deliver(self.controller.generation, SearchResult("unknown", "tr", "en"),
                                    ContextHit("unknown", "unknown text", 0, 7), "")
        self.assertFalse(self.window.isVisible())
        self.assertTrue(self.controller.holding)
        self.assertFalse(self.controller._dismissed_hold)
        self.window.show_entries.assert_not_called()
        self.window.set_context.assert_not_called()
        with patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.deliver(self.controller.generation, Mock(entries=(Mock(),)),
                                    ContextHit("kitap", "kitap ev", 0, 5), "")
        self.window.show_entries.assert_called_once()

    def test_rejected_popup_update_does_not_replace_sentence(self):
        self.window.show_entries.return_value = False
        with patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.deliver(self.controller.generation, Mock(), ContextHit("kitap", "kitap ev", 0, 5), "")
        self.window.show_entries.assert_called_once()
        self.window.set_context.assert_not_called()

    def test_release_timer_hides_only_unpinned_ocr_peeks(self):
        self.controller.holding = False
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(self.window, "hide") as hide:
            self.window._peek = False
            self.controller.finish_peek()
            hide.assert_not_called()
            self.window._peek = True
            self.controller.finish_peek()
            hide.assert_called_once_with()

    def test_release_timer_defers_to_configured_cursor_grace_area(self):
        self.controller.holding = False
        self.window.settings = SimpleNamespace(value=lambda *args: True, contains=lambda name: False)
        self.window._check_cursor_leave = Mock()
        with patch('wordcel.gui.unified_ocr.QCursor.pos', return_value=QPoint(-100, -100)), \
                patch.object(self.window, 'hide') as hide:
            self.controller.finish_peek()
            self.window._check_cursor_leave.assert_called_once_with()
            hide.assert_not_called()

    def test_entry_and_exit_rearm_preview_grace(self):
        from PyQt6.QtCore import QEvent
        self.controller.holding = False
        self.controller.leave_timer.start()
        self.controller.eventFilter(self.window, QEvent(QEvent.Type.Enter))
        self.assertFalse(self.controller.leave_timer.isActive())
        self.controller.eventFilter(self.window, QEvent(QEvent.Type.Leave))
        self.assertTrue(self.controller.leave_timer.isActive())
        self.window.pin.setChecked(True)
        self.controller.eventFilter(self.window, QEvent(QEvent.Type.Leave))
        self.assertFalse(self.controller.leave_timer.isActive())

    def test_escape_visibility_follows_show_and_hide(self):
        self.controller.input = SimpleNamespace(visible=threading.Event(), shutdown=Mock())
        self.window.show()
        self.assertTrue(self.controller.input.visible.is_set())
        self.window.hide()
        self.assertFalse(self.controller.input.visible.is_set())

    def test_dismiss_does_not_reopen_until_activation_is_released(self):
        self.controller.dismiss()
        with patch.object(self.controller, "scan") as scan:
            self.controller.hold_changed(True)
            scan.assert_not_called()
            self.controller.hold_changed(False)
            self.controller.hold_changed(True)
            scan.assert_called_once_with()

    def test_permission_failure_unchecks_scan_and_keeps_text_search_available(self):
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch("wordcel.utils.macos.require_screen_capture_permission", side_effect=RuntimeError("Screen Recording")):
            self.controller.set_enabled(True)
        self.assertFalse(self.controller.enabled)
        self.assertFalse(self.window.scan_toggle.isChecked())
        self.assertTrue(self.window.search.isEnabled())
        self.window.show_message.assert_called_once_with("Screen Recording")

    @patch("wordcel.gui.unified_ocr.sys.platform", "darwin")
    def test_permission_failure_retries_once_after_returning_from_settings(self):
        with patch("wordcel.utils.macos.require_screen_capture_permission",
                      side_effect=RuntimeError("Screen Recording")):
            self.controller.set_enabled(True)
        self.assertTrue(self.controller._permission_retry_pending)
        with patch("wordcel.utils.macos.privacy_permission_granted", return_value=False), \
                patch.object(self.controller, "set_enabled") as retry:
            self.controller.application_state_changed(Qt.ApplicationState.ApplicationActive)
            retry.assert_not_called()
        with patch("wordcel.utils.macos.privacy_permission_granted", return_value=True), \
                patch.object(self.controller, "set_enabled") as retry:
            self.controller.application_state_changed(Qt.ApplicationState.ApplicationActive)
            retry.assert_called_once_with(True, request_access=False, _permission_retry=True)
            retry.reset_mock()
            self.controller.application_state_changed(Qt.ApplicationState.ApplicationActive)
            retry.assert_not_called()

    def test_disabling_scan_bindings_clears_pending_permission_retry(self):
        settings = Mock()
        settings.contains.return_value = False
        settings.value.side_effect = lambda key, default=None, *args, **kwargs: (
            "" if key.endswith("/scan_bindings") else default)
        self.window.settings = settings
        self.controller.enabled = False
        self.controller._permission_retry_pending = True
        self.controller._permission_retry_features = {"screen_recording"}
        self.controller.reload_settings()
        self.assertFalse(self.controller._permission_retry_pending)
        self.assertEqual(self.controller._permission_retry_features, set())

    def test_startup_requests_screen_permission_only_for_enabled_scan(self):
        for bindings in ("shift", ""):
            with self.subTest(bindings=bindings):
                window = FakeWindow()
                window.settings = Mock()
                window.settings.contains.return_value = False
                window.settings.value.side_effect = lambda key, default=None, *args: (
                    bindings if key.endswith("/scan_bindings") else default)
                with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                        patch("wordcel.utils.macos.require_screen_capture_permission",
                              side_effect=RuntimeError("Screen Recording")) as permission:
                    controller = UnifiedOCR(window)
                if bindings:
                    permission.assert_called_once_with(request_access=True)
                else:
                    permission.assert_not_called()
                controller.shutdown()
                window.deleteLater()

    def test_capture_bounds_remain_stable_for_nearby_words(self):
        geometry = QRect(0, 0, 1920, 1080)
        first = self.controller._capture_bounds(QPoint(800, 500), geometry, ("display", 1.0))
        nearby = self.controller._capture_bounds(QPoint(830, 520), geometry, ("display", 1.0))
        self.assertEqual(first, nearby)
        edge = QPoint(first.right() - 10, first.center().y())
        shifted = self.controller._capture_bounds(edge, geometry, ("display", 1.0))
        self.assertNotEqual(first, shifted)
        self.assertTrue(shifted.contains(edge))

    def test_pointer_retest_skips_capture_until_frame_expires(self):
        from wordcel.ocr.frames import RecognizedFrame
        from wordcel.utils.capture import CaptureRequest
        controller = self.controller
        controller.freeze_while_held = False
        controller.capture_region = QRect(0, 0, 400, 200)
        controller._last_capture_at = 10
        controller.worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        controller.hit_worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        screen = QApplication.primaryScreen()
        geometry = screen.geometry()
        request = CaptureRequest(1, screen.name(), (geometry.x(), geometry.y(), geometry.width(), geometry.height()),
                                 (0, 0, 400, 200), screen.devicePixelRatio(), controller.generation)
        controller.frame = RecognizedFrame(request, tuple(recognized()), "tr", (), 1, 10)
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.gui.unified_ocr.monotonic", return_value=10.05) as clock, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as capture:
            controller.scan()
            capture.assert_not_called()
            self.assertEqual(controller.hit_worker.queue.get_nowait()[2].query, "kitap")
            self.assertTrue(controller.worker.queue.empty())
            controller.busy = False
            controller.last_point = QPoint(100, 100)
            clock.return_value = 10.3
            controller.scan()
            capture.assert_called_once()

    def test_capture_exclusion_is_reused_and_restored_when_pinned(self):
        self.window.show()
        self.controller._capture_excluded = True
        self.controller._capture_exclusion_handle = int(self.window.winId()) if sys.platform == "win32" else None
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.utils.capture.exclude_from_capture", return_value=True) as exclude, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot"):
            self.controller.scan()
            exclude.assert_not_called()
            self.window.pin.setChecked(True)
            exclude.assert_called_once_with(self.window, False)

    def test_supported_capture_excludes_popup_without_hiding_it(self):
        self.window.show()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.utils.capture.exclude_from_capture", return_value=True) as exclude, \
                patch.object(self.window, "hide") as hide, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as dispatch:
            self.controller.scan()
            hide.assert_not_called()
            self.assertTrue(self.window.isVisible())
            self.assertEqual(dispatch.call_args.args[0], 0)
            self.controller.restore_capture_visibility()
            self.assertEqual([c.args[1] for c in exclude.call_args_list], [True, False])

    def test_failed_exclusion_clears_old_preview_once_for_hover_but_not_shift(self):
        controller = self.controller
        controller.worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        screen = QApplication.primaryScreen()
        for hover, overlapping in ((True, True), (True, False), (False, True), (False, False)):
            if hover:
                self.enable_hover()
            else:
                controller.hover_enabled = controller.session.hovering = False
                controller.holding = True
            with self.subTest(hover=hover, overlapping=overlapping), \
                    patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                    patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(100, 100)), \
                    patch.object(QApplication, "activeWindow", return_value=None), \
                    patch("wordcel.utils.capture.windows_screen_geometry", return_value=screen.geometry().getRect()), \
                    patch("wordcel.utils.window_capture.window_at_point", side_effect=AssertionError("Unexpected WGC")), \
                    patch("wordcel.utils.capture.exclude_from_capture", return_value=False) as exclude, \
                    patch("wordcel.gui.unified_ocr.QTimer.singleShot") as dispatch, \
                    patch.object(self.window, "hide", wraps=self.window.hide) as hide, \
                    patch.object(type(screen), "grabWindow") as grab:
                self.window.setGeometry(QRect(200, 100, 300, 200) if overlapping else QRect(400, 350, 300, 200))
                self.window.show()
                controller._capture_exclusion_handle = None
                for _ in range(3):
                    controller.busy = False
                    controller._last_capture_at = 0
                    controller.scan()
                    delay, callback = dispatch.call_args.args
                    self.assertEqual(delay, 0)
                    callback()
                    job = controller.worker.queue.get_nowait()
                    self.assertEqual(job[1].source_window, 0)
                    self.assertEqual(job[1].mask_window, int(self.window.winId()))
                    self.assertEqual(self.window.isVisible(), not hover)
                exclude.assert_called_once()
                self.assertEqual(hide.call_count, int(hover))
                grab.assert_not_called()

    def test_capture_error_is_visible_when_popup_is_hidden(self):
        from wordcel.utils.capture import CaptureRequest
        request = CaptureRequest(1, "screen", (0, 0, 800, 600), (0, 0, 400, 200), 1,
                                 self.controller.generation, source_window=123)
        with patch("PyQt6.QtWidgets.QToolTip.showText") as notify:
            self.controller.accept_frame(self.controller.generation, request, "This window cannot be captured.")
        notify.assert_called_once()
        self.assertEqual(notify.call_args.args[1], "This window cannot be captured.")
        self.assertFalse(self.window.isVisible())

    def test_hotkey_capture_without_exclusion_uses_desktop_even_with_hidden_popup(self):
        controller = self.controller
        controller.worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch("wordcel.utils.window_capture.window_at_point", side_effect=AssertionError("Unexpected WGC")):
            controller.capture(controller.generation, QPoint(100, 100))
        request = controller.worker.queue.get_nowait()[1]
        self.assertEqual(request.source_window, 0)
        self.assertEqual(request.mask_window, int(self.window.winId()))
        self.assertFalse(self.window.isVisible())

    def test_window_capture_failure_does_not_return_to_hide_fallback(self):
        from wordcel.utils.capture import CaptureRequest
        request = CaptureRequest(1, "screen", (0, 0, 800, 600), (0, 0, 400, 200), 1,
                                 self.controller.generation, source_window=123)
        self.window.show()
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch.object(self.window, "hide") as hide, \
                patch.object(self.controller, "_request_capture") as retry:
            self.controller.accept_frame(self.controller.generation, request, "This window cannot be captured.")
            hide.assert_not_called()
            retry.assert_not_called()
            self.assertTrue(self.window.isVisible())
            self.window.show_message.assert_called_once_with("This window cannot be captured.")

    def test_new_native_popup_handle_retries_exclusion(self):
        self.controller._capture_exclusion_handle = -1
        self.controller._capture_excluded = True
        with patch("wordcel.gui.unified_ocr.sys.platform", "win32"), \
                patch("wordcel.utils.capture.exclude_from_capture", return_value=False) as exclude, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot"):
            self.controller._request_capture(QPoint(100, 100))
        exclude.assert_called_once_with(self.window, True)
        self.assertFalse(self.controller._capture_excluded)

    def test_new_scan_replaces_pinned_result(self):
        self.window.show()
        self.window.pin.setChecked(True)
        self.controller.holding = False
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(self.controller, "scan") as scan:
            self.controller.hold_changed(True)
            self.assertFalse(self.window.is_pinned)
            scan.assert_called_once()

    def test_explicit_scan_outside_focused_search_resumes_ocr(self):
        self.window._peek = False
        self.window.show()
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=self.window), \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as dispatch:
            self.controller.scan()
        self.assertFalse(self.window.isVisible())
        self.assertTrue(self.controller.busy)
        dispatch.assert_called_once()

    def test_search_keeps_focus_for_inside_trigger_and_automatic_scan(self):
        self.window._peek = False
        self.window.show()
        with patch.object(QApplication, "activeWindow", return_value=self.window), \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as dispatch:
            with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=self.window.geometry().center()):
                self.controller.scan()
            self.controller.holding = False
            self.controller.auto_scan = True
            with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)):
                self.controller.scan()
        self.assertTrue(self.window.isVisible())
        dispatch.assert_not_called()

    def test_active_ocr_preview_stays_visible_during_held_scan(self):
        self.window.show()
        self.controller.busy = True
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=self.window):
            self.controller.scan()
        self.assertTrue(self.window.isVisible())
        self.assertTrue(self.controller.holding)

    def test_active_ocr_preview_accepts_new_results(self):
        self.window.show()
        result = SimpleNamespace(entries=[Mock()], text="kitap", source="tr", kanji=[])
        hit = ContextHit("kitap", "kitap", 0, 5)
        with patch.object(QApplication, "activeWindow", return_value=self.window):
            self.controller.deliver(self.controller.generation, result, hit, "")
        self.window.show_entries.assert_called_once_with(result.entries, text="kitap", source="tr",
                                                         peek=True, kanji=[])

    def test_vertical_delivery_passes_orientation_without_ocr_box_placement(self):
        from wordcel.ocr.context import hit_paragraphs
        from wordcel.ocr.frames import RecognizedFrame
        from wordcel.utils.capture import CaptureRequest
        box = BoundingBox(.5, .5, .125, .5)
        paragraphs = (Paragraph('日本', [Word('日本', '', box)], box, True),)
        request = CaptureRequest(1, 'display', (-1600, -200, 1600, 1000),
                                 (-1200, 100, 800, 400), 1.5, self.controller.generation)
        frame = RecognizedFrame(request, paragraphs, 'ja', (), 1, 10, (1200, 600))
        self.controller.frame = frame
        hit = hit_paragraphs(paragraphs, (.5, .5), 'ja')
        result = SimpleNamespace(entries=[Mock()], text=hit.query, source='ja', kanji=[])
        with patch('wordcel.gui.unified_ocr.QCursor.pos', return_value=QPoint(-800, 300)), \
                patch.object(self.controller, '_valid_frame', return_value=True), \
                patch.object(QApplication, 'activeWindow', return_value=None):
            self.controller.deliver(self.controller.generation, result, (frame, hit), '')
        self.assertTrue(self.window.show_entries.call_args.kwargs['vertical'])

    def test_ocr_hides_analysis_only_misses(self):
        from wordcel.dictionary.search import SearchResult
        from wordcel.language.turkish_analyzer import TrAnalysis
        for word, lemma in (('Turkish', 'Turkish'), ('cevrimizi', 'cevir')):
            with self.subTest(word=word):
                self.window.show()
                result = SearchResult(word, 'tr', 'en', analyses=(TrAnalysis(lemma, 'NOUN'),),
                                      message='No dictionary entry.')
                hit = ContextHit(word, word, 0, len(word), 'tr')
                with patch.object(QApplication, 'activeWindow', return_value=None):
                    self.controller.deliver(self.controller.generation, result, hit, '')
                self.window.show_entries.assert_not_called()
                self.assertFalse(self.window.isVisible())

    def test_ocr_keeps_suggestions_and_grammar_without_a_definition(self):
        from wordcel.dictionary.search import SearchResult
        from wordcel.language.turkish_analyzer import TrAnalysis
        hit = ContextHit('cevrimizi', 'cevrimizi', 0, 9, 'tr')
        result = SearchResult('cevrimizi', 'tr', 'en', analyses=(TrAnalysis('cevir', 'NOUN'),),
                              suggestions=('çevirmek',), message='No dictionary entry.')
        with patch.object(QApplication, 'activeWindow', return_value=None):
            self.controller.deliver(self.controller.generation, result, hit, '')
        self.assertEqual(self.window.show_entries.call_args.kwargs['analyses'], result.analyses)
        result = SearchResult('kitpa', 'tr', 'en', suggestions=('kitap',))
        with patch.object(QApplication, 'activeWindow', return_value=None):
            self.controller.deliver(self.controller.generation, result, hit, '')
        self.assertEqual(self.window.show_entries.call_args.kwargs['suggestions'], ('kitap',))

    def test_outside_click_dismisses_pinned_popup(self):
        self.window.show()
        self.window.pin.setChecked(True)
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)):
            self.controller.outside_click()
        self.assertFalse(self.window.isVisible())

    def test_clicking_history_does_not_restore_external_source_focus(self):
        history = QWidget()
        history.setGeometry(600, 200, 300, 300)
        self.window.setGeometry(0, 0, 300, 200)
        self.window.show()
        self.window.pin.setChecked(True)
        history.show()
        try:
            with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=history.frameGeometry().center()), \
                    patch.object(self.controller, "dismiss") as dismiss:
                self.controller.outside_click()
            dismiss.assert_not_called()
        finally:
            history.close()
            history.deleteLater()

    def test_empty_scan_bindings_disable_ocr_without_affecting_search(self):
        values = {"profiles/tr/scan_bindings": ""}
        self.window.settings = SimpleNamespace(value=lambda name, default, kind=None: values.get(name, default),
                                               contains=lambda name: name in values)
        self.controller.reload_settings()
        self.assertFalse(self.controller.enabled)
        self.assertTrue(self.window.search.isEnabled())

    def test_capture_bounds_reset_for_mode_screen_and_scale_changes(self):
        geometry = QRect(0, 0, 1920, 1080)
        point = QPoint(800, 500)
        first = self.controller._capture_bounds(point, geometry, ("display", 1.0))
        self.window.mode_changed.emit("ja")
        self.assertIsNone(self.controller.capture_region)
        self.controller._capture_bounds(point, geometry, ("display", 1.0))
        second = self.controller._capture_bounds(point + QPoint(20, 0), geometry, ("display", 2.0))
        self.assertNotEqual(first, second)
        monitor = QRect(-1920, 0, 1920, 1080)
        third = self.controller._capture_bounds(QPoint(-900, 500), monitor, ("other", 2.0))
        self.assertTrue(monitor.contains(third))
        self.assertTrue(third.contains(QPoint(-900, 500)))

    def test_preview_stays_anchored_while_pointer_moves_and_inference_runs(self):
        self.window.show()
        self.controller.busy = True
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.follow_cursor()
            self.window._place.assert_not_called()
            self.window.pin.setChecked(True)
            self.controller.follow_cursor()
            self.window._place.assert_not_called()
            self.controller.hold_changed(False)
            self.controller.finish_peek()
        self.assertTrue(self.window.isVisible())

    def test_pending_pin_wins_over_key_release_and_stale_ocr(self):
        self.window.show()
        generation = self.controller.generation
        self.controller.hold_changed(False)
        self.controller.pin_requested()
        self.assertTrue(self.window.is_pinned)
        self.assertFalse(self.controller.leave_timer.isActive())
        self.controller.deliver(generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()
        self.window.set_context.assert_not_called()

    def test_manual_result_never_follows_or_accepts_global_pin(self):
        self.window.show()
        self.window._peek = False
        with patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.follow_cursor()
            self.controller.pin_requested()
        self.window._place.assert_not_called()
        self.assertFalse(self.window.is_pinned)

    def test_scanning_requires_held_trigger_even_with_legacy_hover_flag(self):
        self.controller.holding = False
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.gui.unified_ocr.monotonic", return_value=10) as clock, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as capture:
            self.controller.scan()
            capture.assert_not_called()
            self.controller.auto_scan = True
            self.controller.scan()
            capture.assert_not_called()
            clock.return_value = 12
            self.controller.scan()
            capture.assert_not_called()

    def test_dismissed_scan_requires_release_and_new_trigger(self):
        with patch("wordcel.gui.unified_ocr.QCursor.pos", return_value=QPoint(-100, -100)) as cursor, \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("wordcel.gui.unified_ocr.monotonic", return_value=10) as clock, \
                patch("wordcel.gui.unified_ocr.QTimer.singleShot") as capture:
            self.controller.dismiss()
            self.controller.scan()
            clock.return_value = 15
            self.controller.scan()
            capture.assert_not_called()
            cursor.return_value = QPoint(-150, -100)
            self.controller.scan()
            capture.assert_not_called()
            clock.return_value = 15.4
            self.controller.scan()
            capture.assert_not_called()
            self.controller.hold_changed(False)
            self.controller.hold_changed(True)
            self.assertEqual(capture.call_count, 1)

    def test_capture_restores_previous_preview_while_worker_runs(self):
        self.controller.freeze_while_held = False
        self.window.show()
        self.controller._capture_hidden = True
        self.window.hide()
        screen = Mock()
        screen.geometry.return_value = QRect(0, 0, 100, 50)
        screen.name.return_value = "fixture"
        from PyQt6.QtGui import QPixmap
        pixmap = QPixmap(100, 50)
        pixmap.fill()
        screen.grabWindow.return_value = pixmap
        self.controller.worker = SimpleNamespace(queue=Queue(), stop=Mock(), join=Mock())
        with patch("wordcel.gui.unified_ocr.sys.platform", "darwin"), \
                patch.object(QApplication, "screenAt", return_value=screen), \
                patch.object(QApplication, "activeWindow", return_value=None):
            self.controller.capture(self.controller.generation, QPoint(50, 25))
        self.assertTrue(self.window.isVisible())
        self.assertEqual(self.controller.worker.queue.qsize(), 1)
        self.assertIsInstance(self.controller.worker.queue.get_nowait()[1], QImage)

    def test_pin_during_capture_gap_restores_preview_and_rejects_pending_capture(self):
        self.controller.input = SimpleNamespace(visible=threading.Event(), pin_ready=threading.Event(),
                                                pin_pending=threading.Event(), shutdown=Mock())
        self.window.show()
        generation = self.controller.generation
        self.controller._capture_hidden = True
        self.window.hide()
        self.controller._sync_pin_ready()
        self.assertTrue(self.controller.input.visible.is_set())
        self.assertTrue(self.controller.input.pin_ready.is_set())
        self.controller.pin_requested()
        self.assertTrue(self.window.isVisible())
        self.assertTrue(self.window.is_pinned)
        with patch.object(QApplication, "screenAt") as capture:
            self.controller.capture(generation, QPoint(0, 0))
        capture.assert_not_called()
        self.assertTrue(self.window.isVisible())

    def test_modal_settings_prevent_global_pinning(self):
        self.controller.input = SimpleNamespace(visible=threading.Event(), pin_ready=threading.Event(),
                                                pin_pending=threading.Event(), shutdown=Mock())
        self.window.show()
        with patch.object(QApplication, "activeModalWidget", return_value=Mock()):
            self.controller._sync_pin_ready()
            self.assertFalse(self.controller.input.pin_ready.is_set())
            self.controller.pin_requested()
        self.assertFalse(self.window.is_pinned)

    def test_escape_from_global_input_waits_for_menus_and_dialogs(self):
        self.controller.input = SimpleNamespace(escape_dismiss_blocked=threading.Event(), shutdown=Mock())
        with patch.object(QApplication, "activePopupWidget", return_value=Mock()):
            self.controller._sync_escape_state()
            self.assertTrue(self.controller.input.escape_dismiss_blocked.is_set())
            with patch.object(self.controller, "dismiss") as dismiss:
                self.controller._dismiss_from_input()
            dismiss.assert_not_called()

        self.controller.input.escape_dismiss_blocked.clear()
        with patch.object(QApplication, "activePopupWidget", return_value=None), \
                patch.object(QApplication, "activeModalWidget", return_value=None), \
                patch.object(QApplication, "activeWindow", return_value=self.window), \
                patch.object(self.controller, "dismiss") as dismiss:
            self.controller._dismiss_from_input()
            self.app.processEvents()
        dismiss.assert_called_once_with()

    def test_close_button_suppresses_reopen_for_current_hold(self):
        self.window.show()
        self.window.dismiss_button.click()
        self.assertFalse(self.window.isVisible())
        self.assertTrue(self.controller._dismissed_hold)
        with patch.object(self.controller, "scan") as scan:
            self.controller.hold_changed(True)
        scan.assert_not_called()

    def test_provider_setting_change_invalidates_inflight_result(self):
        values = {f"profiles/{self.window.preferred_foreign}/ocr_provider": "screenai", "screenai_directory": "local/component"}
        self.window.settings = SimpleNamespace(value=lambda name, default, kind=None: values.get(name, default),
                                               contains=lambda name: name in values)
        generation = self.controller.generation
        self.window.scan_settings_changed.emit()
        self.assertGreater(self.controller.generation, generation)
        self.assertEqual((self.controller.profile_ocr_provider, self.controller.screenai_directory),
                         ("screenai", "local/component"))
        self.controller.deliver(generation, Mock(), Mock(), "")
        self.window.show_entries.assert_not_called()


if __name__ == "__main__":
    unittest.main()
