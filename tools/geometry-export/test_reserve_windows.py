"""Verify that only a live window's explicitly linked pane is non-static."""

from pathlib import Path
from struct import pack
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import numpy as np

import scene


def ref(path):
    return {"m_FileID": 0, "m_PathID": path}


def vector(x, y, z):
    return dict(x=x, y=y, z=z)


def row(path, kind, **data):
    return SimpleNamespace(path_id=path, type=SimpleNamespace(name=kind), read_typetree=lambda: data)


def string(value):
    return pack("<I", len(value)) + value + bytes(-len(value) % 4)


def fixture(size=(2, 0, 3), *, enabled=True, script_name="WindowBreaker", pane_name="Obstructive Collider",
            file_id=0, target=6, parent=2, identifier=b"Pane-A", truncated=False):
    # A breakable pane and a separate solid box share a parent and a name.
    # The second PPtr in the script is deliberately a decoy for the solid box.
    rows = []
    for owner, name, father in [(1, "Window", 0), (4, pane_name, parent), (7, "Obstructive Collider", 2)]:
        rows.append(row(owner, "GameObject", m_Name=name, m_IsActive=True, m_Layer=18,
                        m_Component=[{"component": ref(owner + i)} for i in (1, 2)]))
        rows.append(row(owner + 1, "Transform", m_GameObject=ref(owner), m_Father=ref(father),
                        m_LocalPosition=vector(0, 0, 0), m_LocalScale=vector(1, 1, 1),
                        m_LocalRotation=dict(vector(0, 0, 0), w=1)))
    for path, dims in [(6, size), (9, (1, 2, 3))]:
        rows.append(row(path, "BoxCollider", m_GameObject=ref(path - 2), m_Size=vector(*dims),
                        m_Center=vector(path, 0, 0), m_Enabled=True, m_IsTrigger=False))

    script = row(3, "MonoBehaviour")
    reference = Mock()
    reference.read.return_value = SimpleNamespace(m_ClassName=script_name)
    head = SimpleNamespace(m_Enabled=enabled, m_GameObject=SimpleNamespace(path_id=1, file_id=0),
                           m_Script=reference)
    raw = (pack("<iqB3xiq", 0, 1, enabled, 1, 42) + string(b"Component") + string(identifier)
           + pack("<Iiqiq", 1, file_id, target, 0, 9))
    script.parse_monobehaviour_head = lambda: head
    script.get_raw_data = lambda: raw[:34] if truncated else raw
    return rows + [script]


class BreakableWindowTests(unittest.TestCase):
    def export(self, **kwargs):
        with (TemporaryDirectory() as work,
              patch.object(scene, "settings", return_value=({"room": 0}, {18}, "test")),
              patch.object(scene, "scene_keys", return_value=["room"]),
              patch.object(scene, "objects", return_value=fixture(**kwargs))):
            report = scene.export_map(Path(work), None, Path(work))
            points = np.fromfile(Path(work) / "points", dtype="<f4").reshape(-1, 3)
            return report, points

    def test_exact_pane_excluded_with_provenance_and_solid_sibling_retained(self):
        report, points = self.export()
        self.assertEqual(report["status"], "exported")
        self.assertEqual(report["counts"], {"seen": 2, "breakable_window": 1,
                                            "degenerate_window_box": 1, "BoxCollider": 1})
        self.assertEqual(report["degenerate_windows"], [
            {"level": "level0", "path_id": 6, "window_id": 3, "zero_axis": "y"}])
        self.assertEqual((len(points), report["triangles"]), (8, 12))
        np.testing.assert_array_equal(points.mean(axis=0), [9, 0, 0])

    def test_positive_thickness_and_variable_length_pane_id(self):
        for name, length in [("Obstructive Collider", 4), ("Obstructive_Collider", 27), ("Obstacle Collider", 45)]:
            with self.subTest(name=name):
                report, points = self.export(size=(1, 0.001, 2), pane_name=name, identifier=b"x" * length)
                self.assertEqual(report["status"], "exported")
                self.assertEqual(report["counts"]["breakable_window"], 1)
                self.assertNotIn("degenerate_windows", report)
                self.assertEqual(len(points), 8)

    def test_no_exact_active_local_parent_link_keeps_boxes_and_static_errors(self):
        for case in (dict(enabled=False), dict(script_name="Other"), dict(file_id=1), dict(target=0),
                     dict(parent=0), dict(pane_name="Window frame")):
            with self.subTest(case=case):
                report, points = self.export(size=(1, 1, 2), **case)
                self.assertEqual(report["status"], "exported")
                self.assertEqual(len(points), 16)
                report, _ = self.export(**case)
                self.assertEqual(report["status"], "partial")
                self.assertEqual(report["counts"]["errors_BoxCollider_ValueError"], 1)
                self.assertNotIn("breakable_window", report["counts"])

    def test_invalid_dimensions_are_never_reclassified_as_panes(self):
        for size in [(1, 0, 0), (1, -0.1, 2), (float("nan"), 1, 1), (1, 1, float("inf"))]:
            with self.subTest(size=size):
                report, _ = self.export(size=size)
                self.assertEqual(report["status"], "partial")
                self.assertEqual(report["counts"]["errors_BoxCollider_ValueError"], 1)
                self.assertNotIn("degenerate_windows", report)

    def test_truncated_script_preserves_valid_boxes_and_a_warning(self):
        report, points = self.export(truncated=True, size=(1, 1, 1))
        self.assertEqual(report["status"], "partial")
        self.assertEqual(report["counts"], {"seen": 2, "BoxCollider": 2, "unresolved_behaviours": 1})
        self.assertEqual(len(points), 16)


if __name__ == "__main__":
    unittest.main()
