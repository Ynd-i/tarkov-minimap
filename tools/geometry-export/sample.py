"""Generate a tiny, original Unity 2018 scene for the portable exporter's self-test."""

from pathlib import Path
from struct import pack

from UnityPy.enums import ClassIDType
from UnityPy.helpers.Tpk import get_typetree_node
from UnityPy.helpers.TypeTreeNode import TypeTreeNode
from UnityPy.helpers.UnityVersion import UnityVersion
from UnityPy.streams import EndianBinaryWriter

_VERSION = "2018.4.0f1"
_ENGINE = _VERSION.encode() + b"\0"


def _serialized(objects: list[tuple[int, bytes]], schema: bytes = b"") -> bytes:
    """Unity serialized file v17, Windows x64, one instance per type in path ID order."""
    meta = bytearray(_ENGINE + pack("<i?i", 19, bool(schema), len(objects)))
    for kind, _ in objects:
        meta += pack("<i?h", kind, False, -1)
        if kind == ClassIDType.MonoBehaviour:
            meta += bytes(16)  # script ID
        meta += bytes(16) + schema  # type hash, optional embedded type tree

    meta += pack("<i", len(objects))
    meta += bytes(-len(meta) % 4)
    data = bytearray()
    for index, (_, payload) in enumerate(objects):
        data += bytes(-len(data) % 8)
        meta += pack("<qIIi", index + 1, len(data), len(payload), index)
        data += payload
    meta += bytes(9)  # no script references, external references or user info

    offset = (20 + len(meta) + 15) // 16 * 16
    header = pack(">IIII4x", len(meta), offset + len(data), 17, offset)
    return (header + meta).ljust(offset, b"\0") + data


def _string(value: bytes) -> bytes:
    return pack("<I", len(value)) + value + bytes(-len(value) % 4)


def _preset_bundle(scene: bytes) -> bytes:
    # Copy the standard fields before appending the one scripted property. The
    # stock MonoBehaviour type tree is shared with the parser through a cache.
    kind = ClassIDType.MonoBehaviour
    base = get_typetree_node(kind, UnityVersion.from_str(_VERSION))
    fields = [
        (n.m_Level, n.m_Type, n.m_Name, n.m_ByteSize, n.m_MetaFlag)
        for n in base.traverse()
    ] + [
        (1, "vector", "_scenesResourceKeys", -1, 0),
        (2, "Array", "Array", -1, 0),
        (3, "int", "size", 4, 0),
        (3, "SceneKey", "data", -1, 0),
        (4, "string", "path", -1, 0),
        (5, "Array", "Array", -1, 0x4000),
        (6, "int", "size", 4, 0),
        (6, "char", "data", 1, 0),
    ]
    tree = TypeTreeNode.from_list([
        TypeTreeNode(level, typ, name, size, 1, m_Index=index, m_TypeFlags=0, m_MetaFlag=flags)
        for index, (level, typ, name, size, flags) in enumerate(fields)
    ])
    schema = EndianBinaryWriter(endian="<")
    tree.dump_blob(schema, 17)
    payload = pack("<12xB15x", 1) + _string(b"Test") + scene
    asset = _serialized([(kind, payload)], schema.bytes)

    # UnityFS v6, one uncompressed block and one directory entry.
    header = b"UnityFS\0" + pack(">I", 6) + b"5.x.x\0" + _ENGINE
    info = pack(">16xIIIH", 1, len(asset), len(asset), 0)
    info += pack(">IQQI", 1, 0, len(asset), 4) + b"CAB-test\0"
    total = len(header) + 20 + len(info) + len(asset)
    return header + pack(">QIII", total, len(info), len(info), 0x40) + info + asset


def write_sample(data: Path) -> None:
    """Populate an empty temporary data directory with one stationary solid wall."""
    owner = pack("<iq", 0, 1)
    null_ref = bytes(12)
    # Components point to the transform and box. Layer 0, untagged and active.
    game_object = pack("<iiqiqI", 2, 0, 2, 0, 3, 0) + _string(b"Wall") + pack("<H?", 0, True)
    transform = (
        owner
        + pack("<4f", 0, 0, 0, 1)  # identity rotation
        + pack("<3f", 0, 1, 3)  # world position
        + pack("<3f", 1, 1, 1)  # scale
        + bytes(4) + null_ref  # no children or parent
    )
    box = (
        owner + null_ref  # no physics material
        + pack("<??2x", False, True)  # solid, enabled
        + pack("<3f", 4, 2, 0.4)  # dimensions
        + pack("<3f", 0, 0, 0)  # local center
    )
    (data / "level0").write_bytes(_serialized([
        (ClassIDType.GameObject, game_object),
        (ClassIDType.Transform, transform),
        (ClassIDType.BoxCollider, box),
    ]))

    scene = pack("<I", 1) + _string(b"Assets/Test.unity")
    # Remaining BuildSettings arrays, GUID, flags and strings are empty.
    (data / "globalgamemanagers").write_bytes(_serialized([
        (ClassIDType.BuildSettings, scene + bytes(64)),
    ]))
    maps = data / "StreamingAssets" / "Windows" / "maps"
    maps.mkdir(parents=True)
    (maps / "factory_day_preset.bundle").write_bytes(_preset_bundle(scene))
