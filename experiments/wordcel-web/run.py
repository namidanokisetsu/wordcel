"""Launch the isolated Rust popup with a persistent Wordcel lookup worker."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from platformdirs import user_cache_path
from PyQt6.QtCore import QSettings
from PyQt6.QtWidgets import QApplication

from wordcel.dictionary.search import SearchEngine
from wordcel.dictionary.wiktionary_sections import hidden_sections
from wordcel.gui.lookup_render import render_result
from wordcel.language.morphology import model_available
from wordcel.language.profiles import default_partner, get_profile
from wordcel.utils.timing import mark

ROOT = Path(__file__).resolve().parent
HOST = ROOT / "target" / "release" / ("wordcel-web.exe" if os.name == "nt" else "wordcel-web")


def lookup(engine, settings, request):
    profile, raw = request["language"], request["text"]
    partner = default_partner(profile)
    if len(raw) > 2000:
        raise ValueError("Enter at most 2,000 characters.")
    if request["preview"]:
        from wordcel.ocr.lookup import lookup_hit
        from wordcel.ocr.context import ContextHit
        language = get_profile(profile)
        offset = request["offset"]
        span = next(((a, b) for a, b in language.word_spans(raw) if a <= offset < b), None)
        if span is None:
            raise ValueError("Point at a word.")
        start, end = span
        query = raw[start:] if language.word_mode == "unspaced" else raw[start:end]
        result, hit = lookup_hit(engine, ContextHit(query, raw, start, end, profile), profile, model_available(profile))
        start, end = hit.start, hit.end
    else:
        result = engine.search(raw, foreign=profile, pair=(profile, partner), romaji=True,
                               morphology=model_available(profile))
        start = len(raw) - len(raw.lstrip())
        end = start + (result.matched_length or len(raw.strip()))
    mark("lookup_done", request["id"])
    options = dict(web=True, grammar=False, definition_furigana=True, headword_furigana=profile == "ja",
                   hidden_sections=hidden_sections(settings, profile, {}, result.entries))
    payload = dict(version=1, type="result", id=request["id"], text=raw[start:end] if request["preview"] else result.text,
                   source=result.source, target=result.target, context=raw, span=[start, end],
                   entries=[dict(id=e.id, source=e.source, term=e.term, reading=e.reading) for e in result.entries],
                   full=render_result(result, **options))
    if request["preview"]:
        payload["preview"] = render_result(result, preview=True, **options)
    mark("rendered", request["id"])
    return payload


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library", type=Path, help="directory containing existing Wordcel SQLite packs (read-only)")
    parser.add_argument("--language", default="tr")
    parser.add_argument("--query", default="")
    parser.add_argument("--hover", action="store_true", help="replay recognized text at --offset")
    parser.add_argument("--offset", type=int, default=0)
    parser.add_argument("--css", type=Path, help="preview a local popup stylesheet")
    parser.add_argument("--web-data", type=Path, default=user_cache_path("wordcel-web-trial", appauthor=False))
    args = parser.parse_args()
    if not HOST.is_file():
        parser.error(f"Build the host with cargo build --release --locked --manifest-path \"{ROOT / 'Cargo.toml'}\"")
    if args.library and not args.library.is_dir():
        parser.error("Dictionary directory does not exist.")
    if args.offset < 0:
        parser.error("Use a nonnegative character offset.")
    try:
        css = args.css.read_text(encoding="utf-8-sig") if args.css else ""
    except (OSError, UnicodeError) as error:
        parser.error(str(error))
    with TemporaryDirectory() as tmp:
        directory = args.library
        if directory is None:
            from fixtures import create_library
            directory = Path(tmp) / "dictionaries"
            create_library(directory)
        app = QApplication.instance() or QApplication([])
        settings = QSettings(str(Path(tmp) / "profile.ini"), QSettings.Format.IniFormat)
        with closing(SearchEngine(directory)) as engine:
            languages = sorted(set(engine.languages()) | {args.language})
            command = [HOST, args.web_data, *(["--hover"] if args.hover else [])]
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  text=True, encoding="utf-8") as host:
                try:
                    for line in host.stdout:
                        request = json.loads(line)
                        action = request["action"]
                        if action == "ready":
                            data = dict(version=1, type="init", languages=languages, language=args.language,
                                        initial=args.query, hover=args.hover, offset=args.offset,
                                        css=css, timing=os.environ.get("WORDCEL_TIMING") == "1")
                        elif action == "painted":
                            mark("web_paint", request["id"], elapsed_ms=request["elapsed"])
                            continue
                        else:
                            try:
                                if request["language"] not in languages:
                                    raise ValueError("Unknown language.")
                                mark("dequeue", request["id"])
                                data = lookup(engine, settings, request)
                            except Exception as error:
                                data = dict(version=1, type="result", id=request["id"], error=str(error))
                        host.stdin.write(json.dumps(data, ensure_ascii=True, separators=(",", ":")) + "\n")
                        host.stdin.flush()
                except BrokenPipeError:
                    pass
                finally:
                    host.stdin.close()
                return host.wait()


if __name__ == "__main__":
    raise SystemExit(main())
