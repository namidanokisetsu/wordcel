"""Explicit local translation through llama.cpp; no cloud or runtime downloads."""
from dataclasses import asdict, dataclass, replace
import http.client
import ipaddress
import json
import os
from pathlib import Path
import re
import socket
import tempfile
import threading
from time import monotonic
from urllib.parse import urlsplit

from .library import language_code
from wordcel.utils.timing import mark


from wordcel.translation_catalog import DEFAULT_ENDPOINT, DEFAULT_MODEL, MODELS
from wordcel.translation_models import is_custom_profile, model_spec
MODEL_NAMES = {key: model["name"] for key, model in MODELS.items()}
LANGUAGE_NAMES = {
    "en": "English", "ja": "Japanese", "tr": "Turkish", "zh": "Chinese", "cmn": "Chinese",
    "zh-hant": "Traditional Chinese", "zh-tw": "Traditional Chinese",
    "zh-hk": "Traditional Chinese", "fr": "French", "pt": "Portuguese",
    "es": "Spanish", "ru": "Russian", "ar": "Arabic", "ko": "Korean",
    "th": "Thai", "it": "Italian", "de": "German", "vi": "Vietnamese",
    "ms": "Malay", "id": "Indonesian", "tl": "Filipino", "fil": "Filipino",
    "hi": "Hindi", "pl": "Polish", "cs": "Czech", "nl": "Dutch",
    "km": "Khmer", "my": "Burmese", "fa": "Persian", "gu": "Gujarati",
    "ur": "Urdu", "te": "Telugu", "mr": "Marathi", "he": "Hebrew",
    "bn": "Bengali", "ta": "Tamil", "uk": "Ukrainian", "bo": "Tibetan",
    "kk": "Kazakh", "mn": "Mongolian", "ug": "Uyghur", "yue": "Cantonese",
    "el": "Greek", "sv": "Swedish", "fi": "Finnish", "da": "Danish",
    "no": "Norwegian", "hu": "Hungarian", "ro": "Romanian", "bg": "Bulgarian",
}
# Wordcel's built-in language choices, with code aliases.
# Other local servers may support more; dictionary support is independent.
MANAGED_LANGUAGES = frozenset("zh cmn en fr pt es ja tr ru ar ko th it de vi ms id tl fil hi pl cs nl km my fa gu ur te mr he bn ta uk bo kk mn ug yue".split())
TRANSLATION_ALIASES = {"cmn": "zh", "fil": "tl", "zh-hans": "zh", "zh-tw": "zh-hant", "zh-hk": "zh-hant"}


def translation_language(code):
    code = language_code(code)
    return TRANSLATION_ALIASES.get(code, code)


def managed_translation_languages():
    return frozenset(translation_language(code) for code in MANAGED_LANGUAGES) | {"zh-hant"}


def default_translation_path():
    from wordcel.utils.paths import paths
    return Path(paths.data_dir) / "translation"


def local_endpoint(value):
    """Return a canonical numeric loopback URL, without any DNS lookup."""
    if not isinstance(value, str) or any(char.isspace() for char in value):
        raise ValueError("Use an HTTP address on localhost, such as " + DEFAULT_ENDPOINT)
    try:
        url = urlsplit(value)
        host = url.hostname
        if host == "localhost":
            host = "127.0.0.1"
        address = ipaddress.ip_address(host)
        port = url.port if url.port is not None else 80
    except (ValueError, TypeError) as error:
        raise ValueError("Translation servers must use localhost or a loopback IP address.") from error
    if (url.scheme != "http" or not address.is_loopback or url.username is not None
            or url.password is not None or url.query or url.fragment or "%" in value
            or "\\" in value or not 1 <= port <= 65535
            or any(part in (".", "..") for part in url.path.split("/"))):
        raise ValueError("Translation servers must use a local HTTP address without credentials or redirects.")
    host = f"[{address}]" if address.version == 6 else str(address)
    return f"http://{host}:{port}" + url.path.rstrip("/")


