"""Cross-build the portable Windows x64 exporter with MinGW and Python 3.13."""

import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

SOURCE = Path(__file__).resolve().parent
DIST = SOURCE.parents[1] / "dist"
PYTHON = "3.13.17"
PYTHON_SHA256 = "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38"
REQUIREMENTS = SOURCE / "requirements.txt"
TARGET = ["--only-binary=:all:", "--platform", "win_amd64", "--python-version", "313",
          "--implementation", "cp", "--abi", "cp313"]
PIP = [sys.executable, "-m", "pip", "--isolated", "--disable-pip-version-check", "--no-cache-dir", "-q"]
INDEX = ["--index-url", "https://pypi.org/simple"]


def runtime_files(cache, runtime):
    package = cache / f"python-{PYTHON}-embed-amd64.zip"
    wheels = cache / "wheels"
    wheels.mkdir(parents=True, exist_ok=True)
    if package.exists():
        payload = package.read_bytes()
    else:
        url = f"https://www.python.org/ftp/python/{PYTHON}/{package.name}"
        with urllib.request.urlopen(url, timeout=90) as response:
            payload = response.read()
    if hashlib.sha256(payload).hexdigest() != PYTHON_SHA256:
        raise ValueError(f"Bad embedded Python checksum in {package}")
    if not package.exists():
        package.write_bytes(payload)
    with ZipFile(package) as archive:
        archive.extractall(runtime)

    pins = REQUIREMENTS.read_text().splitlines()

    def missing(pin):
        name, version = pin.lower().replace("-", "_").split("==")
        return not any(wheels.glob(f"{name}-{version}-*.whl"))

    # tpk_ar ships as pure Python source. Build its universal wheel on the host.
    tpk = next(pin for pin in pins if pin.startswith("tpk_ar=="))
    if missing(tpk):
        subprocess.run(PIP + ["wheel", *INDEX, "--no-deps", "-w", wheels, tpk], check=True)
    if any(missing(pin) for pin in pins):
        subprocess.run(PIP + ["download", *INDEX, *TARGET, "--dest", wheels, "--find-links", wheels,
                              "-r", REQUIREMENTS], check=True)

    site = runtime / "site-packages"
    subprocess.run(PIP + ["install", *TARGET, "--no-index", "--find-links", wheels,
                          "--target", site, "--no-compile", "--no-warn-conflicts", "-r", REQUIREMENTS], check=True)
    # UnityPyBoost and the ASTC extension import this DLL by its original name.
    msvcp, = (site / "numpy.libs").glob("msvcp140-*.dll")
    shutil.copyfile(msvcp, runtime / "msvcp140.dll")
    (runtime / "python313._pth").write_bytes(b"python313.zip\r\n.\r\nsite-packages\r\n..\\app\r\n")


def build(cache):
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=DIST) as temp:
        stage = Path(temp)
        root = stage / "Geometry Exporter"
        app = root / "app"
        app.mkdir(parents=True)
        for name in ("export.py", "scene.py", "physics.py", "sample.py"):
            shutil.copyfile(SOURCE / name, app / name)
        shutil.copyfile(SOURCE / "README.txt", root / "README.txt")
        subprocess.run(["x86_64-w64-mingw32-gcc", "-municode", "-Os", "-s", "-static",
                        "-Wl,--no-insert-timestamp", SOURCE / "launcher.c",
                        "-o", root / "Geometry Exporter.exe"], check=True)
        runtime = root / "runtime"
        runtime_files(cache, runtime)

        target = DIST / "Geometry-Exporter-win-x64.zip"
        with ZipFile(stage / target.name, "w") as archive:
            for file in sorted(root.rglob("*")):
                # pip creates host-specific command wrappers. The exporter only imports modules.
                if file.is_file() and not file.is_relative_to(runtime / "site-packages" / "bin"):
                    info = ZipInfo(file.relative_to(stage).as_posix())
                    archive.writestr(info, file.read_bytes(), compress_type=ZIP_DEFLATED)
        (stage / target.name).replace(target)
        print(target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, default=DIST / "geometry-export-cache")
    build(parser.parse_args().cache.resolve())
