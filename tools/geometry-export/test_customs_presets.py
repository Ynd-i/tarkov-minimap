"""Synthetic scene graphs for bundles containing more than one preset."""

import gc
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import sample
import scene


def preset(path_id, name, server, paths, children=()):
    data = {"m_Name": name, "ServerName": server,
            "ChildPresets": [{"m_FileID": file_id, "m_PathID": key} for file_id, key in children],
            "_scenesResourceKeys": [{"path": path} for path in paths]}
    return SimpleNamespace(path_id=path_id, type=SimpleNamespace(name="MonoBehaviour"),
                           read_typetree=lambda: data)


def keys(*rows):
    with patch.object(scene, "objects", return_value=rows):
        return scene.scene_keys(None)


class PresetTests(unittest.TestCase):
    def test_unrelated_editor_does_not_contribute_scenes_or_external_children(self):
        runtime = preset(10, "Alpha.ScenesPreset", "Alpha", ["Assets/Test.unity", "Assets/Test_AI.unity"])
        editor = preset(20, "Beta.Editor", "Beta", ["Assets/Absent.unity"], [(1, 10)])
        self.assertEqual(keys(editor, runtime), ["assets/test.unity"])
        self.assertEqual(keys(runtime, editor), ["assets/test.unity"])

    def test_follow_nested_and_shared_children_in_original_bundle_order(self):
        first = preset(1, "Shared.Art", "", ["Assets/First.unity"])
        second = preset(2, "Child.ScenesPreset", "Other", ["Assets/Second.unity"], [(0, 1)])
        root = preset(3, "Main.ScenesPreset", "Main", ["Assets/Main.unity"], [(0, 2), (0, 4)])
        fourth = preset(4, "Shared.Editor", "Other", ["Assets/First.unity", "Assets/Fourth.unity"], [(0, 1)])
        self.assertEqual(keys(first, second, root, fourth),
                         ["assets/first.unity", "assets/second.unity", "assets/main.unity", "assets/fourth.unity"])

    def test_ambiguous_runtime_or_editor_ownership_fails_closed(self):
        root = preset(1, "Main.ScenesPreset", "Main", ["Assets/Test.unity"])
        for name, server in (("Other.ScenesPreset", "Other"), ("Other.Art", "Other"),
                             ("Main.Editor", "MAIN"), ("Unknown.Editor", "")):
            with self.subTest(name=name), self.assertRaises(ValueError):
                keys(root, preset(2, name, server, ["Assets/Absent.unity"]))
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            keys(root, root)
        with self.assertRaisesRegex(ValueError, "runtime"):
            keys(preset(1, "Other.Editor", "Other", ["Assets/Absent.unity"]))

    def test_bad_runtime_children_cannot_be_ignored(self):
        for children in ([(0, 42)], [(1, 2)], [(0, 1)]):
            root = preset(1, "Main.ScenesPreset", "Main", ["Assets/Test.unity"], children)
            with self.subTest(children=children), self.assertRaises(ValueError):
                keys(root)
        root = preset(1, "Main.ScenesPreset", "Main", ["Assets/Test.unity"], [(0, 2)])
        with self.assertRaisesRegex(ValueError, "Cyclic"):
            keys(root, preset(2, "Shared.Art", "", [], [(0, 2)]))

    def test_missing_scene_on_actual_child_still_marks_export_partial(self):
        root = preset(1, "Main.ScenesPreset", "Main", ["Assets/Test.unity"], [(0, 2)])
        child = preset(2, "Other.Editor", "Other", ["Assets/Absent.unity"])
        with tempfile.TemporaryDirectory() as folder:
            data = Path(folder)
            sample.write_sample(data)
            original = scene.objects
            with patch.object(scene, "objects", side_effect=lambda f: [root, child] if f is None else original(f)):
                report = scene.export_map(data, None, data)
            gc.collect()
            self.assertEqual(report["status"], "partial")
            self.assertEqual(report["triangles"], 12)
            self.assertEqual(report["scene_issues"], [{"scene": 2, "reason": "not in build settings"}])


if __name__ == "__main__":
    unittest.main()