@dataclass(frozen=True)
class TranslationSettings:
    provider: str = "server"
    profile: str = "quality"
    endpoint: str = DEFAULT_ENDPOINT
    model: str = DEFAULT_MODEL
    auto_start: bool = True
    stream: bool = True
    keep_warm: bool = False
    chunk_size: int = 2000
    backend: str = "automatic"

    def validated(self):
        if (self.provider not in ("server", "custom") or
                (self.profile not in tuple(MODEL_NAMES) and not is_custom_profile(self.profile))):
            raise ValueError("Choose a translation model in Settings.")
        if self.backend not in {"automatic", "cpu", "vulkan", "cuda"}:
            raise ValueError("Choose a translation backend in Settings.")
        if not all(isinstance(value, bool) for value in (self.auto_start, self.stream, self.keep_warm)):
            raise ValueError("Invalid local server startup setting.")
        if type(self.chunk_size) is not int or not 256 <= self.chunk_size <= 2000:
            raise ValueError("Choose a passage size between 256 and 2,000 characters.")
        if self.provider == "server":
            endpoint, model = DEFAULT_ENDPOINT, DEFAULT_MODEL
        else:
            endpoint = local_endpoint(self.endpoint)
            if not isinstance(self.model, str) or not self.model.strip() or len(self.model) > 200:
                raise ValueError("Enter a local server model name.")
            if any(ord(char) < 32 for char in self.model):
                raise ValueError("Invalid local server model name.")
            model = self.model.strip()
        return TranslationSettings(self.provider, self.profile, endpoint, model, self.auto_start, self.stream, self.keep_warm, self.chunk_size, self.backend)


def model_name(profile, directory=None):
    """Resolve a display name without probing installation state."""
    if profile in MODEL_NAMES:
        return MODEL_NAMES[profile]
    spec = model_spec(profile, directory)
    return spec.get("name", profile) if isinstance(spec, dict) else profile


def model_names(directory=None):
    names = dict(MODEL_NAMES)
    from wordcel.translation_models import model_catalog
    names.update({profile: spec.get("name", profile) for profile, spec in model_catalog(directory).items()
                  if is_custom_profile(profile)})
    return names


def load_settings(directory=None):
    path = Path(directory or default_translation_path()) / "settings.json"
    try:
        if path.stat().st_size > 16384:
            raise ValueError("Translation settings are too large. Save them again in Settings.")
        values = json.loads(path.read_text(encoding="utf-8-sig"))
    except FileNotFoundError:
        return TranslationSettings()
    except (OSError, ValueError) as error:
        raise ValueError("Cannot read translation settings. Save them again in Settings.") from error
    if not isinstance(values, dict):
        raise ValueError("Invalid translation settings. Save them again in Settings.")
    try:
        return TranslationSettings(**values).validated()
    except TypeError as error:
        raise ValueError("Invalid translation settings. Save them again in Settings.") from error


def save_settings(settings, directory=None):
    settings = settings.validated()
    directory = Path(directory or default_translation_path())
    directory.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(prefix=".settings-", suffix=".tmp", dir=directory)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as output:
            json.dump(asdict(settings), output, ensure_ascii=False, indent=2)
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, directory / "settings.json")
    finally:
        Path(temporary).unlink(missing_ok=True)
    return settings


def model_installed(profile, backend="automatic"):
    try:
        from wordcel.scripts.translation_server import _installed_paths
        _installed_paths(profile, None, backend)
        return True
    except (ImportError, OSError, RuntimeError, ValueError):
        return False


def load_profile_settings(preferences, profile):
    value = preferences.value(f"profiles/{profile}/translation", "")
    if not value:
        options = load_settings()
        if options.provider == "server":
            model = options.profile
            if not model_installed(model):
                model = next((name for name in MODEL_NAMES if name != model and model_installed(name)), model)
            return replace(options, auto_start=True, profile=model)
        return options
    try:
        values = json.loads(value)
        from wordcel.config.profiles import connection
        shared = connection(preferences, "translation", preferences.value(f"profiles/{profile}/translation_connection", ""))
        if values.get("provider") == "custom" and shared:
            values.update({key: shared[key] for key in ("endpoint", "model") if key in shared})
        options = TranslationSettings(**values).validated()
        return replace(options, auto_start=True) if options.provider == "server" else options
    except (TypeError, ValueError) as error:
        raise ValueError("Invalid translation settings. Save them again in Settings.") from error


def save_profile_settings(preferences, profile, settings):
    settings = settings.validated()
    if settings.provider == "custom":
        from wordcel.config.profiles import connection, save_connection
        identity = preferences.value(f"profiles/{profile}/translation_connection", "")
        record = connection(preferences, "translation", identity)
        values = {"endpoint": settings.endpoint, "model": settings.model}
        if any(record.get(key) != value for key, value in values.items()):
            identity = save_connection(preferences, "translation", values)
        preferences.setValue(f"profiles/{profile}/translation_connection", identity)
    preferences.setValue(f"profiles/{profile}/translation", json.dumps(asdict(settings)))


