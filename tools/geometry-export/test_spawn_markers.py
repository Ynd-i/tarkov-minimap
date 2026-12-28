import math
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import spawn_markers


def ref(path):
    return {"m_FileID": 0, "m_PathID": path}


def row(data, kind="GameObject"):
    return SimpleNamespace(type=SimpleNamespace(name=kind), read_typetree=lambda: data)


def transform(owner, parent, x=0, z=0, yaw=0):
    angle = math.radians(yaw) / 2
    return row({
        "m_GameObject": ref(owner), "m_Father": ref(parent),
        "m_LocalRotation": {"x": 0, "y": math.sin(angle), "z": 0, "w": math.cos(angle)},
        "m_LocalPosition": {"x": x, "y": 2, "z": z}, "m_LocalScale": {"x": 1, "y": 1, "z": 1},
    }, "Transform")


def fixture(name="SPAWNS", active=True):
    root = row({"m_IsActive": active, "m_Name": name})
    child = row({"m_IsActive": True, "m_Name": "marker", "m_Component": [{"component": ref(4)}]})
    return {1: root, 2: transform(1, 0, x=10, yaw=90), 3: child, 4: transform(3, 2, z=3, yaw=45)}


class MarkerTests(unittest.TestCase):
    def test_world_height_rotation_and_groups(self):
        for root, group in (("spawns!", "standard"), ("SPAWNS", "standard"), ("SPAWNS_true", "standard"),
                            ("SPAWNS_coop", "coop"), ("BotSpawns", "other"), ("Exits_pmc", "other")):
            with self.subTest(root=root):
                rows = fixture(root)
                kind, transform_matrix = spawn_markers.placement(rows, rows[3].read_typetree())
                self.assertEqual(kind, group)
                point = spawn_markers.pose(transform_matrix)
                for axis, expected in (("x", 13), ("y", 4), ("z", 0), ("yaw", 135)):
                    self.assertAlmostEqual(point[axis], expected)

    def test_inactive_and_cyclic_ancestors(self):
        rows = fixture(active=False)
        self.assertEqual(spawn_markers.placement(rows, rows[3].read_typetree()), (None, None))
        rows = fixture()
        rows[2] = transform(1, 4)
        with self.assertRaisesRegex(ValueError, "Cycle"):
            spawn_markers.placement(rows, rows[3].read_typetree())

    def test_only_enabled_markers_with_the_right_script_reference_are_used(self):
        rows = fixture()
        for index, (script, enabled) in enumerate([(0, True), (0, False), (1, True), (2, True)], 5):
            marker = SimpleNamespace(m_Enabled=enabled, m_GameObject=rows[3])
            rows[index] = SimpleNamespace(type=SimpleNamespace(name="MonoBehaviour"), path_id=index,
                                          serialized_type=SimpleNamespace(script_type_index=script),
                                          parse_monobehaviour_head=lambda m=marker: m)
        rows[1].assets_file = SimpleNamespace(
            objects=rows,
            script_types=[SimpleNamespace(local_identifier_in_file=i, local_serialized_file_index=f)
                          for i, f in [(11, 1), (12, 1), (11, 2)]],
            externals=[SimpleNamespace(name="globalgamemanagers.assets"), SimpleNamespace(name="other.assets")],
        )
        with patch.object(spawn_markers, "objects", return_value=list(rows.values())):
            result = spawn_markers.scan_level(Path("."), 4, {11})
        self.assertEqual(len(result["standard"]), 1)
        self.assertEqual(result["standard"][0]["pathId"], "5")
        self.assertEqual(result["skipped"]["inactive"], 1)
        self.assertEqual(result["coop"], [])
