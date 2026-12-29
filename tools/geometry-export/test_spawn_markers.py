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


def zone_fixture(mask=3, side=4, angle=135, delay=4, zone=5, collider=7, second=None):
    rows = fixture("ZoneA")
    rows[1].read_typetree()["m_Component"] = [{"component": ref(k)} for k in (2, 5)]
    rows[3].read_typetree()["m_Component"] += [{"component": ref(k)} for k in (6, 7)]

    def script(pid, owner, index):
        target = SimpleNamespace(file_id=0, path_id=owner, read_typetree=rows[owner].read_typetree)
        head = SimpleNamespace(m_GameObject=target, m_Enabled=True,
                               m_Script=SimpleNamespace(file_id=1, path_id=11 + index))
        return SimpleNamespace(type=SimpleNamespace(name="MonoBehaviour"), path_id=pid,
                               serialized_type=SimpleNamespace(script_type_index=index),
                               parse_monobehaviour_head=lambda: head)

    def sphere(owner):
        return row({"m_GameObject": ref(owner), "m_IsTrigger": True, "m_Enabled": True, "m_Radius": 50,
                    "m_Center": dict.fromkeys("xyz", 0)}, "SphereCollider")

    def payload(sid, guid, x):
        half = math.radians(angle) / 2
        return (bytes(28) + marker_fields(guid=guid, xyz=(x, 4, 0))
                + struct.pack("<4f", 0, math.sin(half), 0, math.cos(half))
                + struct.pack("<IIIiqfiiq", side, mask, 0, 0, zone, delay, 9, 0, sid))

    rows[5] = script(5, 1, 1)
    rows[6] = script(6, 3, 0)
    rows[6].get_raw_data = lambda: payload(collider, GUID, 13)
    rows[7] = sphere(3)
    if second:
        rows[8] = row({"m_IsActive": True, "m_Name": "marker",
                       "m_Component": [{"component": ref(k)} for k in (9, 10, 11)]})
        rows[9] = transform(8, 2, z=5, yaw=45)
        rows[10] = script(10, 8, 0)
        rows[10].get_raw_data = lambda: payload(11, second, 15)
        rows[11] = sphere(8)
    rows[1].assets_file = SimpleNamespace(
        objects=rows,
        script_types=[SimpleNamespace(local_identifier_in_file=i, local_serialized_file_index=1) for i in (11, 12)],
        externals=[SimpleNamespace(name="globalgamemanagers.assets")])
    return rows


def scan_zone(rows):
    with patch.object(spawn_markers, "objects", return_value=list(rows.values())):
        return spawn_markers.scan_zones(Path("."), [42], {11}, {12})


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

    def test_ai_keys_are_separate_and_default_scene_list_is_unchanged(self):
        preset = row({"_scenesResourceKeys": [{"path": p} for p in
                      ("Area.unity", "Area_AI.unity", "Area_AI_high.unity")]}, "MonoBehaviour")
        preset.path_id = 1
        with patch("scene.objects", return_value=[preset]):
            self.assertEqual(spawn_markers.scene_keys(None), ["area.unity", "area_ai_high.unity"])
            self.assertEqual(spawn_markers.scene_keys(None, ai_only=True), ["area_ai.unity", "area_ai_high.unity"])

    def test_zone_evidence_requires_the_linked_active_local_scripts_and_trigger(self):
        for mask in (3, 7, 65, 259):
            point, = scan_zone(zone_fixture(mask=mask))
            self.assertEqual((point["zone"], point["spawnId"], point["level"], point["pathId"]),
                             ("ZoneA", GUID.lower(), 42, "6"))
            self.assertEqual((point["categoryMask"], point["radius"], point["delay"]), (mask, 50, 4))
            self.assertAlmostEqual(point["x"], 13)
            self.assertAlmostEqual(point["yaw"], 135)
        for options in ({"mask": 2}, {"side": 3}, {"angle": 134}, {"delay": -1},
                        {"delay": math.nan}, {"zone": 13}, {"collider": 3}):
            with self.subTest(options=options):
                self.assertEqual(scan_zone(zone_fixture(**options)), [])
        for attr, value in (("m_Enabled", False), ("m_IsTrigger", False), ("m_Radius", math.inf),
                            ("m_Radius", 0), ("m_GameObject", ref(1)), ("m_Center", dict(x=1, y=0, z=0))):
            rows = zone_fixture()
            rows[7].read_typetree()[attr] = value
            self.assertEqual(scan_zone(rows), [])
        for index in (5, 6):
            rows = zone_fixture()
            rows[index].parse_monobehaviour_head().m_Script.path_id = 90
            self.assertEqual(scan_zone(rows), [])
            rows = zone_fixture()
            rows[index].parse_monobehaviour_head().m_GameObject.file_id = 1
            self.assertEqual(scan_zone(rows), [])
            rows = zone_fixture()
            rows[index].parse_monobehaviour_head().m_Enabled = False
            self.assertEqual(scan_zone(rows), [])
        for owner, component in ((1, 5), (3, 6), (3, 7)):
            rows = zone_fixture()
            refs = rows[owner].read_typetree()["m_Component"]
            refs.remove({"component": ref(component)})
            self.assertEqual(scan_zone(rows), [])
            refs.extend([{"component": ref(component)}] * 2)
            self.assertEqual(scan_zone(rows), [])

    def test_incomplete_or_duplicate_zone_is_not_partially_exported(self):
        rows = zone_fixture(second="ac222222-f898-47d3-aa88-e23761765001")
        self.assertEqual(len(scan_zone(rows)), 2)
        raw = rows[10].get_raw_data()
        for malformed in (raw[:-1], raw + bytes(8), bytes(8), raw + raw):
            rows[10].get_raw_data = lambda: malformed
            self.assertEqual(scan_zone(rows), [])
        self.assertEqual(scan_zone(zone_fixture(second=GUID)), [])
        # A distinct GUID at the very same position is also ambiguous.
        rows[9] = transform(8, 2, z=3, yaw=45)
        rows[10].get_raw_data = lambda: raw.replace(struct.pack("<fff", 15, 4, 0), struct.pack("<fff", 13, 4, 0))
        self.assertEqual(scan_zone(rows), [])