def _translation_content(response):
    try:
        choice = response["choices"][0]
        if choice.get("finish_reason") == "length":
            raise RuntimeError("The local model reached its output limit. Translate a shorter passage.")
        content = choice["message"]["content"]
    except (KeyError, IndexError, TypeError, AttributeError) as error:
        raise RuntimeError("The local server returned an invalid translation response.") from error
    if not isinstance(content, str):
        raise RuntimeError("The local server returned no translated text.")
    content = content.strip()
    # Only explicit leading reasoning tags are removable. Keep prose, quotes,
    # and ordinary markup in the translation exactly as the model returned it.
    while content.startswith("<think>"):
        match = re.match(r"<think>.*?</think>\s*", content, re.DOTALL)
        if match is None:
            raise RuntimeError("The local model returned incomplete reasoning. Try a shorter passage.")
        content = content[match.end():]
    if not content:
        raise RuntimeError("The local server returned no translated text.")
    return content


def translation_passages(text, limit):
    start = 0
    while len(text) - start > limit:
        window = text[start:start + limit]
        boundaries = []
        for pattern in (r"\n\s*\n", r"[。！？]|[.!?](?:\s+|$)", r"\s+"):
            boundaries = list(re.finditer(pattern, window))
            if boundaries:
                break
        end = boundaries[-1].end() if boundaries else limit
        raw = text[start:start + end]
        start += end
        passage = raw.rstrip()
        if passage:
            yield passage, raw[len(passage):] or "\n"
    remaining = text[start:]
    if remaining.strip():
        yield remaining, ""


