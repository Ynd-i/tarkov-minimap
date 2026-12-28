"""Export local static collision surfaces for the offline tracking lab."""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

APP = Path(__file__).resolve().parent
DATA = "EscapeFromTarkov_Data"
MAPS = Path("StreamingAssets", "Windows", "maps")
PRESETS = {
    "customs": "customs_preset",
    "factory": "factory_day_preset",
    "ground-zero": "sandbox_preset",
    "icebreaker": "icebreaker",
    "interchange": "shopping_mall",
    "lighthouse": "lighthouse_preset",
    "reserve": "rezerv_base_preset",
    "shoreline": "shoreline_preset",
    "streets-of-tarkov": "city_preset",
    "terminal": "terminal_preset",
    "the-lab": "laboratory_preset",
    "the-labyrinth": "labyrinth_preset",
    "woods": "woods_preset",
}


def installation_paths():
    if os.name != "nt":
        return
    import ctypes
    import winreg

    uninstall = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\EscapeFromTarkov"
    for view in (winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, uninstall, 0, winreg.KEY_READ | view) as key:
                yield Path(winreg.QueryValueEx(key, "InstallLocation")[0])
        except OSError:
            pass
    for drive in os.listdrives():
        if ctypes.windll.kernel32.GetDriveTypeW(drive) != 3:  # fixed drives
            continue
        for folder in ("Battlestate Games/EFT", "Battlestate Games/Escape From Tarkov", "EFT",
                       "Games/EFT", "SteamLibrary/steamapps/common/Escape from Tarkov",
                       "Program Files (x86)/Steam/steamapps/common/Escape from Tarkov"):
            yield Path(drive) / folder


def locate(path):
    if path.is_file():
        path = path.parent
    for data in (path / DATA, path / "build" / DATA, path):
        if (data / "globalgamemanagers").is_file() and (data / MAPS).is_dir():
            return data.resolve()
    return None


def find_data(path):
    if path is None:
        for folder in installation_paths():
            data = locate(folder)
            if data:
                return data
        if not sys.stdin.isatty():
            raise ValueError("No installation found. Use --game with the game folder.")
        answer = input("Paste the game folder or drop EscapeFromTarkov.exe here, then press Enter: ")
        path = Path(answer.strip().strip('"'))
    data = locate(path)
    if not data:
        raise ValueError(f"Expected globalgamemanagers and {MAPS} in the game's {DATA} folder.")
    return data


def discover(data):
    files = {f.stem.casefold(): f for f in (data / MAPS).iterdir()
             if f.suffix.casefold() == ".bundle" and f.is_file()}
    maps = {key: files.get(stem) for key, stem in PRESETS.items()}
    for stem, file in sorted(files.items()):
        if stem in PRESETS.values() or not re.fullmatch(r"[a-z0-9][a-z0-9_-]*_preset", stem):
            continue
        key = stem.removesuffix("_preset").replace("_", "-")
        maps[key if key not in maps else stem] = file
    return maps


def worker(data, bundle, work):
    # A native parser error or a large map's memory use stays in this one process.
    try:
        from scene import export_map
        report = export_map(data, bundle, work)
    except Exception as exc:
        print(f"  Cannot read this map: {type(exc).__name__}: {exc}", file=sys.stderr)
        report = {"status": "failed", "reason": type(exc).__name__}
    with (work / "report.json").open("x", encoding="utf-8") as file:
        json.dump(report, file)


def add_map(archive, key, data, bundle, work):
    if bundle is None:
        return {"status": "missing", "preset": PRESETS[key]}
    result = subprocess.run([sys.executable, "-X", "utf8", "-B", "-u", str(APP / "export.py"),
                             "--worker", data, bundle, work])
    if result.returncode:
        return {"status": "failed", "reason": "worker exit", "code": result.returncode}
    report = json.loads((work / "report.json").read_text(encoding="utf-8"))
    report["preset"] = bundle.stem
    if report["status"] == "failed":
        return report
    vertices, triangles = report["vertices"], report["triangles"]
    parts = [(work / "points", vertices), (work / "indices", triangles)]
    if any(file.stat().st_size != count * 12 for file, count in parts):
        raise ValueError("Inconsistent surface counts")
    with archive.open(f"maps/{key}.bin", "w", force_zip64=True) as out:
        out.write(struct.pack("<4sIII", b"TGEO", 1, vertices, triangles))
        for file, _ in parts:
            with file.open("rb") as src:
                shutil.copyfileobj(src, out, length=1024 * 1024)
    return report


