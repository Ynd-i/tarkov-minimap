"""Local-space collision surfaces. The scene reader applies the parent transforms."""

from functools import lru_cache

import numpy as np


def _vector(d, keys="xyz"):
    values = np.array([d[k] for k in keys], dtype=np.float64)
    if not np.isfinite(values).all():
        raise ValueError("Nonfinite vector")
    return values


def local_matrix(t):
    q = _vector(t["m_LocalRotation"], "xyzw")
    length = np.linalg.norm(q)
    if not length or not np.isfinite(length):
        raise ValueError("Invalid rotation")
    x, y, z, w = q / length
    rotation = np.array([
        [1 - 2*(y*y + z*z), 2*(x*y - z*w), 2*(x*z + y*w)],
        [2*(x*y + z*w), 1 - 2*(x*x + z*z), 2*(y*z - x*w)],
        [2*(x*z - y*w), 2*(y*z + x*w), 1 - 2*(x*x + y*y)],
    ])
    m = np.eye(4)
    m[:3, :3] = rotation * _vector(t["m_LocalScale"])
    m[:3, 3] = _vector(t["m_LocalPosition"])
    return m


_CORNERS = np.array([
    [-1, -1, -1], [1, -1, -1], [1, 1, -1], [-1, 1, -1],
    [-1, -1, 1], [1, -1, 1], [1, 1, 1], [-1, 1, 1],
]) * 0.5
_FACES = np.array([
    [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7],
    [0, 4, 7], [0, 7, 3], [1, 2, 6], [1, 6, 5],
    [0, 1, 5], [0, 5, 4], [2, 3, 7], [2, 7, 6],
])


@lru_cache(maxsize=2)
def _unit_sphere(split_equator):
    # A capsule separates the two equator rings to form the cylindrical section.
    sides = 16
    angles = np.arange(sides) * (2 * np.pi / sides)
    latitudes = np.arange(-3, 4) * np.pi / 8
    if split_equator:
        latitudes = np.insert(latitudes, 3, 0)
    points = [[0, -1, 0]]
    faces = []
    for latitude in latitudes:
        radius = np.cos(latitude)
        start = len(points)
        for i, angle in enumerate(angles):
            points.append([radius * np.cos(angle), np.sin(latitude), radius * np.sin(angle)])
            a, b = start + i, start + (i + 1) % sides
            if start == 1:
                faces.append([0, a, b])
            else:
                faces.extend([[a - sides, a, b], [a - sides, b, b - sides]])
    top = len(points)
    points.append([0, 1, 0])
    for i in range(sides):
        faces.append([start + i, top, start + (i + 1) % sides])
    return np.array(points), np.array(faces)


def primitive(kind, d):
    center = _vector(d["m_Center"])
    if kind == "BoxCollider":
        size = _vector(d["m_Size"])
        if np.any(size <= 0):
            raise ValueError("Invalid box size")
        return center + _CORNERS * size, _FACES
    if kind not in ("SphereCollider", "CapsuleCollider"):
        raise ValueError("Unknown primitive " + kind)
    radius = d["m_Radius"]
    if not np.isfinite(radius) or radius <= 0:
        raise ValueError("Invalid radius")
    extension = 0
    if kind == "CapsuleCollider":
        axis, height = d["m_Direction"], d["m_Height"]
        if axis not in (0, 1, 2) or not np.isfinite(height) or height <= 0:
            raise ValueError("Invalid capsule direction or height")
        extension = max(0, height / 2 - radius)
    unit, faces = _unit_sphere(extension > 0)
    points = unit * radius
    if extension:
        middle = len(points) // 2
        points[:middle, 1] -= extension
        points[middle:, 1] += extension
        points = np.roll(points, axis - 1, axis=1)
    return points + center, faces


def terrain_parts(data):
    hm = data["m_Heightmap"]
    n = hm["m_Resolution"]
    scale = _vector(hm["m_Scale"])
    heights, holes = hm["m_Heights"], hm.get("m_Holes")
    if isinstance(heights, (bytes, bytearray)):
        heights = np.frombuffer(heights, dtype="<i2")
    if n < 2 or len(heights) != n * n or np.any(scale <= 0):
        raise ValueError("Invalid terrain dimensions or scale")
    if holes is not None and len(holes) not in (0, (n - 1)**2):
        raise ValueError("Unsupported terrain holes mask")
    if isinstance(holes, (bytes, bytearray)):
        holes = np.frombuffer(holes, dtype=np.uint8)

    # Overlap one vertex row between strips. Each cell belongs to exactly one.
    rows = max(1, 65536 // n)
    for begin in range(0, n - 1, rows):
        end = min(begin + rows, n - 1)
        cells = np.arange((end - begin) * n).reshape(-1, n)[:, :-1]
        if holes is not None and len(holes):
            mask = holes[begin * (n - 1):end * (n - 1)]
            cells = cells[np.asarray(mask, dtype=bool).reshape(cells.shape)]
        if not cells.size:
            continue
        points = np.empty((end - begin + 1, n, 3))
        points[:, :, 0] = np.arange(n) * scale[0]
        points[:, :, 2] = np.arange(begin, end + 1)[:, None] * scale[2]
        samples = np.asarray(heights[begin * n:(end + 1) * n], dtype=np.float64)
        if not np.isfinite(samples).all():
            raise ValueError("Nonfinite terrain height")
        # Unity's PaintContext maps full terrain height to 32766 raw units.
        points[:, :, 1] = samples.reshape(-1, n) * (scale[1] / 32766)
        faces = cells.reshape(-1, 1) + [0, n, 1, 1, n, n + 1]
        yield points.reshape(-1, 3), faces.reshape(-1, 3)


def mesh_geometry(mesh):
    from UnityPy.helpers.MeshHelper import MeshHandler

    handler = MeshHandler(mesh)
    handler.process()
    vertices = np.asarray(handler.m_Vertices, dtype=np.float64)
    if vertices.ndim != 2 or vertices.shape[1] != 3 or not np.isfinite(vertices).all():
        raise ValueError("Invalid mesh points")
    parts = []
    for submesh, triangles in zip(mesh.m_SubMeshes, handler.get_triangles(), strict=True):
        if not triangles:
            continue
        # UnityPy 1.25.4 returns raw index-buffer values for each submesh.
        indices = np.asarray(triangles, dtype=np.int64)
        indices += submesh.baseVertex or 0
        if indices.ndim != 2 or indices.shape[1] != 3 or indices.min() < 0 or indices.max() >= len(vertices):
            raise ValueError("Invalid mesh indices")
        parts.append(indices)
    if not parts:
        raise ValueError("No mesh triangles")
    return vertices, parts[0] if len(parts) == 1 else np.concatenate(parts)
