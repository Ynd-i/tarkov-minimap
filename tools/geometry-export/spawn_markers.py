"""Read active spawn marker transforms from local map scenes for offline diagnostics.

Close the game. With the exporter's dependencies installed, run from the repo root:
    python -B tools/geometry-export/spawn_markers.py [--game <installation>]
    node scripts/lab/player-spawns.js --build --markers dist/lab/scene-markers.json

The marker groups do not establish which starts the server will select.
Optional zoneMarkers are for independent location comparisons only.
Keep the generated JSON private alongside the geometry export.
"""

from collections import Counter
import argparse
import gc
import json
import math
from pathlib import Path
import re
import struct
import sys
import tempfile

from export import DATA, discover, find_data
from scene import local_matrix, objects, scene_keys, settings


OUTPUT = Path(__file__).resolve().parents[2] / "dist/lab/scene-markers.json"
# Exact scene root names. In particular a SpawnPointMarker under an exit,
# bot zone or arbitrary prefab is not evidence of a player start.
GROUPS = {"spawns": "standard", "spawns!": "standard", "spawns_true": "standard", "spawns_coop": "coop"}
GUID_FIELD = re.compile(rb"\x24\x00\x00\x00([0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12})", re.I)
# Quaternion, side/category words, empty infiltration string, local BotZone
# reference, delay, core number and local SphereCollider reference.
ZONE_FIELDS = struct.Struct("<4fIIIiqfiiq")
ZONE_MASKS = {3, 7, 65, 259}


def placement(rows, owner, *, ancestry=None):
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
        if ancestry is not None:
            if transform["m_GameObject"]["m_FileID"]:
                raise ValueError("External marker owner")
            ancestry.append(transform["m_GameObject"]["m_PathID"])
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


def marker_fields(obj, owner, point):
    """Only trust a unique Unity GUID/name/position sequence on a known spawn script."""
    try:
        raw = obj.get_raw_data()
        name = owner["m_Name"].encode("utf-8")
    except (AttributeError, KeyError, TypeError, ValueError, EOFError, OSError, struct.error):
        return None
    if not name or not isinstance(raw, (bytes, bytearray, memoryview)):
        return None
    # Unity strings are length-prefixed and aligned to four bytes. Verify
    # both adjacent fields against the already resolved scene marker so a
    # different script layout or another object's GUID cannot move a spawn.
    name_field = struct.pack("<I", len(name)) + name
    xyz = point["x"], point["y"], point["z"]
    result = None
    for match in GUID_FIELD.finditer(raw):
        start = match.end()
        if match.start() % 4 or raw[start:start + len(name_field)] != name_field:
            continue
        coords = (start + len(name_field) + 3) & ~3
        if coords + 12 > len(raw):
            continue
        distance = math.dist(xyz, struct.unpack_from("<fff", raw, coords))
        if not math.isfinite(distance) or distance > 0.001:
            continue
        value = match[1].decode("ascii").lower()
        if value == "00000000-0000-0000-0000-000000000000":
            continue
        if result is not None:
            return None
        result = value, raw, coords + 12
    return result


def spawn_id(obj, owner, point):
    fields = marker_fields(obj, owner, point)
    return fields[0] if fields else None


def script_slots(file, ids):
    return {i: (ref.local_serialized_file_index, ref.local_identifier_in_file)
            for i, ref in enumerate(file.script_types) if ref.local_identifier_in_file in ids
            and ref.local_serialized_file_index > 0
            and file.externals[ref.local_serialized_file_index - 1].name == "globalgamemanagers.assets"}


def scan_level(data, number, ids):
    result = {"standard": [], "coop": [], "skipped": Counter()}
    # Read each level's script table first. Most levels have no spawn markers.
    file = objects(data / f"level{number}")[0].assets_file
    scripts = script_slots(file, ids)
    if not scripts:
        return result
    for obj in file.objects.values():
        if obj.type.name != "MonoBehaviour" or obj.serialized_type.script_type_index not in scripts:
            continue
        marker = obj.parse_monobehaviour_head()
        if not marker.m_Enabled:
            result["skipped"]["inactive"] += 1
            continue
        owner = marker.m_GameObject.read_typetree()
        group, world = placement(file.objects, owner)
        if group not in ("standard", "coop"):
            result["skipped"][group or "inactive"] += 1
            continue
        point = {**pose(world), "level": number, "pathId": str(obj.path_id)}
        guid = spawn_id(obj, owner, point)
        if guid:
            point["spawnId"] = guid
        result[group].append(point)
    return result


def attached(owner, path_id):
    refs = (entry["component"] for entry in owner["m_Component"])
    return sum(not ref["m_FileID"] and ref["m_PathID"] == path_id for ref in refs) == 1


