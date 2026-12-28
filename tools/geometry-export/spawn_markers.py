"""Read active spawn marker transforms from local map scenes for offline diagnostics.

Close the game. With the exporter's dependencies installed, run from the repo root:
    python -B tools/geometry-export/spawn_markers.py [--game <installation>]
    node scripts/lab/player-spawns.js --build --markers dist/lab/scene-markers.json

The marker groups do not establish which starts the server will select.
Keep the generated JSON private alongside the geometry export.
"""

from collections import Counter
import argparse
import gc
import json
import math
from pathlib import Path
import sys
import tempfile

from export import DATA, discover, find_data
from scene import local_matrix, objects, scene_keys, settings


OUTPUT = Path(__file__).resolve().parents[2] / "dist/lab/scene-markers.json"
# Exact scene root names. In particular a SpawnPointMarker under an exit,
# bot zone or arbitrary prefab is not evidence of a player start.
GROUPS = {"spawns": "standard", "spawns!": "standard", "spawns_true": "standard", "spawns_coop": "coop"}


def placement(rows, owner):
    """Resolve the complete active Transform chain from a local GameObject."""
    transform_id = next(c["component"]["m_PathID"] for c in owner["m_Component"]
                        if not c["component"]["m_FileID"] and
                        rows[c["component"]["m_PathID"]].type.name == "Transform")
    world = None
    visited = set()
    while True:
        if transform_id in visited:
            raise ValueError("Cycle in spawn marker transforms")
        visited.add(transform_id)
        transform = rows[transform_id].read_typetree()
        game_object = rows[transform["m_GameObject"]["m_PathID"]].read_typetree()
        if not game_object["m_IsActive"]:
            return None, None
        local = local_matrix(transform)
        world = local if world is None else local @ world
        parent = transform["m_Father"]
        if parent["m_FileID"]:
            raise ValueError("External spawn marker parent")
        transform_id = parent["m_PathID"]
        if not transform_id:
            return GROUPS.get(game_object["m_Name"].casefold(), "other"), world


def pose(world):
    # Unity's forward axis is +Z. Extract yaw in the lab's +X clockwise convention.
    x, y, z = world[:3, 3].tolist()
    dx, dz = world[0, 2], world[2, 2]
    if not all(map(math.isfinite, (x, y, z, dx, dz))) or math.hypot(dx, dz) < 1e-10:
        raise ValueError("Invalid spawn marker pose")
    return {"x": x, "y": y, "z": z, "yaw": math.degrees(math.atan2(dx, dz)) % 360}


def scan_level(data, number, ids):
    result = {"standard": [], "coop": [], "skipped": Counter()}
    # Read each level's script table first. Most levels have no spawn markers.
    file = objects(data / f"level{number}")[0].assets_file
    scripts = {i for i, ref in enumerate(file.script_types) if ref.local_identifier_in_file in ids
               and ref.local_serialized_file_index > 0
               and file.externals[ref.local_serialized_file_index - 1].name == "globalgamemanagers.assets"}
    if not scripts:
        return result
    for obj in file.objects.values():
        if obj.type.name != "MonoBehaviour" or obj.serialized_type.script_type_index not in scripts:
            continue
        marker = obj.parse_monobehaviour_head()
        if not marker.m_Enabled:
            result["skipped"]["inactive"] += 1
            continue
        group, world = placement(file.objects, marker.m_GameObject.read_typetree())
        if group not in ("standard", "coop"):
            result["skipped"][group or "inactive"] += 1
            continue
        result[group].append({**pose(world), "level": number, "pathId": str(obj.path_id)})
    return result


def collect(data):
    levels, _, unity = settings(data)
    ids = {obj.path_id for obj in objects(data / "globalgamemanagers.assets")
           if obj.type.name == "MonoScript" and obj.read().m_ClassName == "SpawnPointMarker"}
    if not ids:
        raise ValueError("No SpawnPointMarker script in this installation")
    gc.collect()
    cache, maps = {}, {}
    for preset, bundle in discover(data).items():
        if not bundle:
            continue
        keys = scene_keys(bundle)
        row = {"scene": "maps/" + bundle.name, "scenes": len(keys), "missingScenes": 0,
               "standard": [], "coop": [], "skipped": Counter()}
        for key in keys:
            number = levels.get(key)
            if number is None or not (data / f"level{number}").is_file():
                row["missingScenes"] += 1
                continue
            if number not in cache:
                cache[number] = scan_level(data, number, ids)
                gc.collect()
            level = cache[number]
            row["standard"].extend(level["standard"])
            row["coop"].extend(level["coop"])
            row["skipped"].update(level["skipped"])
        maps[preset] = row
        print(preset, len(row["standard"]), "standard,", len(row["coop"]), "co-op,",
              row["missingScenes"], "missing scenes", flush=True)
    return {"version": 1, "unity": unity, "levels": len(cache), "maps": maps}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path)
    args = parser.parse_args()
    data = find_data(args.game)
    game = data.parent if data.name.casefold() == DATA.casefold() else data
    if OUTPUT.resolve().is_relative_to(game):
        raise ValueError("Run the tool from a checkout outside the game installation")
    result = collect(data)
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUTPUT.parent) as temp:
        file = Path(temp) / OUTPUT.name
        file.write_text(json.dumps(result, allow_nan=False), encoding="utf-8")
        file.replace(OUTPUT)
    print(result["levels"], "unique scenes checked.", OUTPUT)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, ImportError) as error:
        sys.exit(f"Marker export error: {error}")