def transfer(data, output, maps, synthetic=False):
    data = data.resolve()
    output = output.resolve()
    game = data.parent if data.name.casefold() == DATA.casefold() else data
    if output.is_relative_to(game):
        raise ValueError("Choose an output folder outside the game installation.")
    output.mkdir(parents=True, exist_ok=True)
    now = datetime.now(timezone.utc)
    prefix = "Synthetic" if synthetic else "Tarkov"
    name = f"{prefix}-geometry-{now:%Y%m%d-%H%M%S-%f}Z.zip"
    reports = {}
    manifest = {"format": "TGEO", "version": 1, "created": now.isoformat(),
                "synthetic": synthetic, "maps": reports}
    print(f"Output: {output} ({shutil.disk_usage(output).free / 2**30:.1f} GiB free)")
    with tempfile.TemporaryDirectory(dir=output) as temp:
        path = Path(temp) / name
        with ZipFile(path, "x", ZIP_DEFLATED, compresslevel=1) as archive:
            for i, (key, bundle) in enumerate(maps.items(), 1):
                print(f"[{i}/{len(maps)}] {key}", flush=True)
                with tempfile.TemporaryDirectory(dir=temp) as work:
                    report = add_map(archive, key, data, bundle, Path(work))
                reports[key] = report
                print(f"  {report['status']}   {report.get('triangles', 0):,} triangles")
            archive.writestr("manifest.json", json.dumps(manifest, indent=2))
        print("Verifying archive...", flush=True)
        with ZipFile(path) as archive:
            if archive.testzip() is not None:
                raise ValueError("ZIP checksum failure")
        target = path.rename(output / name)
    return target, reports


def self_test(output):
    from sample import write_sample

    with tempfile.TemporaryDirectory() as temp:
        data = Path(temp) / "sample"
        data.mkdir()
        write_sample(data)
        bundle = discover(find_data(data))["factory"]
        path, reports = transfer(data, output or Path(temp), {"synthetic-wall": bundle}, synthetic=True)
        if reports["synthetic-wall"]["status"] != "exported":
            raise ValueError("Synthetic map failed to export")
        with ZipFile(path) as archive:
            buf = archive.read("maps/synthetic-wall.bin")
        if len(buf) != 256 or struct.unpack_from("<4sIII", buf) != (b"TGEO", 1, 8, 12):
            raise ValueError("Unexpected wall geometry")
        points = struct.iter_unpack("<fff", buf[16:112])
        corners = {(round(x, 3), round(y, 3), round(z, 3)) for x, y, z in points}
        expected = {(x, y, z) for x in (-2, 2) for y in (0, 2) for z in (2.8, 3.2)}
        if corners != expected or set(struct.unpack_from("<36I", buf, 112)) != set(range(8)):
            raise ValueError("Incorrect wall coordinates or indices")
        print("PASS: synthetic wall, 8 vertices and 12 triangles, front face at Z = 2.80 m.")
        if output:
            print(f"Test archive: {path}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, nargs="?", help="game folder or EscapeFromTarkov.exe")
    parser.add_argument("--game", type=Path, help="override automatic installation detection")
    parser.add_argument("--output", type=Path, help="destination folder for the transfer ZIP")
    parser.add_argument("--map", action="append", help="limit to one map key, repeat for more maps")
    parser.add_argument("--self-test", action="store_true", help="verify a synthetic Unity scene without game data")
    args = parser.parse_args()
    if args.self_test:
        if args.game or args.folder or args.map:
            parser.error("--self-test only accepts --output")
        return self_test(args.output)
    if args.game and args.folder:
        parser.error("Pass only one game path.")
    data = find_data(args.game or args.folder)
    print(f"Reading: {data}")
    maps = discover(data)
    if args.map:
        if set(args.map) - maps.keys():
            parser.error("Available map keys: " + ", ".join(maps))
        maps = {key: maps[key] for key in args.map}
    default = APP.parent if APP.name == "app" else APP.parents[1] / "dist"
    path, reports = transfer(data, args.output or default / "Exports", maps)
    complete = sum(m["status"] == "exported" for m in reports.values())
    partial = sum(m["status"] == "partial" for m in reports.values())
    print(f"{complete} exported, {partial} partial, {len(maps) - complete - partial} missing or failed.")
    print(f"Keep this ZIP for the lab: {path}")
    if complete != len(maps):
        print("Review manifest.json for missing presets, scene issues and skipped shapes.")
        return 2 if complete or partial else 1
    return 0


if __name__ == "__main__":
    os.environ["OPENBLAS_NUM_THREADS"] = "1"
    if len(sys.argv) == 5 and sys.argv[1] == "--worker":
        worker(*map(Path, sys.argv[2:]))
    else:
        try:
            sys.exit(main())
        except (OSError, EOFError, ValueError, ImportError) as error:
            sys.exit(f"Export error: {error}")