def zone_point(rows, obj, owner, point, ancestry, zone_slots):
    """Confirm both linked components, the orientation and the entire serialized suffix."""
    fields = marker_fields(obj, owner, point)
    if not fields:
        return None
    guid, raw, start = fields
    if len(raw) != start + ZONE_FIELDS.size:
        return None
    x, y, z, w, side, mask, label, zfile, zid, delay, _, sfile, sid = ZONE_FIELDS.unpack_from(raw, start)
    if side != 4 or mask not in ZONE_MASKS or label or zfile or sfile or not zid or not sid:
        return None
    if not math.isfinite(delay) or delay < 0 or not math.isclose(math.hypot(x, y, z, w), 1, abs_tol=1e-5):
        return None
    dx, dz = 2 * (x*z + w*y), 1 - 2 * (x*x + y*y)
    yaw = math.degrees(math.atan2(dx, dz))
    if math.hypot(dx, dz) < 1e-6 or abs(math.remainder(yaw - point["yaw"], 360)) > 0.001:
        return None

    zone, sphere = rows.get(zid), rows.get(sid)
    if (zone is None or sphere is None or zone.type.name != "MonoBehaviour" or
            sphere.type.name != "SphereCollider" or not attached(owner, sid) or not attached(owner, obj.path_id)):
        return None
    head = zone.parse_monobehaviour_head()
    if (not head.m_Enabled or head.m_GameObject.file_id or head.m_GameObject.path_id != ancestry[-1] or
            not attached(rows[ancestry[-1]].read_typetree(), zid) or
            zone_slots.get(zone.serialized_type.script_type_index) != (head.m_Script.file_id, head.m_Script.path_id)):
        return None
    shape = sphere.read_typetree()
    parent = shape["m_GameObject"]
    radius = shape["m_Radius"]
    if (parent["m_FileID"] or parent["m_PathID"] != ancestry[0] or not shape["m_IsTrigger"] or
            not shape["m_Enabled"] or any(shape["m_Center"][k] != 0 for k in "xyz") or
            not math.isfinite(radius) or radius <= 0):
        return None
    # This is local trigger metadata, never a permissible movement radius.
    return {**point, "spawnId": guid, "categoryMask": mask, "delay": delay, "radius": radius}


def scan_zones(data, numbers, marker_ids, zone_ids):
    """Keep only complete, unambiguous groups for the separate zone audit."""
    groups, owners, invalid = {}, {}, set()
    for number in numbers:
        file = objects(data / f"level{number}")[0].assets_file
        markers, zones = script_slots(file, marker_ids), script_slots(file, zone_ids)
        if not markers or not zones:
            return []
        for obj in file.objects.values():
            if obj.type.name != "MonoBehaviour" or obj.serialized_type.script_type_index not in markers:
                continue
            head = obj.parse_monobehaviour_head()
            if not head.m_Enabled:
                continue
            if (head.m_GameObject.file_id or markers[obj.serialized_type.script_type_index] !=
                    (head.m_Script.file_id, head.m_Script.path_id)):
                return []
            ancestry = []
            owner = head.m_GameObject.read_typetree()
            _, world = placement(file.objects, owner, ancestry=ancestry)
            if world is None:
                continue
            name = file.objects[ancestry[-1]].read_typetree()["m_Name"]
            root = number, ancestry[-1]
            if (not name.strip() or owners.setdefault(name, root) != root or
                    ancestry[0] != head.m_GameObject.path_id):
                invalid.add(name)
                continue
            point = zone_point(file.objects, obj, owner, pose(world), ancestry, zones)
            if point is None:
                invalid.add(name)
                continue
            groups.setdefault(name, []).append({**point, "level": number, "pathId": str(obj.path_id), "zone": name})

    points = [p for group in groups.values() for p in group]
    for key in (lambda p: p["spawnId"], lambda p: (p["x"], p["y"], p["z"])):
        counts = Counter(map(key, points))
        invalid.update(p["zone"] for p in points if counts[key(p)] > 1)
    return [p for p in points if p["zone"] not in invalid]


def collect(data):
    levels, _, unity = settings(data)
    scripts = {obj.path_id: obj.read().m_ClassName for obj in objects(data / "globalgamemanagers.assets")
               if obj.type.name == "MonoScript"}
    ids = {key for key, name in scripts.items() if name == "SpawnPointMarker"}
    zone_ids = {key for key, name in scripts.items() if name == "BotZone"}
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
        if zone_ids:
            try:
                numbers = [levels[key] for key in scene_keys(bundle, ai_only=True)]
                zones = scan_zones(data, numbers, ids, zone_ids)
                if zones:
                    row["zoneMarkers"] = zones
            except (MemoryError, OverflowError):
                raise
            except Exception as exc:
                # Optional evidence cannot invalidate the normal marker scan.
                print(preset, "zone comparison unavailable:", type(exc).__name__, file=sys.stderr)
            gc.collect()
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
