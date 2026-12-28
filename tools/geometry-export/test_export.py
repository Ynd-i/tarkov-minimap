from collections import Counter
import gc
import io
import json
from pathlib import Path
from struct import pack
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import numpy as np
from UnityPy.enums import ClassIDType

import export
import sample
import scene


class ExportTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        # Cleanups run in reverse order. Release cyclic UnityPy readers before
        # Windows tries to delete the temporary scene files.
        self.addCleanup(gc.collect)
        self.root = Path(temp.name)
        self.game = self.root / "Test game"
        self.data = self.game / export.DATA
        self.data.mkdir(parents=True)
        sample.write_sample(self.data)
        self.maps = self.data / export.MAPS
        self.bundle = self.maps / "factory_day_preset.bundle"
        self.output = self.root / "Results with spaces"

    def run_tool(self, *args):
        return subprocess.run([sys.executable, "-B", export.__file__, "--output", self.output, *args],
                              capture_output=True, text=True)

    def test_discovery_and_output_guard(self):
        exe = self.game / "EscapeFromTarkov.exe"
        exe.touch()
        for source in (self.game, self.data, exe):
            self.assertEqual(export.find_data(source), self.data.resolve())
        with patch.object(export, "installation_paths", return_value=[self.root, self.game]):
            self.assertEqual(export.find_data(None), self.data.resolve())
        with self.assertRaises(ValueError):
            export.find_data(self.root)
        for stem in export.PRESETS.values():
            (self.maps / (stem + ".bundle")).touch()
        (self.maps / "factory_night_preset.bundle").touch()
        (self.maps / "unrelated.bundle").touch()
        maps = export.discover(self.data)
        self.assertEqual(len(maps), 14)
        self.assertIn("factory-night", maps)
        self.assertTrue(all(maps.values()))
        with self.assertRaisesRegex(ValueError, "outside"):
            export.transfer(self.data, self.game / "Exports", maps)
        self.assertFalse((self.game / "Exports").exists())

    def test_mixed_install_keeps_geometry_and_reports_failures(self):
        (self.maps / "customs_preset.bundle").write_bytes(b"unreadable")
        result = self.run_tool(self.game)
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        path, = self.output.iterdir()
        with ZipFile(path) as archive:
            self.assertEqual(archive.namelist(), ["maps/factory.bin", "manifest.json"])
            metadata = archive.read("manifest.json")
            self.assertNotIn(str(self.root).encode(), metadata)
            manifest = json.loads(metadata)
            self.assertFalse(manifest["synthetic"])
            maps = manifest["maps"]
            self.assertEqual(len(maps), 13)
            self.assertEqual(maps["customs"]["status"], "failed")
            self.assertEqual(maps["woods"]["status"], "missing")
            self.assertEqual(maps["factory"]["status"], "exported")
            self.assertEqual(maps["factory"]["triangles"], 12)
            self.assertEqual(archive.read("maps/factory.bin")[:4], b"TGEO")

    def test_single_map_retry_and_missing_level(self):
        result = self.run_tool("--game", self.game, "--map", "factory")
        self.assertEqual(result.returncode, 0, result.stderr)
        first, = self.output.iterdir()
        (self.data / "level0").rename(self.root / "unavailable")
        result = self.run_tool("--game", self.game, "--map", "factory")
        self.assertEqual(result.returncode, 1)
        second, = set(self.output.iterdir()) - {first}
        with ZipFile(second) as archive:
            self.assertEqual(archive.namelist(), ["manifest.json"])
            report = json.loads(archive.read("manifest.json"))["maps"]["factory"]
            self.assertEqual(report["scene_issues"], [{"scene": 1, "reason": "level file missing"}])

    def test_unknown_scene_retains_partial_map(self):
        with patch.object(scene, "scene_keys", return_value=["assets/test.unity", "assets/missing.unity"]):
            report = scene.export_map(self.data, self.bundle, self.root)
        self.assertEqual(report["status"], "partial")
        self.assertEqual(report["scene_issues"][0]["scene"], 2)
        self.assertEqual(report["triangles"], 12)

    def test_dynamic_and_unresolved_behaviours(self):
        # Extend the actual serialized scene with a fourth component on the wall.
        level = self.data / "level0"
        rows = [(o.type, o.get_raw_data()) for o in scene.objects(level)]
        rows[0] = (ClassIDType.GameObject, pack("<iiqiqiq", 3, 0, 2, 0, 3, 0, 4) + rows[0][1][28:])
        body = pack("<iqfff??Bxii", 0, 1, 1., 0., .05, True, False, 0, 0, 0)
        level.write_bytes(sample._serialized(rows + [(ClassIDType.Rigidbody, body)]))
        stats = Counter()
        writer = scene.SurfaceWriter(io.BytesIO(), io.BytesIO())
        scene.export_level(level, {0}, writer, stats)
        self.assertEqual(stats["inactive_or_dynamic"], 1)
        self.assertEqual(writer.triangles, 0)

        script = pack("<iqB3xiqI", 0, 1, 1, 0, 99, 0)
        level.write_bytes(sample._serialized(rows + [(ClassIDType.MonoBehaviour, script)]))
        report = scene.export_map(self.data, self.bundle, self.root)
        self.assertEqual(report["counts"]["unresolved_behaviours"], 1)
        self.assertEqual(report["status"], "partial")

    def test_inactive_triggers_disabled_and_other_layers_are_skipped(self):
        level = self.data / "level0"
        rows = [(o.type, o.get_raw_data()) for o in scene.objects(level)]
        for row, offset, value, reason in [(0, -1, 0, "inactive_or_dynamic"), (0, 28, 4, "other_layer"),
                                           (2, 24, 1, "disabled_or_trigger"), (2, 25, 0, "disabled_or_trigger")]:
            with self.subTest(reason=reason):
                objects = rows.copy()
                kind, raw = objects[row]
                data = bytearray(raw)
                data[offset] = value
                objects[row] = (kind, data)
                level.write_bytes(sample._serialized(objects))
                stats = Counter()
                writer = scene.SurfaceWriter(io.BytesIO(), io.BytesIO())
                scene.export_level(level, {0}, writer, stats)
                self.assertEqual(writer.triangles, 0)
                self.assertEqual(stats[reason], 1)

    def test_mirrored_surface_winding_and_index_offset(self):
        points, indices = io.BytesIO(), io.BytesIO()
        writer = scene.SurfaceWriter(points, indices)
        writer.add(np.eye(4), np.eye(3), np.array([[0, 1, 2]]))
        writer.add(np.diag([-1., 1., 1., 1.]), np.eye(3), np.array([[0, 1, 2]]))
        self.assertEqual(np.frombuffer(indices.getvalue(), "<u4").tolist(), [0, 1, 2, 3, 5, 4])
        self.assertEqual(np.frombuffer(points.getvalue(), "<f4")[9], -1.)
        with self.assertRaises(ValueError):
            writer.add(np.eye(4), np.eye(3), np.array([[0, 1, 3]]))

    def test_only_complete_terrain_ranges_are_tagged(self):
        level = self.data / "level0"
        objects = scene.objects(level)
        shape = {"m_GameObject": {"m_PathID": 1}, "m_TerrainData": {"m_FileID": 1, "m_PathID": 10}}
        terrain = SimpleNamespace(type=SimpleNamespace(name="TerrainCollider"), path_id=4,
                                  assets_file=None, read_typetree=lambda: shape)
        part = (np.eye(3), np.array([[0, 1, 2]]))

        def partial():
            yield part
            raise ValueError("Truncated heightfield")

        writer = scene.SurfaceWriter(io.BytesIO(), io.BytesIO())
        stats = Counter()
        with patch.object(scene, "objects", return_value=[*objects, terrain]), patch.object(scene, "PPtr"), \
                patch.object(scene, "terrain_parts", side_effect=[(part, part), partial()]):
            scene.export_level(level, {0}, writer, stats)
            scene.export_level(level, {0}, writer, stats)
        self.assertEqual(writer.triangles, 27)
        self.assertEqual(writer.terrain_ranges, [[12, 14]])
        self.assertEqual(stats["TerrainCollider"], 1)
        self.assertEqual(stats["errors_TerrainCollider_ValueError"], 1)


if __name__ == "__main__":
    unittest.main()
