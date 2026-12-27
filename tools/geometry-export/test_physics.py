import struct
import unittest
from types import SimpleNamespace

import numpy as np
from UnityPy.classes import ChannelInfo, Mesh, SubMesh, VertexData

from physics import local_matrix, mesh_geometry, primitive, terrain_parts


def vector(x, y, z):
    return {"x": x, "y": y, "z": z}


class GeometryTests(unittest.TestCase):
    def test_scale_then_rotate_then_translate(self):
        node = {
            "m_LocalScale": vector(2, 3, 4),
            "m_LocalPosition": vector(5, 6, 7),
            "m_LocalRotation": dict(vector(0, 1, 0), w=1),
        }
        m = local_matrix(node)
        self.assertEqual(m.shape, (4, 4))
        np.testing.assert_allclose(m @ [1, 2, 3, 1], [17, 12, 5, 1])
        node["m_LocalRotation"] = dict(vector(0, 0, 0), w=0)
        with self.assertRaises(ValueError):
            local_matrix(node)

    def test_bounds_and_outward_normals(self):
        for kind, attrs, extent in [
            ("BoxCollider", {"m_Size": vector(2, 4, 6)}, [1, 2, 3]),
            ("SphereCollider", {"m_Radius": 2}, [2, 2, 2]),
            ("CapsuleCollider", {"m_Radius": 1, "m_Height": 1, "m_Direction": 0}, [1, 1, 1]),
            *[("CapsuleCollider", {"m_Radius": 1, "m_Height": 6, "m_Direction": i},
               [3 if j == i else 1 for j in range(3)]) for i in range(3)],
        ]:
            with self.subTest(kind=kind, attrs=attrs):
                vertices, faces = primitive(kind, dict(attrs, m_Center=vector(4, -2, 1)))
                points = vertices - [4, -2, 1]
                np.testing.assert_allclose(points.min(axis=0), np.negative(extent))
                np.testing.assert_allclose(points.max(axis=0), extent)
                a, b, c = points[faces].transpose(1, 0, 2)
                self.assertTrue(np.all(np.sum(np.cross(b - a, c - a) * a, axis=1) > 0))

    def test_invalid_shapes(self):
        for kind, attrs in [
            ("SphereCollider", {"m_Radius": np.nan}),
            ("BoxCollider", {"m_Size": vector(-1, 1, 1)}),
            ("CapsuleCollider", {"m_Radius": 1, "m_Height": 6, "m_Direction": 3}),
        ]:
            with self.assertRaises(ValueError):
                primitive(kind, dict(attrs, m_Center=vector(0, 0, 0)))

    def test_terrain_height_axis_and_open_cell(self):
        hm = {"m_Resolution": 3, "m_Scale": vector(2, 10, 4),
              "m_Heights": [0, 16383, 32766, 0, 0, 0, 0, 0, 0], "m_Holes": bytes([1, 0, 1, 1])}
        [(v, t)] = terrain_parts({"m_Heightmap": hm})
        np.testing.assert_allclose(v[:3], [[0, 0, 0], [2, 5, 0], [4, 10, 0]])
        np.testing.assert_allclose(v[-1], [4, 0, 8])
        self.assertEqual(len(t), 6)
        self.assertNotIn(2, t)
        a, b, c = v[t].transpose(1, 0, 2)
        self.assertTrue(np.all(np.cross(b - a, c - a)[:, 1] > 0))
        hm["m_Holes"] = [1]
        with self.assertRaises(ValueError):
            list(terrain_parts({"m_Heightmap": hm}))

    def test_terrain_strips_cover_all_cells_once(self):
        n = 513
        hm = {"m_Resolution": n, "m_Scale": vector(1, 3, 2), "m_Heights": [1] * (n * n)}
        last = None
        total = parts = 0
        for vertices, faces in terrain_parts({"m_Heightmap": hm}):
            if last is not None:
                np.testing.assert_array_equal(vertices[:n], last)
            last = vertices[-n:].copy()
            self.assertTrue(0 <= faces.min() and faces.max() < len(vertices))
            total += len(faces)
            parts += 1
        self.assertGreater(parts, 1)
        self.assertEqual(last[0, 2], 1024)
        self.assertEqual(total, (n - 1) ** 2 * 2)

    def test_mesh_submeshes_and_bad_indices(self):
        attributes = "Vertices UV Normals Tangents FloatColors Weights Triangles Colors".split()
        empty = SimpleNamespace(**{"m_" + k: SimpleNamespace(m_NumItems=0) for k in attributes})
        submeshes = [SubMesh(0, 0, 3, None, 3, baseVertex=0, topology=0),
                     SubMesh(6, 3, 3, None, 3, baseVertex=3, topology=0)]
        raw = VertexData(np.arange(18, dtype="<f4").tobytes(), 6, [ChannelInfo(3, 0, 0, 0)])
        indices = list(struct.pack("<6H", 0, 1, 2, 2, 1, 0))
        mesh = Mesh([], empty, indices, None, 0, "test", submeshes, m_VertexData=raw, m_IndexFormat=0)
        mesh.object_reader = SimpleNamespace(version=(2022, 3, 43, 1))
        vertices, faces = mesh_geometry(mesh)
        np.testing.assert_array_equal(vertices[-1], [15, 16, 17])
        np.testing.assert_array_equal(faces, [[0, 1, 2], [5, 4, 3]])
        submeshes[1].baseVertex = 4
        with self.assertRaises(ValueError):
            mesh_geometry(mesh)


if __name__ == "__main__":
    unittest.main()
