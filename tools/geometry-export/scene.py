"""Read installed Unity scenes and stream just the static collision surfaces."""

from collections import Counter
from functools import lru_cache
import gc
from pathlib import Path
import struct

import numpy as np
import UnityPy
from UnityPy.classes import PPtr

from physics import local_matrix, mesh_geometry, primitive, terrain_parts


COLLIDERS = {"BoxCollider", "CapsuleCollider", "SphereCollider", "MeshCollider", "TerrainCollider"}
NON_STATIC = {"Door", "BrokenDoor", "KeycardDoor", "ExfiltrationPoint", "ScavExfiltrationPoint",
              "SharedExfiltrationPoint", "SecretExfiltrationPoint", "ExperienceTrigger",
              "PlaceItemTrigger", "StencilShadow"}
LAYER_NAMES = {"default", "terrain", "lowpolycollider", "levelborder"}
FALLBACK_LAYERS = {0, 11, 18, 29}
WINDOW_BOX_NAMES = {"Obstructive Collider", "Obstructive_Collider", "Obstacle Collider"}


def objects(file):
    if not file.is_file():
        raise FileNotFoundError(file.name)
    rows = UnityPy.load(str(file)).objects
    if not rows:
        raise ValueError(f"No readable objects in {file.name}")
    return rows


def normalized(key):
    return key.replace("\\", "/").casefold()


def settings(data):
    levels, layers, version = {}, set(), None
    for obj in objects(data / "globalgamemanagers"):
        if obj.type.name == "BuildSettings":
            build = obj.read_typetree()
            version = build.get("m_Version") or str(obj.version)
            for index, key in enumerate(build["scenes"]):
                if key:
                    levels.setdefault(normalized(key), index)
        elif obj.type.name == "TagManager":
            try:
                names = obj.read_typetree()["layers"]
                layers = {i for i, name in enumerate(names) if name.lower().replace(" ", "") in LAYER_NAMES}
            except (KeyError, ValueError, TypeError, AttributeError):
                pass
    if not levels:
        raise ValueError("No readable scene list in globalgamemanagers")
    return levels, layers if len(layers) == len(LAYER_NAMES) else FALLBACK_LAYERS, version


def runtime_presets(presets):
    # A bundle can also contain an unrelated map's editor preset. Follow
    # ChildPresets from the runtime root, including children with different
    # names or ServerName values (e.g. Factory's shared culling presets).
    children = {ref["m_PathID"] for row in presets.values()
                for ref in row.get("ChildPresets", []) if not ref["m_FileID"]}
    # The standalone test bundle predates ChildPresets and has only one asset.
    roots = [key for key, row in presets.items() if key not in children and
             (row.get("m_Name", "").casefold().endswith(".scenespreset") or
              (len(presets) == 1 and "ChildPresets" not in row and "ServerName" not in row))]
    if len(roots) != 1:
        raise ValueError("No unique runtime scene preset")
    root = roots[0]
    selected, visiting = set(), set()

    def visit(key):
        if key in selected:
            return
        if key in visiting or key not in presets:
            raise ValueError("Cyclic or missing child scene preset")
        visiting.add(key)
        for ref in presets[key].get("ChildPresets", []):
            if ref["m_FileID"]:
                raise ValueError("External child scene preset")
            visit(ref["m_PathID"])
        visiting.remove(key)
        selected.add(key)

    visit(root)
    server = presets[root].get("ServerName")
    for key, row in presets.items():
        if key in selected:
            continue
        # Only a disconnected editor asset for a different, identified map
        # can be excluded. Ambiguous or broken runtime links must stay visible.
        other = row.get("ServerName")
        if not (row.get("m_Name", "").casefold().endswith(".editor") and
                server and other and server.casefold() != other.casefold()):
            raise ValueError("Unresolved scene preset ownership")
    return selected


def scene_keys(bundle, *, ai_only=False):
    presets = {}
    for obj in objects(bundle):
        if obj.type.name != "MonoBehaviour":
            continue
        try:
            data = obj.read_typetree()
        except Exception:
            # Other behaviours in the preset need not have an embedded type tree.
            continue
        if "_scenesResourceKeys" in data:
            if obj.path_id in presets:
                raise ValueError("Duplicate scene preset ID")
            presets[obj.path_id] = data
    selected = runtime_presets(presets)
    # Retain bundle order for reproducible vertex and triangle indices.
    keys = {}
    for key_id, data in presets.items():
        if key_id not in selected:
            continue
        for resource in data.get("_scenesResourceKeys", []) or []:
            key = normalized(resource["path"])
            # The AI marker audit is separate. Preserve the exporter's
            # original scene list, including any _ai_high scene it read.
            include = key.endswith(("_ai.unity", "_ai_high.unity")) if ai_only else not key.endswith("_ai.unity")
            if key and include:
                keys[key] = None
    if not keys and not ai_only:
        raise ValueError("Preset contains no readable scene references")
    return list(keys)


