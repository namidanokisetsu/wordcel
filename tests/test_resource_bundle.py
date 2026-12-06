from contextlib import closing
import hashlib
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch
import zipfile

from wordcel.dictionary.library import Library, import_yomitan
from wordcel.resource_bundle import export_bundle, import_bundle


class ResourceBundleTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.source, self.destination = self.root / "source", self.root / "destination"
        self.archive = self.root / "resources.zip"
        self.cancelled = threading.Event()
        dictionary = self.root / "words.zip"
        with zipfile.ZipFile(dictionary, "w") as bundle:
            bundle.writestr("index.json", json.dumps({"title": "Words", "format": 3, "sourceLanguage": "en"}))
            bundle.writestr("term_bank_1.json", json.dumps([["word", "", "", "", 0, ["meaning"]]]))
        self.pack = import_yomitan(dictionary, self.source / "library")
        self.runtime = self.source / "data/translation/runtime-fixture/llama-server.exe"
        self.runtime.parent.mkdir(parents=True)
        self.runtime.write_bytes(b"fixture")
        (self.source / "data/settings.json").write_text("private settings")
        self.export()

    def kwargs(self, root):
        return dict(data_root=root / "data", cache_root=root / "cache")

    def source_paddle(self, root):
        from wordcel.optional_runtimes import SOURCE_PADDLE_MARKER, source_runtime_root
        engine = source_runtime_root("paddle", root / "data")
        (engine / "site/cv2").mkdir(parents=True)
        (engine / "site/cv2/__init__.py").write_bytes(b"OWNER = 'contrib'\n")
        (engine / "site/cv2/cv2.abi3.so").write_bytes(b"fixture")
        for distribution, version in {
                "opencv_contrib_python": "4.10.0.84", "paddlepaddle": "3.2.2",
                "paddleocr": "3.7.0", "paddlex": "3.7.2"}.items():
            metadata = engine / f"site/{distribution}-{version}.dist-info/METADATA"
            metadata.parent.mkdir()
            metadata.write_text(f"Name: {distribution}\nVersion: {version}\n")
        for package in ("paddle", "paddleocr", "paddlex"):
            package_dir = engine / "site" / package
            package_dir.mkdir()
            (package_dir / "__init__.py").write_bytes(b"# fixture\n")
        (engine / "complete.json").write_text(json.dumps(SOURCE_PADDLE_MARKER))
        return engine

    def export(self, progress=lambda text: None):
        export_bundle(self.archive, self.source / "library", progress, self.cancelled, **self.kwargs(self.source))

    def restore(self):
        import_bundle(self.archive, self.destination / "library", lambda text: None, self.cancelled, **self.kwargs(self.destination))

    def rewrite(self, transform):
        with zipfile.ZipFile(self.archive) as bundle:
            files = {item.filename: bundle.read(item) for item in bundle.infolist()}
        transform(files)
        with zipfile.ZipFile(self.archive, "w") as bundle:
            for name, data in files.items():
                bundle.writestr(name, data)

    def test_round_trip_without_network_preserves_dictionary_and_runtime(self):
        with patch("urllib.request.urlopen", side_effect=AssertionError("Offline import must not download")):
            self.restore()
            self.restore()
        with closing(Library(self.destination / "library")) as library:
            self.assertEqual(library.packs[0][1]["title"], "Words")
        self.assertEqual((self.destination / "data/translation/runtime-fixture/llama-server.exe").read_bytes(), b"fixture")
        self.assertFalse((self.destination / "data/settings.json").exists())

    def test_source_paddle_engine_round_trips_as_managed_resource(self):
        self.source_paddle(self.source)
        with patch("wordcel.optional_runtimes.manifest", return_value=None):
            self.export()
            self.restore()
        from wordcel.optional_runtimes import source_runtime_root
        engine = source_runtime_root("paddle", self.destination / "data")
        self.assertTrue((engine / "complete.json").is_file())
        self.assertTrue((engine / "site/cv2/cv2.abi3.so").is_file())
        for package in ("paddle", "paddleocr", "paddlex"):
            self.assertTrue((engine / "site" / package / "__init__.py").is_file())

    def test_corrupt_resource_does_not_publish_any_files(self):
        def corrupt(files):
            key = next(name for name in files if name != "manifest.json")
            files[key] = b"x" * len(files[key])
        self.rewrite(corrupt)
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.restore()
        self.assertFalse(list(self.destination.rglob("*.sqlite3")))
        self.assertFalse(list(self.destination.rglob("llama-server.exe")))

    def test_existing_different_data_is_preserved(self):
        existing = self.destination / "data/translation/runtime-fixture/llama-server.exe"
        existing.parent.mkdir(parents=True)
        existing.write_bytes(b"keep")
        with self.assertRaisesRegex(ValueError, "already installed"):
            self.restore()
        self.assertEqual(existing.read_bytes(), b"keep")
        self.assertFalse(list((self.destination / "library").glob("*.sqlite3")))

    def test_cancelled_export_preserves_previous_archive(self):
        original = self.archive.read_bytes()
        self.cancelled.set()
        with self.assertRaises(InterruptedError):
            self.export()
        self.assertEqual(self.archive.read_bytes(), original)

    def test_wrong_platform_and_path_traversal_are_rejected(self):
        for update in (lambda m: m.update(platform="other"), lambda m: m["units"][0].update(path="../escape")):
            self.export()
            def change(files):
                manifest = json.loads(files["manifest.json"])
                update(manifest)
                files["manifest.json"] = json.dumps(manifest).encode()
            self.rewrite(change)
            with self.assertRaises(ValueError):
                self.restore()
        self.assertFalse((self.root / "escape").exists())

    def test_unlisted_files_are_rejected_before_commit(self):
        self.rewrite(lambda files: files.update({"unexpected.py": b"bad"}))
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            self.restore()
        self.assertFalse(list(self.destination.rglob("*.sqlite3")))


class TranslationBundleTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.source, self.destination = self.root / "source", self.root / "destination"
        self.archive = self.root / "translation.zip"
        self.cancelled = threading.Event()
        self.model = dict(name="Fixture model", repo="fixture", revision="r1", file="model.gguf", size=5,
                          sha256=hashlib.sha256(b"model").hexdigest())
        self.enterContext(patch("wordcel.scripts.translation_server.MODELS", {"lightweight": self.model}))
        self.enterContext(patch("wordcel.translation_catalog.MODELS", {"lightweight": self.model}))

    def kwargs(self, root):
        return dict(data_root=root / "data", cache_root=root / "cache")

    def make_runtime(self, root, backend, *, legacy=False):
        data = root / "data"
        platform_name = "win-x64"
        suffix = platform_name if legacy else platform_name + "-" + backend
        runtime = data / "translation" / ("runtime-b11146-" + suffix)
        executable = runtime / "llama-server.exe"
        executable.parent.mkdir(parents=True, exist_ok=True)
        executable.write_bytes(b"server-" + backend.encode())
        metadata = dict(release="b11146", platform=platform_name, backend=backend,
                        executable=executable.relative_to(data / "translation").as_posix())
        if not legacy:
            (runtime / "runtime.json").write_text(json.dumps(metadata), encoding="utf-8")
        return runtime, metadata

    def make_translation(self, *, backend="cpu", legacy=False, shared=False):
        data = self.source / "data"
        runtimes = {}
        if shared:
            for selected in ("cpu", "vulkan"):
                _, metadata = self.make_runtime(self.source, selected)
                runtimes[selected] = metadata
            selected_metadata = runtimes[backend]
        else:
            _, selected_metadata = self.make_runtime(self.source, backend, legacy=legacy)
            if not legacy:
                runtimes[backend] = selected_metadata
        model_path = data / "translation/models/model.gguf"
        model_path.parent.mkdir(parents=True, exist_ok=True)
        model_path.write_bytes(b"model")
        manifest = dict(release="b11146", platform="win-x64", backend=backend,
                        automatic_backend=backend,
                        executable=selected_metadata["executable"],
                        models={"lightweight": dict(path="models/model.gguf",
                                                      sha256=self.model["sha256"], size=5,
                                                      url="https://example.test/model.gguf")})
        if runtimes:
            manifest["runtimes"] = runtimes
        (data / "translation").mkdir(parents=True, exist_ok=True)
        (data / "translation/installation.json").write_text(json.dumps(manifest), encoding="utf-8")

    def export(self):
        with patch("wordcel.scripts.translation_server.MODELS", {"lightweight": self.model}), \
                patch("wordcel.translation_catalog.MODELS", {"lightweight": self.model}):
            from wordcel.data_assets import inventory
            export_bundle(self.archive, self.source / "library", lambda text: None, self.cancelled,
                          **self.kwargs(self.source))

    def import_archive(self):
        with patch("wordcel.scripts.translation_server.MODELS", {"lightweight": self.model}), \
                patch("wordcel.translation_catalog.MODELS", {"lightweight": self.model}):
            import_bundle(self.archive, self.destination / "library", lambda text: None, self.cancelled,
                          **self.kwargs(self.destination))

    def test_import_upgrades_legacy_manifest_and_preserves_retired_model(self):
        from wordcel.translation_catalog import RETIRED_MODELS

        self.make_translation()
        source = self.source / "data/translation"
        destination = self.destination / "data/translation"
        retired = dict(name="Old model", file="old.gguf", size=3, sha256=hashlib.sha256(b"old").hexdigest())
        (source / "models/old.gguf").write_bytes(b"old")
        legacy = json.loads((source / "installation.json").read_text(encoding="utf-8"))
        legacy["models"]["lightweight"] = dict(path="models/old.gguf", size=3, sha256=retired["sha256"])
        destination.mkdir(parents=True)
        (destination / "installation.json").write_text(json.dumps(legacy), encoding="utf-8")
        with patch.dict(RETIRED_MODELS, lightweight=retired):
            self.export()
            self.import_archive()
        self.assertEqual((destination / "models/old.gguf").read_bytes(), b"old")
        installed = json.loads((destination / "installation.json").read_text(encoding="utf-8"))
        self.assertEqual(installed["models"]["lightweight"]["path"], "models/model.gguf")

    def rewrite(self, transform):
        with zipfile.ZipFile(self.archive) as bundle:
            files = {item.filename: bundle.read(item) for item in bundle.infolist()}
        transform(files)
        with zipfile.ZipFile(self.archive, "w") as bundle:
            for name, data in files.items():
                bundle.writestr(name, data)

    def test_cpu_and_vulkan_runtime_metadata_round_trip_with_shared_model(self):
        for backend in ("cpu", "vulkan"):
            with self.subTest(backend=backend):
                self.source = self.root / (backend + "-source")
                self.destination = self.root / (backend + "-destination")
                self.archive = self.root / (backend + ".zip")
                self.make_translation(backend=backend)
                self.export()
                from wordcel.translation_hardware import Capabilities
                with patch("wordcel.translation_hardware.detect_capabilities", return_value=Capabilities(vulkan=backend == "vulkan")):
                    self.import_archive()
                installed = json.loads((self.destination / "data/translation/installation.json").read_text())
                self.assertEqual(installed["backend"], backend)
                self.assertEqual(installed["automatic_backend"], backend)
                self.assertEqual(installed["runtimes"][backend]["backend"], backend)
                self.assertEqual(installed["models"]["lightweight"]["path"], "models/model.gguf")
                self.assertEqual((self.destination / "data/translation/models/model.gguf").read_bytes(), b"model")
                from wordcel.scripts.translation_server import _installed_paths
                executable, model_path = _installed_paths("lightweight", self.destination / "data/translation", backend)
                self.assertTrue(executable.is_file())
                self.assertEqual(model_path.read_bytes(), b"model")

    def test_imported_cuda_runtime_does_not_override_local_cpu_capability(self):
        self.make_translation(backend="cuda")
        self.export()
        from wordcel.translation_hardware import Capabilities
        with patch("wordcel.translation_hardware.detect_capabilities", return_value=Capabilities()):
            self.import_archive()
        root = self.destination / "data/translation"
        installed = json.loads((root / "installation.json").read_text())
        self.assertEqual(installed["automatic_backend"], "cpu")
        from wordcel.scripts.translation_server import _installed_paths
        with self.assertRaises(RuntimeError):
            _installed_paths("lightweight", root)
        self.assertTrue(_installed_paths("lightweight", root, "cuda")[0].is_file())

    def test_legacy_cuda_bundle_reconstructs_metadata_when_old_export_omitted_it(self):
        self.make_translation(backend="cuda", legacy=True)
        self.export()
        with zipfile.ZipFile(self.archive) as bundle:
            files = {item.filename: bundle.read(item) for item in bundle.infolist()}
        manifest = json.loads(files["manifest.json"])
        removed = next(unit for unit in manifest["units"] if unit["path"] == "translation/installation.json")
        index = manifest["units"].index(removed)
        manifest["units"].remove(removed)
        files.pop(f"resources/{index}/file")
        files["manifest.json"] = json.dumps(manifest).encode()
        with zipfile.ZipFile(self.archive, "w") as bundle:
            for name, data in files.items():
                bundle.writestr(name, data)
        self.import_archive()
        installed = json.loads((self.destination / "data/translation/installation.json").read_text())
        self.assertEqual(installed["backend"], "cuda")
        self.assertEqual(installed["runtimes"]["cuda"]["backend"], "cuda")
        self.assertEqual(installed["models"]["lightweight"]["size"], 5)
        from wordcel.scripts.translation_server import _installed_paths
        self.assertTrue(_installed_paths("lightweight", self.destination / "data/translation", "cuda")[0].is_file())

    def test_invalid_backend_metadata_rolls_back_runtime_and_model(self):
        self.make_translation(backend="cpu")
        self.export()
        with zipfile.ZipFile(self.archive) as bundle:
            files = {item.filename: bundle.read(item) for item in bundle.infolist()}
        manifest = json.loads(files["manifest.json"])
        unit = next(unit for unit in manifest["units"] if unit["path"] == "translation/installation.json")
        name = f"resources/{manifest['units'].index(unit)}/file"
        metadata = json.loads(files[name])
        metadata["backend"] = "metal"
        files[name] = json.dumps(metadata).encode()
        unit["files"][0]["size"] = len(files[name])
        unit["files"][0]["sha256"] = hashlib.sha256(files[name]).hexdigest()
        files["manifest.json"] = json.dumps(manifest).encode()
        with zipfile.ZipFile(self.archive, "w") as bundle:
            for archive_name, data in files.items():
                bundle.writestr(archive_name, data)
        with self.assertRaisesRegex(ValueError, "backend"):
            self.import_archive()
        self.assertFalse((self.destination / "data/translation/models/model.gguf").exists())
        self.assertFalse(list((self.destination / "data/translation").glob("runtime-*")))

    def test_forged_model_metadata_is_rejected_against_catalog(self):
        self.make_translation()
        self.export()

        def forge(files):
            manifest = json.loads(files["manifest.json"])
            unit = next(unit for unit in manifest["units"]
                        if unit["path"] == "translation/installation.json")
            archive_name = f"resources/{manifest['units'].index(unit)}/file"
            metadata = json.loads(files[archive_name])
            metadata["models"]["lightweight"]["sha256"] = hashlib.sha256(b"alien").hexdigest()
            files[archive_name] = json.dumps(metadata).encode()
            unit["files"][0]["size"] = len(files[archive_name])
            unit["files"][0]["sha256"] = hashlib.sha256(files[archive_name]).hexdigest()
            files["manifest.json"] = json.dumps(manifest).encode()

        self.rewrite(forge)
        with self.assertRaisesRegex(ValueError, "catalog"):
            self.import_archive()
        self.assertFalse((self.destination / "data/translation/models/model.gguf").exists())

    def test_same_size_foreign_model_payload_is_rejected_before_publish(self):
        self.make_translation()
        self.export()

        def forge(files):
            manifest = json.loads(files["manifest.json"])
            unit = next(unit for unit in manifest["units"]
                        if unit["path"] == "translation/models/model.gguf")
            archive_name = f"resources/{manifest['units'].index(unit)}/file"
            files[archive_name] = b"alien"
            unit["files"][0]["sha256"] = hashlib.sha256(files[archive_name]).hexdigest()
            files["manifest.json"] = json.dumps(manifest).encode()

        self.rewrite(forge)
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.import_archive()
        self.assertFalse((self.destination / "data/translation/models/model.gguf").exists())
        self.assertFalse(list((self.destination / "data/translation").glob("runtime-*")))
