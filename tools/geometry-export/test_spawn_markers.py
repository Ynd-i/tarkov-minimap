import math
from pathlib import Path
import struct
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


GUID = "12345678-9aBC-def0-1234-56789abcdef0"


def marker_fields(guid=GUID, name="marker", xyz=(13, 4, 0)):
    def field(text):
        data = text.encode("utf-8")
        return struct.pack("<I", len(data)) + data + bytes(-len(data) % 4)
    return field(guid) + field(name) + struct.pack("<fff", *xyz)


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

    def test_optional_id_requires_one_matching_aligned_guid_name_and_position(self):
        point = {"x": 13, "y": 4, "z": 0}
        owner = {"m_Name": "Café"}

        def read(data):
            return spawn_markers.spawn_id(SimpleNamespace(get_raw_data=lambda: data), owner, point)

        fields = marker_fields(name=owner["m_Name"])
        for offset in (0, 20, 116):
            self.assertEqual(read(bytes(offset) + fields + b"other fields"), GUID.lower())
        unrelated = marker_fields(guid="ba322222-f898-47d3-aa88-e23761765001")
        self.assertEqual(read(unrelated + fields), GUID.lower())
        for invalid in (None, b"", b"\0" + fields, fields[:-1], fields + fields, fields[4:],
                        fields.replace(b"def0", b"xyz0"), marker_fields(),
                        marker_fields("00000000-0000-0000-0000-000000000000", owner["m_Name"]),
                        marker_fields(name=owner["m_Name"], xyz=(13, 4.1, 0)),
                        marker_fields(name=owner["m_Name"], xyz=(13, math.nan, 0))):
            with self.subTest(data=invalid):
                self.assertIsNone(read(invalid))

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
        self.assertNotIn("spawnId", result["standard"][0])

        for name, group in (("SPAWNS", "standard"), ("spawns_coop", "coop")):
            rows[1].read_typetree()["m_Name"] = name
            with patch.object(spawn_markers, "objects", return_value=list(rows.values())):
                rows[5].get_raw_data = lambda: marker_fields(xyz=(13, 4.0002, 0))
                identified = spawn_markers.scan_level(Path("."), 4, {11})
                self.assertEqual(identified[group], [{**result["standard"][0], "spawnId": GUID.lower()}])
                rows[5].get_raw_data = lambda: b"bad data"
                missing = spawn_markers.scan_level(Path("."), 4, {11})
                self.assertEqual(missing[group], result["standard"])

        # A matching ID in a bot group is not evidence of a player start.
        rows[1].read_typetree()["m_Name"] = "BotSpawns"
        rows[5].get_raw_data = marker_fields
        with patch.object(spawn_markers, "objects", return_value=list(rows.values())):
            ignored = spawn_markers.scan_level(Path("."), 4, {11})
        self.assertEqual(ignored["standard"] + ignored["coop"], [])
        self.assertEqual(ignored["skipped"]["other"], 1)