class SurfaceWriter:
    def __init__(self, points, indices):
        self.points = points
        self.indices = indices
        self.vertices = 0
        self.triangles = 0
        self.terrain_ranges = []
        self.degenerate_windows = []

    def add(self, transform, vertices, faces):
        total = self.vertices + len(vertices)
        if max(total, self.triangles + len(faces)) >= 2**32:
            raise OverflowError("TGEO count limit exceeded")
        linear = transform[:3, :3]
        xyz = (vertices @ linear.T + transform[:3, 3]).astype("<f4")
        if not np.isfinite(xyz).all() or faces.min() < 0 or faces.max() >= len(xyz):
            raise ValueError("Invalid collision surface")
        if np.linalg.det(linear) < 0:
            faces = faces[:, [0, 2, 1]]
        triangles = (faces + self.vertices).astype("<u4")
        self.points.write(xyz.tobytes())
        self.indices.write(triangles.tobytes())
        self.vertices = total
        self.triangles += len(faces)


def exclusions(rows, stats, windows=None):
    excluded = set()
    classes = {}
    for obj in rows.values():
        if obj.type.name not in ("MonoBehaviour", "Rigidbody"):
            continue
        try:
            if obj.type.name == "Rigidbody":
                body = obj.read_typetree()
                if not body["m_IsKinematic"]:
                    excluded.add(body["m_GameObject"]["m_PathID"])
                continue
            behaviour = obj.parse_monobehaviour_head()
            script = behaviour.m_Script
            if not script:
                continue
            if script not in classes:
                classes[script] = script.read().m_ClassName
            if classes[script] in NON_STATIC:
                excluded.add(behaviour.m_GameObject.path_id)
            elif (classes[script] == "WindowBreaker" and windows is not None
                  and behaviour.m_Enabled and not behaviour.m_GameObject.file_id):
                # Only its linked pane moves. A whole-subtree exclusion would
                # also discard unlinked, static colliders on the same window.
                owner = behaviour.m_GameObject.path_id
                if owner in windows:
                    windows[owner] = None
                    raise ValueError("Ambiguous window owner")
                windows[owner] = obj
        except Exception:
            stats["unresolved_behaviours"] += 1
    return excluded


def linked_window(rows, windows, transform_id, collider_id, stats):
    parent = rows[transform_id].read_typetree()["m_Father"]
    if parent["m_FileID"] or not parent["m_PathID"]:
        return None
    owner = rows[parent["m_PathID"]].read_typetree()["m_GameObject"]
    window = windows.get(owner["m_PathID"])
    if owner["m_FileID"] or window is None:
        return None
    # These scenes have no embedded WindowBreaker type tree. Read just the
    # prefix: Unity's GameObject, enabled flag and script PPtr, then the
    # aligned behaviour name and pane ID, one 4-byte field and obstruction
    # PPtr. Never search arbitrary payload bytes for a matching integer.
    raw = window.get_raw_data()
    offset = struct.calcsize("<iqB3xiq")
    try:
        for _ in range(2):
            length, = struct.unpack_from("<I", raw, offset)
            offset += 4 + ((length + 3) & ~3)
        obstruction = struct.unpack_from("<iq", raw, offset + 4)
    except struct.error:
        # A truncated script proves nothing about its children's geometry.
        # Keep valid boxes, retain normal validation, and report it once.
        windows[owner["m_PathID"]] = None
        stats["unresolved_behaviours"] += 1
        return None
    if obstruction == (0, collider_id):
        return window.path_id
    return None


