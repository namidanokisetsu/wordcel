"""Stage the pinned Wiktionary and EMA Lightning files for developer packages."""
import hashlib
from pathlib import Path
import shutil
from tempfile import NamedTemporaryFile
from time import sleep
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

WTY = "https://huggingface.co/datasets/daxida/wty-release/resolve/5b99342dc0c3e05f1efb7ea1d6c78004a600096d/latest/dict"
EMA = "https://raw.githubusercontent.com/umutdeveloper/ema-lightning-onnx/23d865dd0d7db5ab6320a8848311184da71b0d9c"
FILES = {
    "dictionaries/wty-tr-en.zip": (f"{WTY}/tr/en/wty-tr-en.zip", "328771fc57853342f23ead2fef0daad7f9281641e542ef8928aab1c4cedaea68"),
    "dictionaries/wty-ja-en.zip": (f"{WTY}/ja/en/wty-ja-en.zip", "241d5bfe46273cb6d88e1376448388de1c55512b46b8f849203348d81582f4dd"),
    "ema/LICENSE": (f"{EMA}/LICENSE", "c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4"),
    "ema/NOTICE": (f"{EMA}/NOTICE", "cc25cbae29c6d1f466834f4f1c7a305af6f03ea3d932c9b28b9a9193cf951773"),
    "ema/ema_text.onnx": (f"{EMA}/onnx/ema_text.onnx", "d8f9b5d8b8c32a531be733c33df57117e657854a64bf76f38f5da73b6bdeef49"),
    "ema/ema_sound.onnx": (f"{EMA}/onnx/ema_sound.onnx", "bb5fddb626aa9dd82b1305773e1919af6a835b2f3b18c77a848ab66e8f29773b"),
    "ema/ema_decode.onnx": (f"{EMA}/onnx/ema_decode.onnx", "2ab580b422514ee31147aaf43ed001751cf0e1c635e68c1744f059d8ccb9cd9f"),
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def download(url, destination):
    request = Request(url, headers={"User-Agent": "Wordcel developer packaging"})
    delays = (2, 5, 12, 25)
    for attempt in range(len(delays) + 1):
        try:
            with urlopen(request, timeout=120) as response, destination.open("wb") as output:
                shutil.copyfileobj(response, output)
            return
        except (URLError, TimeoutError) as error:
            if attempt == len(delays) or isinstance(error, HTTPError) and error.code not in (408, 429, 500, 502, 503, 504):
                raise
            sleep(delays[attempt])


def stage(destination):
    for name, (url, expected) in FILES.items():
        path = destination / name
        if path.is_file() and digest(path) == expected:
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        with NamedTemporaryFile(dir=path.parent, delete=False) as temporary:
            staged = Path(temporary.name)
        try:
            download(url, staged)
            if digest(staged) != expected:
                raise ValueError(f"Unexpected checksum for {name}")
            staged.replace(path)
        finally:
            staged.unlink(missing_ok=True)
    shutil.copy2(Path(__file__).parent / "resources/licenses/wiktionary.txt",
                 destination / "dictionaries")


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    stage(parser.parse_args().destination)