class LocalTranslator:
    def __init__(self, directory=None):
        self.directory = Path(directory or default_translation_path())
        self.last_provider = ""
        self.last_model = ""
        self.settings_override = None
        self._connection = None
        self._socket = None
        self._connection_lock = threading.Lock()
        self._cancelled = threading.Event()

    def cancel(self):
        self._cancelled.set()
        with self._connection_lock:
            connection = self._connection
            if connection is not None:
                if self._socket is not None:
                    try:
                        self._socket.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass

    def cache_key(self):
        return self.settings_override or load_settings(self.directory)

    def translate(self, text, source, target, *, on_text=None, cancelled=None, on_state=None, request_id=0):
        self._cancelled = cancelled if cancelled is not None else threading.Event()
        if self._cancelled.is_set():
            raise RuntimeError("Translation cancelled.")
        self.last_provider = self.last_model = ""
        source, target = language_code(source), language_code(target)
        if not text.strip() or source == target:
            return text
        target_name = LANGUAGE_NAMES.get(target) or LANGUAGE_NAMES.get(target.split("-", 1)[0])
        if not target_name:
            raise ValueError(f"Translation to {target} is not configured. Dictionary lookup is still available.")
        settings = self.cache_key()
        if settings.provider == "server" and not is_custom_profile(settings.profile):
            for code in (source, target):
                if translation_language(code) not in managed_translation_languages():
                    raise ValueError(f"Built-in translation does not support {code}. Dictionary lookup is still available.")
        if settings.provider == "server" and settings.auto_start:
            from wordcel.scripts.translation_server import request_lock
            with request_lock(self._cancelled):
                return self._translate_passages(text, target_name, settings, on_text, on_state, request_id)
        return self._translate_passages(text, target_name, settings, on_text, on_state, request_id)

    def _translate_passages(self, text, target_name, settings, on_text, on_state, request_id):
        completed = ""
        for passage, separator in translation_passages(text, settings.chunk_size):
            if self._cancelled.is_set():
                raise RuntimeError("Translation cancelled.")
            prefix = completed
            progress = (lambda value: on_text(prefix + value)) if on_text else None
            value = self._request(passage, target_name, settings, progress, on_state, request_id)
            completed += value + separator
            if on_text and settings.stream:
                on_text(completed)
        return completed.rstrip()

    def _request(self, text, target_name, settings, on_text, on_state, request_id):
        if settings.provider == "server" and settings.auto_start:
            mark("model_start_or_wake", request_id)
            if on_state:
                on_state("Starting " + model_name(settings.profile, self.directory))
            from wordcel.scripts.translation_server import ensure_server
            ensure_server(endpoint=DEFAULT_ENDPOINT, profile=settings.profile, timeout=120, backend=settings.backend,
                          directory=self.directory, cancelled=self._cancelled, keep_warm=settings.keep_warm,
                          request_id=request_id)
            mark("model_ready", request_id)
        prompt = (f"Translate the following text into {target_name}. Note that you should only output "
                  "the translated result without any additional explanation:\n" + text)
        # Publisher parameters mapped to llama.cpp's repeat_penalty spelling.
        # https://huggingface.co/tencent/Hy-MT3-1.8B#inference-and-deployment
        request = dict(model=settings.model, messages=[dict(role="user", content=prompt)],
                       temperature=0.7, top_p=0.6, top_k=20, repeat_penalty=1.05,
                       min_p=0.0, max_tokens=4096, stream=bool(on_text and settings.stream))
        if settings.provider == "server":
            # Match Transformers' penalty -> temperature -> top-k -> top-p
            # ordering, rather than llama.cpp's extra default sampler filters.
            request.update(samplers=["penalties", "temperature", "top_k", "top_p"], repeat_last_n=8192)
        endpoint = urlsplit(settings.endpoint)
        connection = http.client.HTTPConnection(endpoint.hostname, endpoint.port, timeout=120)
        from .translation_stream import ResponseSocket
        connection.response_class = lambda sock, **kwargs: http.client.HTTPResponse(
            ResponseSocket(sock, self._cancelled), **kwargs)
        response = None
        try:
            if self._cancelled.is_set():
                raise RuntimeError("Translation cancelled.")
            # A cancellation must not let HTTPConnection silently reopen a
            # closed socket between registration and request dispatch.
            connection.auto_open = 0
            connection.connect()
            with self._connection_lock:
                if self._cancelled.is_set():
                    raise RuntimeError("Translation cancelled.")
                self._connection = connection
                self._socket = connection.sock
            # http.client bypasses environment proxies and never follows redirects.
            mark("translation_dispatch", request_id)
            if on_state:
                on_state(model_name(settings.profile, self.directory) if settings.provider == "server" else settings.model)
            connection.request("POST", endpoint.path + "/chat/completions",
                               body=json.dumps(request, ensure_ascii=False).encode("utf-8"),
                               headers={"Content-Type": "application/json", "Accept": "text/event-stream" if request["stream"] else "application/json"})
            response = connection.getresponse()
            if response.status != 200:
                if request["stream"] and settings.provider == "custom" and response.status in (400, 422, 501):
                    raise RuntimeError("Streaming is unavailable. Turn off Stream translation in Settings for this server.")
                raise RuntimeError(f"Local translation server returned HTTP {response.status}. Check Settings.")
            if request["stream"] and str(response.getheader("Content-Type", "")).startswith("text/event-stream"):
                from .translation_stream import read_translation
                first = True
                last_sent = 0
                def progress(text):
                    nonlocal first, last_sent
                    if first and text:
                        mark("translation_first_text", request_id)
                        first = False
                    now = monotonic()
                    if text and now - last_sent >= .04:
                        last_sent = now
                        on_text(text)
                translated = read_translation(response, self._cancelled, progress)
            else:
                # A server may answer the same request with JSON. Never replay it.
                payload = response.read(1024 * 1024 + 1)
                if len(payload) > 1024 * 1024:
                    raise RuntimeError("The local translation response was too large.")
                try:
                    result = json.loads(payload)
                except (ValueError, UnicodeError) as error:
                    raise RuntimeError("The local server returned invalid JSON.") from error
                translated = _translation_content(result)
            if self._cancelled.is_set():
                raise RuntimeError("Translation cancelled.")
        except (OSError, http.client.HTTPException) as error:
            if self._cancelled.is_set():
                raise RuntimeError("Translation cancelled.") from error
            raise RuntimeError("Cannot reach the local translation server. Start it or check Setup.") from error
        finally:
            with self._connection_lock:
                self._connection = None
                self._socket = None
                connection.close()
                if response is not None:
                    response.close()
        self.last_provider = settings.provider
        self.last_model = model_name(settings.profile, self.directory) if settings.provider == "server" else settings.model
        mark("translation_done", request_id)
        return translated
