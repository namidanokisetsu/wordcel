"""Build a side-by-side developer package and launch Search from the packaged copy."""
import argparse
from pathlib import Path
import os
import platform
import plistlib
import re
from shutil import copy2, copytree
import subprocess
from tempfile import TemporaryDirectory

from smoke_standalone import bundled_smoke, smoke
from prepare_resources import stage as stage_resources


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
NAME = "Wordcel Rust Dev"
VERSION = "0.1.0"


def bundle_resources(destination):
    prepared = ROOT / "build/bundled-resources"
    if prepared.is_dir():
        copytree(prepared, destination, dirs_exist_ok=True)
    stage_resources(destination)


def check_linkage(binary):
    if platform.system() == "Windows":
        installer = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
        paths = subprocess.check_output([installer, "-latest", "-products", "*", "-find",
                                         r"VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe"], text=True).splitlines()
        output = subprocess.check_output([paths[0], "/dependents", binary])
    else:
        output = subprocess.check_output(["otool", "-L", binary])
    if any(b"python" in line.lower() or b"qt6" in line.lower() for line in output.splitlines()
           if line.startswith((b" ", b"\t"))):
        raise RuntimeError("Unexpected Python or Qt dependency in standalone package")
    print("No Python or Qt libraries in native dependencies", flush=True)


def bundle_paddle(contents, models, runtime):
    from prepare_paddle import stage_models, verified
    resources = contents / "Resources/paddle"
    resources.mkdir()
    stage_models(models / "export", models / "LICENSE", resources)
    for name in ("LICENSE", "ThirdPartyNotices.txt"):
        copy2(runtime / name, resources / ("ONNX-Runtime-" + name))
    library = contents / "Frameworks/libonnxruntime.dylib"
    library.parent.mkdir()
    library.write_bytes(verified(runtime / "lib/libonnxruntime.1.23.2.dylib",
                                 "6fee21a0dbcaa98fe082cb4f7ed07ec5def439df36198f47b61dc205e7d2a1fa"))
    subprocess.run(["lipo", library, "-verify_arch", platform.machine()], check=True)
    subprocess.run(["codesign", "--force", "--sign", "-", library], check=True)
    check_linkage(library)


def sign_macos_app(app, bundle_id):
    identities = subprocess.check_output(["security", "find-identity", "-p", "codesigning"], text=True)
    matches = re.findall(r'([A-F0-9]{40}) "Wordcel Rust Dev Local Signing"', identities)
    if len(matches) > 1:
        raise RuntimeError("Multiple Wordcel local signing identities in Keychain.")
    signing = ["codesign", "--force", "--sign", matches[0] if matches else "-"]
    if matches:
        requirement = f'designated => identifier "{bundle_id}" and certificate leaf = H"{matches[0]}"'
        signing.extend(["--timestamp=none", "-r", "=" + requirement])
    subprocess.run([*signing, app], check=True)


def macos(output, stage, revision):
    source = HERE / "target/release/wordcel-web"
    arch = subprocess.check_output(["lipo", "-archs", source], text=True).strip()
    if arch not in {"x86_64", "arm64"} or arch != platform.machine():
        raise ValueError(f"Native runner needed for {arch}")
    image = stage / "image"
    app = image / (NAME + ".app")
    contents = app / "Contents"
    binary = contents / "MacOS/wordcel"
    binary.parent.mkdir(parents=True)
    copy2(source, binary)
    copytree(HERE / "resources/licenses", contents / "Resources/licenses")
    bundle_resources(contents / "Resources")
    if models := os.getenv("WORDCEL_PADDLE_MODELS"):
        bundle_paddle(contents, Path(models), Path(os.environ["WORDCEL_PADDLE_RUNTIME"]))
    info = dict(CFBundleIdentifier="org.wordcel.rust-dev", CFBundleName=NAME, CFBundleDisplayName=NAME,
                CFBundleExecutable="wordcel", CFBundlePackageType="APPL", CFBundleVersion=VERSION,
                CFBundleShortVersionString=VERSION, NSHighResolutionCapable=True, LSUIElement=True)
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    sign_macos_app(app, info["CFBundleIdentifier"])
    (image / "Applications").symlink_to("/Applications", target_is_directory=True)
    path = output / f"wordcel-rust-dev-{revision}-macos-{arch}.dmg"
    subprocess.run(["hdiutil", "create", "-ov", "-format", "UDZO", "-volname", NAME, "-srcfolder", image, path], check=True)
    mount = stage / "mount"
    subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, path], check=True)
    try:
        packaged = mount / app.name
        subprocess.run(["codesign", "--verify", "--strict", packaged], check=True)
        check_linkage(packaged / "Contents/MacOS/wordcel")
        smoke(packaged)
        bundled_smoke(packaged)
    finally:
        subprocess.run(["hdiutil", "detach", mount], check=True)
    return path


def main(output):
    output.mkdir(parents=True, exist_ok=True)
    revision = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "--short=12", "HEAD"], text=True).strip()
    if platform.system() == "Windows":
        stage = ROOT / "build/package"
        bundle_resources(stage / "resources")
        path = output / f"wordcel-rust-dev-{revision}-windows-x64.exe"
        copy2(HERE / "target/release/wordcel-web.exe", path)
        check_linkage(path)
        copy2(path, stage / "wordcel.exe")
        smoke(stage / "wordcel.exe")
    elif platform.system() == "Darwin":
        with TemporaryDirectory() as temp:
            path = macos(output, Path(temp), revision)
    else:
        raise ValueError("Build developer packages on Windows or macOS.")
    print(path, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "dist/rust-dev")
    args = parser.parse_args()
    main(args.output.resolve())
