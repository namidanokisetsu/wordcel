"""Launch the isolated Rust popup with a persistent Wordcel lookup worker."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from platformdirs import user_cache_path, user_config_path
from PyQt6.QtCore import QSettings
from PyQt6.QtWidgets import QApplication

from wordcel.dictionary.search import SearchEngine
from wordcel.dictionary.library import default_library_path
from wordcel.utils.timing import mark
from layouts import Layouts
from rust_library import RustLibrary
from trial_engine import PopupLookup, profile_menu

ROOT = Path(__file__).resolve().parent
HOST = ROOT / "target" / "release" / ("wordcel-web.exe" if os.name == "nt" else "wordcel-web")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sources = parser.add_mutually_exclusive_group()
    sources.add_argument("--installed", action="store_true", help="read installed Wordcel profiles and dictionaries")
    sources.add_argument("--library", type=Path, help="directory containing existing Wordcel SQLite packs (read-only)")
    parser.add_argument("--profile", "--language", help="profile ID or fixture language")
    parser.add_argument("--query", default="")
    parser.add_argument("--hover", action="store_true", help="replay recognized text at --offset")
    parser.add_argument("--vertical", action="store_true", help="replay vertically oriented source text")
    parser.add_argument("--offset", type=int, default=0)
    parser.add_argument("--css", type=Path, help="preview a local popup stylesheet")
    parser.add_argument("--web-data", type=Path, default=user_cache_path("wordcel-web-trial", appauthor=False))
    parser.add_argument("--layouts", type=Path, default=user_config_path("wordcel-web-trial", appauthor=False) / "layouts.ini")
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
        directory = default_library_path() if args.installed else args.library
        if directory is None:
            from fixtures import create_library
            directory = Path(tmp) / "dictionaries"
            create_library(directory)
        app = QApplication.instance() or QApplication([])
        if args.installed:
            settings = QSettings("wordcel", "wordcel")
        else:
            settings = QSettings(str(Path(tmp) / "profile.ini"), QSettings.Format.IniFormat)
            settings.setValue("profiles/ja/headword_furigana", True)
            settings.setValue("profiles/tr/pinned_grammar", True)
        layouts = Layouts(args.layouts)
        with closing(SearchEngine(directory, library_factory=RustLibrary)) as engine:
            try:
                names, selected = profile_menu(engine, settings, args.profile, args.installed)
            except ValueError as error:
                parser.error(str(error))
            worker = PopupLookup(engine, settings)
            worker.select(selected)
            command = [HOST, "--bridge", args.web_data, *(["--hover"] if args.hover else [])]
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  text=True, encoding="utf-8") as host:
                try:
                    for line in host.stdout:
                        request = json.loads(line)
                        action = request["action"]
                        if action == "ready":
                            data = dict(version=1, type="init", languages=list(names), profileNames=names, language=selected,
                                        initial=args.query, hover=args.hover, vertical=args.vertical, offset=args.offset,
                                        layouts={code: layouts.profile(code) for code in names},
                                        css=css, timing=os.environ.get("WORDCEL_TIMING") == "1")
                        elif action == "painted":
                            mark("web_paint", request["id"], elapsed_ms=request["elapsed"])
                            continue
                        elif action == "preset":
                            try:
                                if request["language"] not in names:
                                    raise ValueError("Unknown profile.")
                                saved = layouts.select(request["language"], request["name"], request["layout"])
                                data = dict(version=1, type="preset", profile=request["language"], saved=saved)
                            except (OSError, ValueError) as error:
                                data = dict(version=1, type="preset", error=str(error))
                        elif action == "lookup":
                            try:
                                if request["language"] not in names:
                                    raise ValueError("Unknown profile.")
                                mark("dequeue", request["id"])
                                data = worker.lookup(request)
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