def export_level(file, layers, writer, stats):
    rows = {o.path_id: o for o in objects(file)}
    windows = {}
    excluded = exclusions(rows, stats, windows)

    @lru_cache(maxsize=None)
    def placement(transform_id):
        transform = rows[transform_id].read_typetree()
        owner = transform["m_GameObject"]["m_PathID"]
        if owner in excluded or not rows[owner].read_typetree()["m_IsActive"]:
            return None
        parent = transform["m_Father"]
        local = local_matrix(transform)
        if not parent["m_PathID"]:
            return local
        if parent["m_FileID"]:
            raise ValueError("External parent transform")
        base = placement(parent["m_PathID"])
        return None if base is None else base @ local

    @lru_cache(maxsize=256)
    def decoded_mesh(ref):
        return mesh_geometry(ref.read())

    for obj in rows.values():
        kind = obj.type.name
        if kind not in COLLIDERS:
            continue
        stats["seen"] += 1
        try:
            shape = obj.read_typetree()
            if not shape.get("m_Enabled", True) or shape.get("m_IsTrigger"):
                stats["disabled_or_trigger"] += 1
                continue
            go = rows[shape["m_GameObject"]["m_PathID"]].read_typetree()
            if go["m_Layer"] not in layers:
                stats["other_layer"] += 1
                continue
            components = (entry["component"] for entry in go["m_Component"])
            transform_id = next(p["m_PathID"] for p in components if not p["m_FileID"] and
                                rows[p["m_PathID"]].type.name in ("Transform", "RectTransform"))
            transform = placement(transform_id)
            if transform is None:
                stats["inactive_or_dynamic"] += 1
                continue
            if kind == "BoxCollider" and windows and go["m_Name"] in WINDOW_BOX_NAMES:
                window = linked_window(rows, windows, transform_id, obj.path_id, stats)
                if window is not None:
                    size = [shape["m_Size"][axis] for axis in "xyz"]
                    center = [shape["m_Center"][axis] for axis in "xyz"]
                    if not np.isfinite(size + center).all() or min(size) < 0 or size.count(0) > 1:
                        raise ValueError("Invalid breakable window box")
                    if 0 in size:
                        stats["degenerate_window_box"] += 1
                        writer.degenerate_windows.append({
                            "level": file.name, "path_id": obj.path_id,
                            "window_id": window, "zero_axis": "xyz"[size.index(0)],
                        })
                    stats["breakable_window"] += 1
                    continue
            if kind in ("MeshCollider", "TerrainCollider"):
                link = shape["m_Mesh" if kind == "MeshCollider" else "m_TerrainData"]
                ref = PPtr(assetsfile=obj.assets_file, m_FileID=link["m_FileID"], m_PathID=link["m_PathID"])
                if not ref:
                    stats["empty_reference"] += 1
                    continue
                parts = (decoded_mesh(ref),) if kind == "MeshCollider" else terrain_parts(ref.read_typetree())
            else:
                parts = (primitive(kind, shape),)
            first = writer.triangles
            for vertices, faces in parts:
                writer.add(transform, vertices, faces)
            # Keep the optional half-open range only for a complete heightfield.
            # The TGEO vertex and triangle streams themselves stay unchanged.
            if kind == "TerrainCollider" and writer.triangles > first:
                writer.terrain_ranges.append([first, writer.triangles])
            stats[kind] += 1
        except (MemoryError, OverflowError):
            raise
        except OSError as exc:
            if not isinstance(exc, FileNotFoundError):
                raise
            stats["errors_" + kind + "_missing_reference"] += 1
        except Exception as exc:
            stats["errors_" + kind + "_" + type(exc).__name__] += 1
    placement.cache_clear()
    decoded_mesh.cache_clear()


def export_map(data: Path, bundle: Path, work: Path):
    levels, layers, version = settings(data)
    keys = scene_keys(bundle)
    stats = Counter()
    problems = []
    with (work / "points").open("xb") as points, (work / "indices").open("xb") as indices:
        writer = SurfaceWriter(points, indices)
        for i, key in enumerate(keys, 1):
            print(f"  Scene {i}/{len(keys)}   {writer.triangles:,} triangles so far", flush=True)
            if key not in levels:
                problems.append({"scene": i, "reason": "not in build settings"})
                continue
            try:
                export_level(data / f"level{levels[key]}", layers, writer, stats)
            except (MemoryError, OverflowError):
                raise
            except OSError as exc:
                if not isinstance(exc, FileNotFoundError):
                    raise
                problems.append({"scene": i, "reason": "level file missing"})
            except Exception as exc:
                problems.append({"scene": i, "reason": type(exc).__name__})
            gc.collect()
    partial = problems or stats["unresolved_behaviours"] or any(name.startswith("errors_") for name in stats)
    status = ("partial" if partial else "exported") if writer.triangles else "failed"
    report = {"status": status, "unity": version, "layers": sorted(layers), "scenes": len(keys),
              "scene_issues": problems, "counts": dict(stats), "vertices": writer.vertices, "triangles": writer.triangles}
    if writer.terrain_ranges:
        report["terrain_ranges"] = writer.terrain_ranges
    if writer.degenerate_windows:
        report["degenerate_windows"] = writer.degenerate_windows
    return report
