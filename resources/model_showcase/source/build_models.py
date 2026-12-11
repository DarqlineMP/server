"""Writes every model, collision file and image of the model_showcase resource.

Run from anywhere with Python 3.10 or later; it needs nothing outside the standard library:

    python build_models.py

The files go to the resource folder above this script: `models/`, `textures/` and `images/`. Every model is built from
simple solids in code, so the script is the source of the art: change a size or a color here and run it again, or open
a written glb in Blender and keep working there (see README.md).
"""

import json
import math
import struct
import zlib
from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import final

Vec2 = tuple[float, float]
Vec3 = tuple[float, float, float]
Quat = tuple[float, float, float, float]
Color = tuple[int, int, int, int]

RESOURCE = Path(__file__).resolve().parent.parent

# ---- math --------------------------------------------------------------------------------------------------------------


def add(a: Vec3, b: Vec3) -> Vec3:
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def sub(a: Vec3, b: Vec3) -> Vec3:
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def scale(a: Vec3, k: float) -> Vec3:
    return (a[0] * k, a[1] * k, a[2] * k)


def dot(a: Vec3, b: Vec3) -> float:
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a: Vec3, b: Vec3) -> Vec3:
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def normalize(a: Vec3) -> Vec3:
    length = math.sqrt(dot(a, a))
    return scale(a, 1.0 / length)


def quat_axis_angle(axis: Vec3, degrees: float) -> Quat:
    """The unit quaternion x, y, z, w of a turn by `degrees` around `axis`."""
    half = math.radians(degrees) / 2.0
    s = math.sin(half)
    a = normalize(axis)
    return (a[0] * s, a[1] * s, a[2] * s, math.cos(half))


def quat_mul(a: Quat, b: Quat) -> Quat:
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    )


def quat_rotate(q: Quat, v: Vec3) -> Vec3:
    u = (q[0], q[1], q[2])
    t = scale(cross(u, v), 2.0)
    return add(add(v, scale(t, q[3])), cross(u, t))


def gl(p: Vec3) -> Vec3:
    """Game axes (x right, y forward, z up) to glTF axes (y up, z toward the viewer)."""
    return (p[0], p[2], -p[1])


def gl_quat(q: Quat) -> Quat:
    """A turn in game axes as the same turn in glTF axes."""
    x, y, z = gl((q[0], q[1], q[2]))
    return (x, y, z, q[3])


# ---- images ------------------------------------------------------------------------------------------------------------


def png(width: int, height: int, pixel: Callable[[int, int], Color]) -> bytes:
    """An RGBA PNG, 8 bits a channel; `pixel(x, y)` gives each pixel, rows from the top."""

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data))
        )

    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            rows.extend(pixel(x, y))
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + chunk(b"IEND", b"")
    )


def flat(color: Color) -> bytes:
    """An 8 by 8 image of one color."""
    return png(8, 8, lambda x, y: color)


def hazard_stripes() -> bytes:
    """Yellow and black diagonal stripes with a white edge, the deck of the ramp."""

    def pixel(x: int, y: int) -> Color:
        if y < 12 or y >= 244:
            return (235, 235, 235, 255)
        return (240, 190, 20, 255) if ((x + y) // 32) % 2 == 0 else (25, 25, 25, 255)

    return png(256, 256, pixel)


def planks() -> bytes:
    """Weathered boards running across the image, the walls of the windmill."""

    def pixel(x: int, y: int) -> Color:
        board = y // 32
        if y % 32 < 2:
            return (60, 38, 20, 255)
        grain = ((x * 7 + board * 53) % 23) - 11
        shade = 150 + (board % 3) * 12 + grain
        return (shade, int(shade * 0.68), int(shade * 0.42), 255)

    return png(256, 256, pixel)


def chain_link() -> bytes:
    """Diamonds of steel wire with clear gaps between them, the fence of the target."""

    def pixel(x: int, y: int) -> Color:
        on_wire = min((x + y) % 32, (x - y) % 32) < 3
        return (170, 175, 180, 255) if on_wire else (0, 0, 0, 0)

    return png(256, 256, pixel)


def drum_label() -> bytes:
    """A blue drum with two white bands and a white diamond, the drum that stands in for the game's barrel."""

    def pixel(x: int, y: int) -> Color:
        if 28 <= y < 44 or 212 <= y < 228:
            return (240, 240, 240, 255)
        if abs(x % 128 - 64) + abs(y - 128) < 40:
            return (240, 240, 240, 255)
        return (20, 70, 170, 255)

    return png(256, 256, pixel)


def jacket(base: Color) -> bytes:
    """A work jacket of `base` with two silver reflective bands."""

    def pixel(x: int, y: int) -> Color:
        if 96 <= y < 112 or 160 <= y < 176:
            return (210, 215, 220, 255)
        return (
            base
            if (x + y) % 9
            else (base[0] * 9 // 10, base[1] * 9 // 10, base[2] * 9 // 10, 255)
        )

    return png(128, 256, pixel)


def racing_stripes() -> bytes:
    """A dark blue body with two white stripes along the car: the roadster's paintjob."""

    def pixel(_x: int, y: int) -> Color:
        if 100 <= y < 118 or 138 <= y < 156:
            return (245, 245, 245, 255)
        return (18, 32, 90, 255)

    return png(256, 256, pixel)


def hydrant_paint() -> bytes:
    """Magenta and white checks, the image that retextures the game's yellow fire hydrants."""

    def pixel(x: int, y: int) -> Color:
        return (
            (220, 30, 150, 255)
            if (x // 32 + y // 32) % 2 == 0
            else (250, 250, 250, 255)
        )

    return png(256, 256, pixel)


def parcel_paint() -> bytes:
    """Yellow and black stripes, the image every cardboard box of the game draws by the pattern `cardbox*`."""

    def pixel(x: int, y: int) -> Color:
        return (245, 200, 30, 255) if (x + y) // 24 % 2 == 0 else (30, 30, 30, 255)

    return png(256, 256, pixel)


# The corners of a lightning bolt in a disc of radius 1, clockwise from its top left, y down.
BOLT = [
    (0.11, -0.79),
    (0.32, -0.79),
    (0.06, -0.13),
    (0.4, -0.13),
    (-0.18, 0.79),
    (-0.05, 0.1),
    (-0.39, 0.1),
]


def sticker_pixel(dx: float, dy: float, radius: float) -> Color:
    """A pixel `dx`, `dy` from the center of a round sticker of `radius`: a yellow lightning bolt on a purple disc with
    a white rim, clear around it."""
    r = math.hypot(dx, dy) / radius
    if r > 1:
        return (0, 0, 0, 0)
    if r > 0.9:
        return (250, 250, 250, 255)
    x, y = dx / radius, dy / radius
    inside = False
    for (ax, ay), (bx, by) in zip(BOLT, BOLT[1:] + BOLT[:1]):
        if (ay > y) != (by > y) and x < ax + (y - ay) * (bx - ax) / (by - ay):
            inside = not inside
    return (255, 214, 40, 255) if inside else (110, 40, 170, 255)


def sticker() -> bytes:
    """One round sticker; the overlay effects draw it over a texture of the game, which shows through its clear pixels."""
    return png(256, 256, lambda x, y: sticker_pixel(x + 0.5 - 128, y + 0.5 - 128, 124))


def advert_stickers() -> bytes:
    """Four round stickers, two by two, each in the middle of a quarter of the image: the van's texture of adverts holds
    four adverts so, and a van shows one of them."""

    def pixel(x: int, y: int) -> Color:
        return sticker_pixel(x % 256 + 0.5 - 128, y % 128 + 0.5 - 64, 56)

    return png(512, 256, pixel)


# ---- geometry ----------------------------------------------------------------------------------------------------------


@dataclass
class Primitive:
    """Triangles of one material: positions and normals in glTF axes, counter-clockwise seen from outside."""

    positions: list[Vec3] = field(default_factory=list)
    normals: list[Vec3] = field(default_factory=list)
    uvs: list[Vec2] = field(default_factory=list)
    indices: list[int] = field(default_factory=list)
    joints: list[tuple[int, int, int, int]] = field(default_factory=list)
    weights: list[tuple[float, float, float, float]] = field(default_factory=list)


UvMap = Callable[[Vec3, Vec3], Vec2]


def planar_uv(tile: float) -> UvMap:
    """Texture coordinates projected along the axis a face looks along, one image every `tile` meters."""

    def uv(p: Vec3, n: Vec3) -> Vec2:
        axis = max(range(3), key=lambda k: abs(n[k]))
        u_axis, v_axis = [k for k in range(3) if k != axis]
        return (p[u_axis] / tile, -p[v_axis] / tile)

    return uv


class Mesh:
    """Geometry by material, built in game axes from flat-shaded convex solids."""

    def __init__(self) -> None:
        self.parts: dict[str, Primitive] = {}

    def polygon(
        self, material: str, corners: Sequence[Vec3], outward: Vec3, uv: UvMap
    ) -> None:
        """A flat convex polygon; `outward` is any direction on its outer side."""
        n = normalize(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])))
        points = list(corners)
        if dot(n, outward) < 0:
            points.reverse()
            n = scale(n, -1.0)
        prim = self.parts.setdefault(material, Primitive())
        base = len(prim.positions)
        for p in points:
            prim.positions.append(gl(p))
            prim.normals.append(gl(n))
            prim.uvs.append(uv(p, n))
        for k in range(1, len(points) - 1):
            prim.indices += [base, base + k, base + k + 1]

    def solid(self, material: str, faces: Sequence[Sequence[Vec3]], uv: UvMap) -> None:
        """A convex solid given by its faces; each face turns away from the solid's middle."""
        corners = [p for f in faces for p in f]
        middle = scale(
            (
                sum(p[0] for p in corners),
                sum(p[1] for p in corners),
                sum(p[2] for p in corners),
            ),
            1.0 / len(corners),
        )
        for f in faces:
            face_middle = scale(
                (sum(p[0] for p in f), sum(p[1] for p in f), sum(p[2] for p in f)),
                1.0 / len(f),
            )
            self.polygon(material, f, sub(face_middle, middle), uv)

    def hexahedron(self, material: str, c: Sequence[Vec3], uv: UvMap) -> None:
        """Six quads over eight corners indexed x + 2y + 4z (0 the low side, 1 the high side of each axis)."""
        quads = [
            (0, 2, 6, 4),
            (1, 3, 7, 5),
            (0, 1, 5, 4),
            (2, 3, 7, 6),
            (0, 1, 3, 2),
            (4, 5, 7, 6),
        ]
        self.solid(material, [[c[i] for i in q] for q in quads], uv)

    def box(self, material: str, lo: Vec3, hi: Vec3, uv: UvMap | None = None) -> None:
        corners = [
            (
                hi[0] if i & 1 else lo[0],
                hi[1] if i & 2 else lo[1],
                hi[2] if i & 4 else lo[2],
            )
            for i in range(8)
        ]
        self.hexahedron(material, corners, uv or planar_uv(1.0))

    def cylinder(
        self,
        material: str,
        center: Vec3,
        axis: Vec3,
        radius: float,
        length: float,
        sides: int = 16,
        cap_material: str | None = None,
    ) -> None:
        """A cylinder around `axis` through `center`, smooth sides and flat caps; `u` runs around it, `v` along."""
        a = normalize(axis)
        helper = (0.0, 0.0, 1.0) if abs(a[2]) < 0.9 else (1.0, 0.0, 0.0)
        u = normalize(cross(a, helper))
        v = cross(a, u)
        half = scale(a, length / 2.0)
        ring = [
            add(
                scale(u, math.cos(2 * math.pi * i / sides)),
                scale(v, math.sin(2 * math.pi * i / sides)),
            )
            for i in range(sides + 1)
        ]
        prim = self.parts.setdefault(material, Primitive())
        base = len(prim.positions)
        for i, r in enumerate(ring):
            for end, t in ((-1.0, 0.0), (1.0, 1.0)):
                prim.positions.append(
                    gl(add(add(center, scale(half, end)), scale(r, radius)))
                )
                prim.normals.append(gl(r))
                prim.uvs.append((i / sides, t))
        for i in range(sides):
            a0, a1, b0, b1 = (
                base + 2 * i,
                base + 2 * i + 1,
                base + 2 * i + 2,
                base + 2 * i + 3,
            )
            # Counter-clockwise from outside: the ring turns from u toward v, which is a turn around +axis.
            prim.indices += [a0, b0, b1, a0, b1, a1]
        for end in (-1.0, 1.0):
            cap = [
                add(add(center, scale(half, end)), scale(r, radius)) for r in ring[:-1]
            ]
            self.polygon(
                cap_material or material, cap, scale(a, end), planar_uv(radius * 2.0)
            )

    def sphere(
        self, material: str, center: Vec3, radius: float, around: int, down: int
    ) -> None:
        """A sphere of `around` segments around +Z and `down` from pole to pole, smooth; `u` runs around, `v` down."""
        prim = self.parts.setdefault(material, Primitive())
        base = len(prim.positions)
        for j in range(down + 1):
            theta = math.pi * j / down
            for i in range(around + 1):
                phi = 2 * math.pi * i / around
                n = (
                    math.sin(theta) * math.cos(phi),
                    math.sin(theta) * math.sin(phi),
                    math.cos(theta),
                )
                prim.positions.append(gl(add(center, scale(n, radius))))
                prim.normals.append(gl(n))
                prim.uvs.append((i / around, j / down))
        row = around + 1
        for j in range(down):
            for i in range(around):
                a, b = base + j * row + i, base + (j + 1) * row + i
                # Counter-clockwise from outside: south, then east. The triangles that close on a pole are left out.
                if j < down - 1:
                    prim.indices += [a, b, b + 1]
                if j > 0:
                    prim.indices += [a, b + 1, a + 1]


# ---- glb ---------------------------------------------------------------------------------------------------------------

FLOAT, UBYTE, USHORT = 5126, 5121, 5123


@dataclass
class Material:
    name: str
    color: tuple[float, float, float, float] = (1.0, 1.0, 1.0, 1.0)
    metallic: float = 0.0
    roughness: float = 0.8
    image: bytes | None = None
    emission: tuple[float, float, float] | None = None
    emission_strength: float = 1.0
    # glTF's alphaMode: "MASK" draws only where the image's alpha reaches the cutoff.
    alpha_mode: str | None = None


@final
class Gltf:
    """A glTF 2.0 binary document under construction."""

    def __init__(self) -> None:
        self.blob = bytearray()
        self.views: list[dict[str, int]] = []
        self.accessors: list[dict[str, object]] = []
        self.images: list[dict[str, object]] = []
        self.textures: list[dict[str, int]] = []
        self.materials: list[dict[str, object]] = []
        self.material_index: dict[str, int] = {}
        self.meshes: list[dict[str, object]] = []
        self.nodes: list[dict[str, object]] = []
        self.children: dict[int, list[int]] = {}
        self.roots: list[int] = []
        self.extensions: list[str] = []
        # Top-level sections the builders fill in themselves: `skins`, `animations`.
        self.extra: dict[str, object] = {}

    def _view(self, data: bytes) -> int:
        self.blob.extend(b"\0" * (-len(self.blob) % 4))
        self.views.append(
            {"buffer": 0, "byteOffset": len(self.blob), "byteLength": len(data)}
        )
        self.blob.extend(data)
        return len(self.views) - 1

    def accessor(
        self,
        values: Sequence[float] | Sequence[int],
        component: int,
        kind: str,
        count: int,
    ) -> int:
        fmt = {FLOAT: "f", UBYTE: "B", USHORT: "H"}[component]
        view = self._view(struct.pack(f"<{len(values)}{fmt}", *values))
        acc: dict[str, object] = {
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": kind,
        }
        if kind == "SCALAR" and component == FLOAT:
            acc["min"], acc["max"] = [min(values)], [max(values)]
        if kind == "VEC3" and component == FLOAT:
            acc["min"] = [
                min(float(values[i]) for i in range(k, len(values), 3))
                for k in range(3)
            ]
            acc["max"] = [
                max(float(values[i]) for i in range(k, len(values), 3))
                for k in range(3)
            ]
        self.accessors.append(acc)
        return len(self.accessors) - 1

    def material(self, m: Material) -> int:
        if m.name in self.material_index:
            return self.material_index[m.name]
        pbr: dict[str, object] = {
            "baseColorFactor": list(m.color),
            "metallicFactor": m.metallic,
            "roughnessFactor": m.roughness,
        }
        if m.image is not None:
            self.images.append(
                {"bufferView": self._view(m.image), "mimeType": "image/png"}
            )
            self.textures.append({"source": len(self.images) - 1})
            pbr["baseColorTexture"] = {"index": len(self.textures) - 1}
        entry: dict[str, object] = {"name": m.name, "pbrMetallicRoughness": pbr}
        if m.alpha_mode is not None:
            entry["alphaMode"] = m.alpha_mode
        if m.emission is not None:
            entry["emissiveFactor"] = list(m.emission)
            if m.emission_strength != 1.0:
                entry["extensions"] = {
                    "KHR_materials_emissive_strength": {
                        "emissiveStrength": m.emission_strength
                    }
                }
                if "KHR_materials_emissive_strength" not in self.extensions:
                    self.extensions.append("KHR_materials_emissive_strength")
        self.materials.append(entry)
        self.material_index[m.name] = len(self.materials) - 1
        return len(self.materials) - 1

    def mesh(self, mesh: Mesh, materials: dict[str, Material]) -> int:
        prims: list[dict[str, object]] = []
        for name, p in mesh.parts.items():
            count = len(p.positions)
            attributes: dict[str, int] = {
                "POSITION": self.accessor(
                    [c for v in p.positions for c in v], FLOAT, "VEC3", count
                ),
                "NORMAL": self.accessor(
                    [c for v in p.normals for c in v], FLOAT, "VEC3", count
                ),
                "TEXCOORD_0": self.accessor(
                    [c for v in p.uvs for c in v], FLOAT, "VEC2", count
                ),
            }
            if p.joints:
                attributes["JOINTS_0"] = self.accessor(
                    [c for v in p.joints for c in v], UBYTE, "VEC4", count
                )
                attributes["WEIGHTS_0"] = self.accessor(
                    [c for v in p.weights for c in v], FLOAT, "VEC4", count
                )
            prims.append(
                {
                    "attributes": attributes,
                    "indices": self.accessor(
                        p.indices, USHORT, "SCALAR", len(p.indices)
                    ),
                    "material": self.material(materials[name]),
                }
            )
        self.meshes.append({"primitives": prims})
        return len(self.meshes) - 1

    def node(
        self,
        name: str,
        mesh: int | None = None,
        translation: Vec3 | None = None,
        rotation: Quat | None = None,
        children: Sequence[int] = (),
        root: bool = False,
        moving: bool = False,
        skin: int | None = None,
    ) -> int:
        """A node; positions and turns are in glTF axes. A `moving` node carries all of translation, rotation, scale."""
        n: dict[str, object] = {"name": name}
        if mesh is not None:
            n["mesh"] = mesh
        if skin is not None:
            n["skin"] = skin
        if translation is not None or moving:
            n["translation"] = list(translation or (0.0, 0.0, 0.0))
        if rotation is not None or moving:
            n["rotation"] = list(rotation or (0.0, 0.0, 0.0, 1.0))
        if moving:
            n["scale"] = [1.0, 1.0, 1.0]
        self.nodes.append(n)
        index = len(self.nodes) - 1
        self.children[index] = list(children)
        if root:
            self.roots.append(index)
        return index

    def attach(self, parent: int, child: int) -> None:
        self.children[parent].append(child)

    def write(self, path: Path) -> None:
        for index, children in self.children.items():
            if children:
                self.nodes[index]["children"] = children
        self.blob.extend(b"\0" * (-len(self.blob) % 4))
        doc: dict[str, object] = {
            "asset": {
                "version": "2.0",
                "generator": "DarqlineMP model_showcase build_models.py",
            },
            "scene": 0,
            "scenes": [{"nodes": self.roots}],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "materials": self.materials,
            "accessors": self.accessors,
            "bufferViews": self.views,
            "buffers": [{"byteLength": len(self.blob)}],
            **self.extra,
        }
        if self.images:
            doc["images"], doc["textures"] = self.images, self.textures
        if self.extensions:
            doc["extensionsUsed"] = self.extensions
        js = json.dumps(doc, separators=(",", ":")).encode()
        js += b" " * (-len(js) % 4)
        out = struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(js) + 8 + len(self.blob))
        out += struct.pack("<II", len(js), 0x4E4F534A) + js
        out += struct.pack("<II", len(self.blob), 0x004E4942) + bytes(self.blob)
        save(path, out)


def save(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    _ = path.write_bytes(data)
    print(f"{len(data):8} {path.relative_to(RESOURCE).as_posix()}")


# ---- ramp: an object with a collision file -----------------------------------------------------------------------------

RAMP_WIDTH, RAMP_LENGTH, RAMP_HEIGHT = 4.0, 8.0, 1.8


def ramp_corners() -> list[Vec3]:
    """The wedge: its low edge on the ground at the back (-y), its high edge at the front (+y)."""
    w, h, l = RAMP_WIDTH / 2, RAMP_HEIGHT, RAMP_LENGTH / 2
    return [
        (-w, -l, 0.0),
        (w, -l, 0.0),
        (-w, l, 0.0),
        (w, l, 0.0),
        (-w, l, h),
        (w, l, h),
    ]


def build_ramp() -> None:
    c = ramp_corners()
    w, l = RAMP_WIDTH / 2, RAMP_LENGTH / 2
    # Across the deck once, along it every 2 m.
    deck: UvMap = lambda p, n: ((p[0] + w) / RAMP_WIDTH, (p[1] + l) / 2.0)
    mesh = Mesh()
    mesh.polygon("deck", [c[0], c[1], c[5], c[4]], (0.0, -1.0, 1.0), deck)
    steel = planar_uv(2.0)
    mesh.polygon("steel", [c[0], c[2], c[4]], (-1.0, 0.0, 0.0), steel)
    mesh.polygon("steel", [c[1], c[3], c[5]], (1.0, 0.0, 0.0), steel)
    mesh.polygon("steel", [c[2], c[3], c[5], c[4]], (0.0, 1.0, 0.0), steel)
    mesh.polygon("steel", [c[0], c[1], c[3], c[2]], (0.0, 0.0, -1.0), steel)
    # Guard rails along both sides of the deck: drawn, but left out of the collision file.
    slope = RAMP_HEIGHT / RAMP_LENGTH
    for x in (-w, w - 0.12):
        rail = [
            (x + (0.12 if i & 1 else 0.0), l if i & 2 else -l, 0.0) for i in range(4)
        ]
        top = [(p[0], p[1], (p[1] + l) * slope + 0.35) for p in rail]
        bottom = [(p[0], p[1], (p[1] + l) * slope) for p in rail]
        mesh.hexahedron("rail", bottom + top, steel)
    materials = {
        "deck": Material("deck", image=hazard_stripes(), roughness=0.6),
        "steel": Material(
            "steel", color=(0.45, 0.47, 0.5, 1.0), metallic=0.8, roughness=0.45
        ),
        "rail": Material(
            "rail", color=(0.8, 0.1, 0.08, 1.0), metallic=0.3, roughness=0.5
        ),
    }
    g = Gltf()
    _ = g.node("ramp", g.mesh(mesh, materials), root=True)
    g.write(RESOURCE / "models" / "ramp.glb")

    # The collision: the wedge's five faces as a triangle mesh, counter-clockwise seen from outside.
    triangles = [
        (0, 1, 5),
        (0, 5, 4),
        (0, 4, 2),
        (1, 3, 5),
        (2, 4, 5),
        (2, 5, 3),
        (0, 2, 3),
        (0, 3, 1),
    ]
    save(RESOURCE / "models" / "ramp.col", col3("ramp", c, triangles))


def col3(
    name: str,
    vertices: Sequence[Vec3],
    triangles: Sequence[tuple[int, int, int]],
    surface: int = 0,
) -> bytes:
    """A COL3 collision file of one model with a triangle mesh: header, bounds, counts, offsets, vertices, faces.

    Offsets count from the fifth byte of the file; vertices are 16-bit fixed point, 1/128 m. `triangles` are
    counter-clockwise seen from outside; a COL file winds its faces the other way, since the game takes (c - a) x (b - a)
    for a face's normal.
    """
    lo = tuple(min(v[k] for v in vertices) for k in range(3))
    hi = tuple(max(v[k] for v in vertices) for k in range(3))
    center = tuple((lo[k] + hi[k]) / 2 for k in range(3))
    radius = max(math.dist(center, v) for v in vertices)
    body = 120
    verts = b"".join(struct.pack("<3h", *(round(c * 128) for c in v)) for v in vertices)
    verts += b"\0" * (-len(verts) % 4)
    faces = b"".join(struct.pack("<3HBB", a, c, b, surface, 0) for a, b, c in triangles)
    vert_at, face_at = body, body + len(verts)
    head = bytearray(body)
    head[0:4] = b"COL3"
    head[8 : 8 + len(name)] = name.encode()
    struct.pack_into("<3f3f3ff", head, 32, *lo, *hi, *center, radius)
    struct.pack_into("<HHHBBI", head, 72, 0, 0, len(triangles), 0, 0, 0x2)
    struct.pack_into(
        "<6I", head, 84, body - 4, body - 4, 0, vert_at - 4, face_at - 4, 0
    )
    struct.pack_into("<I", head, 4, body + len(verts) + len(faces) - 8)
    return bytes(head) + verts + faces


# ---- windmill: a broken look, pieces and a moving part --------------------------------------------------------------

TOWER_BASE, TOWER_TOP, TOWER_HEIGHT = 1.8, 0.8, 9.0
HUB: Vec3 = (0.0, -1.6, 9.6)


def tower_corners(z0: float, z1: float) -> list[Vec3]:
    def half(z: float) -> float:
        return TOWER_BASE + (TOWER_TOP - TOWER_BASE) * z / TOWER_HEIGHT

    corners: list[Vec3] = []
    for i in range(8):
        z = z1 if i & 4 else z0
        h = half(z)
        corners.append((h if i & 1 else -h, h if i & 2 else -h, z))
    return corners


def sail_turn(degrees: float) -> Quat:
    """A turn around the hub's axis, game y."""
    return quat_axis_angle((0.0, 1.0, 0.0), degrees)


def sail(mesh: Mesh, degrees: float) -> None:
    """One sail of the blades, a spar and a canvas along z, turned `degrees` around the hub."""
    q = sail_turn(degrees)

    def place(p: Vec3) -> Vec3:
        return quat_rotate(q, p)

    spar = [
        (
            -0.08 if i & 1 == 0 else 0.08,
            -0.08 if i & 2 == 0 else 0.08,
            0.3 if i & 4 == 0 else 5.2,
        )
        for i in range(8)
    ]
    mesh.hexahedron("spar", [place(p) for p in spar], planar_uv(1.0))
    canvas = [
        (
            0.1 if i & 1 == 0 else 0.95,
            -0.03 if i & 2 == 0 else 0.03,
            1.0 if i & 4 == 0 else 5.0,
        )
        for i in range(8)
    ]
    mesh.hexahedron("canvas", [place(p) for p in canvas], planar_uv(1.0))


def build_windmill() -> None:
    walls = planar_uv(2.0)
    materials = {
        "walls": Material("walls", image=planks()),
        "roof": Material("roof", color=(0.35, 0.12, 0.08, 1.0), roughness=0.7),
        "spar": Material("spar", color=(0.3, 0.2, 0.12, 1.0)),
        "canvas": Material("canvas", color=(0.92, 0.9, 0.82, 1.0), roughness=0.9),
        "rubble": Material("rubble", color=(0.32, 0.24, 0.17, 1.0)),
    }
    g = Gltf()

    # Intact: the tower and its cap. They stand still and are the model's collision.
    tower = Mesh()
    tower.hexahedron("walls", tower_corners(0.0, TOWER_HEIGHT), walls)
    tower.box("roof", (-1.1, -1.25, TOWER_HEIGHT), (1.1, 1.25, TOWER_HEIGHT + 1.4))
    tower.cylinder("spar", (0.0, -1.4, HUB[2]), (0.0, 1.0, 0.0), 0.18, 0.3)
    intact = g.node("tower", g.mesh(tower, materials), root=True)

    # The moving part: the blades turn around the hub, 360 degrees in 8 seconds.
    blades = Mesh()
    blades.cylinder("spar", (0.0, 0.0, 0.0), (0.0, 1.0, 0.0), 0.3, 0.3)
    for k in range(4):
        sail(blades, 45.0 + 90.0 * k)
    blade_node = g.node(
        "blades", g.mesh(blades, materials), translation=gl(HUB), moving=True
    )
    g.attach(intact, blade_node)

    # The broken look: a stump of the tower and a heap of boards.
    broken = Mesh()
    broken.hexahedron("walls", tower_corners(0.0, 2.6), walls)
    broken.box("rubble", (-2.6, -2.2, 0.0), (-0.9, -0.6, 0.5))
    broken.box("rubble", (0.9, 0.4, 0.0), (2.4, 2.4, 0.35))
    _ = g.node("broken", g.mesh(broken, materials), root=True)

    # Pieces: what flies off when the windmill breaks, each where it stands on the intact model.
    pieces: list[int] = []
    # A piece collides as the box around it in its node's axes, so each sail lies along its node's axis.
    for k in range(4):
        piece = Mesh()
        sail(piece, 0.0)
        turn = gl_quat(sail_turn(45.0 + 90.0 * k))
        pieces.append(
            g.node(
                f"sail_{k + 1}",
                g.mesh(piece, materials),
                translation=gl(HUB),
                rotation=turn,
            )
        )
    cap = Mesh()
    cap.box("roof", (-1.1, -1.25, 0.0), (1.1, 1.25, 1.4))
    pieces.append(
        g.node("cap", g.mesh(cap, materials), translation=gl((0.0, 0.0, TOWER_HEIGHT)))
    )
    for k, (z0, z1) in enumerate(((2.6, 4.8), (4.8, 7.0), (7.0, TOWER_HEIGHT))):
        section = Mesh()
        section.hexahedron(
            "walls", [sub(p, (0.0, 0.0, z0)) for p in tower_corners(z0, z1)], walls
        )
        pieces.append(
            g.node(
                f"wall_{k + 1}",
                g.mesh(section, materials),
                translation=gl((0.0, 0.0, z0)),
            )
        )
    _ = g.node("pieces", children=pieces, root=True)

    # The first animation loops on every windmill: keys every quarter turn, so each step turns the short way.
    seconds = 8.0
    times = [seconds * k / 4 for k in range(5)]
    turns = [gl_quat(quat_axis_angle((0.0, -1.0, 0.0), 90.0 * k)) for k in range(5)]
    acc = g.accessor(times, FLOAT, "SCALAR", len(times))
    rot_acc = g.accessor([c for q in turns for c in q], FLOAT, "VEC4", len(turns))
    g.extra["animations"] = [
        {
            "name": "turn",
            "samplers": [{"input": acc, "output": rot_acc, "interpolation": "LINEAR"}],
            "channels": [
                {"sampler": 0, "target": {"node": blade_node, "path": "rotation"}}
            ],
        }
    ]
    g.write(RESOURCE / "models" / "windmill.glb")


# ---- lantern: hours --------------------------------------------------------------------------------------------------


def build_lantern() -> None:
    materials = {
        "iron": Material(
            "iron", color=(0.08, 0.09, 0.1, 1.0), metallic=0.9, roughness=0.5
        ),
        "glow": Material(
            "glow",
            color=(1.0, 0.95, 0.8, 1.0),
            emission=(1.0, 0.75, 0.35),
            emission_strength=6.0,
        ),
    }
    mesh = Mesh()
    mesh.box("iron", (-0.25, -0.25, 0.0), (0.25, 0.25, 0.3))
    mesh.cylinder("iron", (0.0, 0.0, 1.8), (0.0, 0.0, 1.0), 0.07, 3.0, sides=10)
    mesh.box("iron", (-0.3, -0.3, 3.3), (0.3, 0.3, 3.36))
    mesh.box("glow", (-0.24, -0.24, 3.36), (0.24, 0.24, 3.9))
    mesh.hexahedron(
        "iron",
        [(-0.32, -0.32, 3.9), (0.32, -0.32, 3.9), (-0.32, 0.32, 3.9), (0.32, 0.32, 3.9)]
        + [
            (-0.05, -0.05, 4.2),
            (0.05, -0.05, 4.2),
            (-0.05, 0.05, 4.2),
            (0.05, 0.05, 4.2),
        ],
        planar_uv(1.0),
    )
    g = Gltf()
    _ = g.node("lantern", g.mesh(mesh, materials), root=True)
    g.write(RESOURCE / "models" / "lantern.glb")


# ---- globe: levels of detail -----------------------------------------------------------------------------------------

# Segments around and from pole to pole of the full sphere and of each coarser level, and the color each draws in: a
# level here has a color of its own to show where it starts, where a real model's levels keep its materials.
GLOBE_LEVELS: list[tuple[str, int, int, tuple[float, float, float, float]]] = [
    ("globe", 48, 24, (0.85, 0.85, 0.8, 1.0)),
    ("lod1", 24, 12, (0.2, 0.7, 0.25, 1.0)),
    ("lod2", 12, 6, (0.2, 0.35, 0.85, 1.0)),
    ("lod3", 6, 3, (0.9, 0.75, 0.15, 1.0)),
]


def build_globe() -> None:
    g = Gltf()
    for name, around, down, color in GLOBE_LEVELS:
        mesh = Mesh()
        mesh.sphere(name, (0.0, 0.0, 1.5), 1.5, around, down)
        materials = {name: Material(name, color=color, roughness=0.6)}
        _ = g.node(name, g.mesh(mesh, materials), root=True)
    g.write(RESOURCE / "models" / "globe.glb")


# ---- drum: a replacement of a game model ------------------------------------------------------------------------------


def build_drum() -> None:
    materials = {
        "drum": Material("drum", image=drum_label(), metallic=0.4, roughness=0.5),
        "lid": Material(
            "lid", color=(0.55, 0.57, 0.6, 1.0), metallic=0.8, roughness=0.4
        ),
    }
    mesh = Mesh()
    mesh.cylinder(
        "drum",
        (0.0, 0.0, 0.45),
        (0.0, 0.0, 1.0),
        0.3,
        0.9,
        sides=20,
        cap_material="lid",
    )
    for z in (0.22, 0.68):
        mesh.cylinder("lid", (0.0, 0.0, z), (0.0, 0.0, 1.0), 0.315, 0.04, sides=20)
    g = Gltf()
    _ = g.node("drum", g.mesh(mesh, materials), root=True)
    g.write(RESOURCE / "models" / "drum.glb")


# ---- roadster: a vehicle model with a paintjob ------------------------------------------------------------------------

# The car's extent for the body's texture coordinates: the paintjob covers the body seen from above and from each side.
BODY_LO: Vec3 = (-1.0, -2.3, -0.4)
BODY_HI: Vec3 = (1.0, 2.3, 0.85)


def body_uv(origin: Vec3) -> UvMap:
    """Texture coordinates over the whole car for a part whose frame stands at `origin`: u along the car, v across it
    from above and up it from the sides, so stripes along v = 0.5 run over the bonnet, the roof and the boot."""

    def uv(p: Vec3, n: Vec3) -> Vec2:
        q = add(p, origin)
        along = (q[1] - BODY_LO[1]) / (BODY_HI[1] - BODY_LO[1])
        across = (q[0] - BODY_LO[0]) / (BODY_HI[0] - BODY_LO[0])
        up = (q[2] - BODY_LO[2]) / (BODY_HI[2] - BODY_LO[2])
        axis = max(range(3), key=lambda k: abs(n[k]))
        if axis == 2:
            return (along, across)
        if axis == 0:
            return (along, 1.0 - up)
        return (across, 1.0 - up)

    return uv


def build_roadster() -> None:
    materials = {
        "body_color1": Material("body_color1"),
        "trim_color2": Material("trim_color2"),
        "glass": Material("glass", color=(0.2, 0.25, 0.3, 0.5)),
        "chrome": Material("chrome"),
        # A vehicle draws no glb colors: dark parts take a small dark image.
        "interior": Material("interior", image=flat((40, 36, 32, 255))),
        "tire": Material("tire", image=flat((22, 22, 22, 255))),
        "light_fl": Material("light_fl"),
        "light_fr": Material("light_fr"),
        "light_rl": Material("light_rl"),
        "light_rr": Material("light_rr"),
    }
    g = Gltf()

    def frame(
        name: str,
        origin: Vec3,
        mesh: Mesh | None = None,
        children: Sequence[int] = (),
        root: bool = True,
    ) -> int:
        index = None if mesh is None else g.mesh(mesh, materials)
        return g.node(name, index, translation=gl(origin), children=children, root=root)

    paint = body_uv((0.0, 0.0, 0.0))

    def shell(body: Mesh) -> None:
        """The hull, a wedge nose with straight sides and a flat deck at 0.2 m, and the cabin: glass all round under a
        painted roof."""
        body.hexahedron(
            "body_color1",
            [
                (-0.9, -2.2, -0.35),
                (0.9, -2.2, -0.35),
                (-0.9, 2.2, -0.35),
                (0.9, 2.2, -0.35),
            ]
            + [
                (-0.9, -2.2, 0.2),
                (0.9, -2.2, 0.2),
                (-0.88, 2.2, 0.0),
                (0.88, 2.2, 0.0),
            ],
            paint,
        )
        body.hexahedron(
            "glass",
            [
                (-0.82, -1.0, 0.2),
                (0.82, -1.0, 0.2),
                (-0.82, 0.85, 0.15),
                (0.82, 0.85, 0.15),
            ]
            + [
                (-0.68, -0.75, 0.72),
                (0.68, -0.75, 0.72),
                (-0.68, 0.2, 0.72),
                (0.68, 0.2, 0.72),
            ],
            planar_uv(1.0),
        )
        body.box("body_color1", (-0.7, -0.78, 0.72), (0.7, 0.24, 0.78), paint)

    def lamps(body: Mesh) -> None:
        for name, x, y in (
            ("light_fl", -0.62, 2.2),
            ("light_fr", 0.62, 2.2),
            ("light_rl", -0.62, -2.2),
            ("light_rr", 0.62, -2.2),
        ):
            body.box(name, (x - 0.2, y - 0.03, -0.12), (x + 0.2, y + 0.03, 0.04))

    body = Mesh()
    shell(body)
    body.box("interior", (-0.75, -0.9, 0.2), (0.75, 0.6, 0.42))
    body.box("chrome", (-0.55, 2.19, -0.2), (0.55, 2.24, -0.02))
    lamps(body)
    # Levels of detail hang on the frame whose mesh they stand for: from 25 m the chassis loses its interior and its
    # grille, from 50 m its lamps too. The other parts are single boxes already and the wheels always draw in full, so
    # they draw their full mesh at every level.
    near = Mesh()
    shell(near)
    lamps(near)
    far = Mesh()
    shell(far)
    levels = [
        g.node("lod1", g.mesh(near, materials)),
        g.node("lod2", g.mesh(far, materials)),
    ]
    _ = frame("chassis", (0.0, 0.0, 0.0), body, children=levels)

    wheel_y, wheel_x, wheel_z = 1.35, 0.82, -0.3
    for name, side, y in (
        ("wheel_lf", -1.0, wheel_y),
        ("wheel_rf", 1.0, wheel_y),
        ("wheel_lb", -1.0, -wheel_y),
        ("wheel_rb", 1.0, -wheel_y),
    ):
        wheel = Mesh()
        wheel.cylinder("tire", (0.0, 0.0, 0.0), (1.0, 0.0, 0.0), 0.34, 0.24, sides=20)
        wheel.cylinder(
            "chrome", (side * 0.125, 0.0, 0.0), (1.0, 0.0, 0.0), 0.2, 0.02, sides=20
        )
        _ = frame(name, (side * wheel_x, y, wheel_z), wheel)

    # Parts that open or come off: each frame at its hinge, the look on its `_ok` child.
    def part(name: str, hinge: Vec3, material: str, lo: Vec3, hi: Vec3) -> None:
        look = Mesh()
        look.box(material, lo, hi, body_uv(hinge))
        ok = frame(f"{name}_ok", (0.0, 0.0, 0.0), look, root=False)
        _ = frame(name, hinge, children=[ok])

    part(
        "door_lf", (-0.9, 0.7, 0.0), "body_color1", (-0.05, -1.3, -0.3), (0.0, 0.0, 0.2)
    )
    part("door_rf", (0.9, 0.7, 0.0), "body_color1", (0.0, -1.3, -0.3), (0.05, 0.0, 0.2))
    part(
        "bonnet",
        (0.0, 0.85, 0.2),
        "body_color1",
        (-0.84, 0.0, -0.18),
        (0.84, 1.3, 0.02),
    )
    part(
        "boot", (0.0, -1.0, 0.2), "body_color1", (-0.84, -1.15, 0.0), (0.84, 0.0, 0.04)
    )
    part(
        "bump_front",
        (0.0, 2.2, -0.22),
        "trim_color2",
        (-0.95, 0.0, -0.14),
        (0.95, 0.12, 0.08),
    )
    part(
        "bump_rear",
        (0.0, -2.2, -0.22),
        "trim_color2",
        (-0.95, -0.12, -0.14),
        (0.95, 0.0, 0.08),
    )

    # Places without geometry.
    for name, origin in (
        ("ped_frontseat", (0.4, -0.15, -0.05)),
        ("headlights", (0.62, 2.22, -0.04)),
        ("taillights", (0.62, -2.22, -0.04)),
        ("exhaust", (0.45, -2.3, -0.3)),
        ("engine", (0.0, 1.5, 0.0)),
        ("petrolcap", (0.92, -1.5, 0.05)),
    ):
        _ = frame(name, origin)
    g.write(RESOURCE / "models" / "roadster.glb")
    save(RESOURCE / "models" / "roadster_stripes.png", racing_stripes())


# ---- courier: a ped model on the game's ped bones --------------------------------------------------------------------

# The rest pose of the game's ped skeleton, glTF axes, meters: bone, parent, translation and rotation on the parent.
# Every skin of the game is rigged on these 32 bones, each turning in its own axes; a ped model keeps those axes.
BONES: list[tuple[str, str | None, Vec3, Quat]] = [
    ("Root", None, (0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0)),
    (
        "Pelvis",
        "Root",
        (-0.020704, 0.0, 0.003663),
        (0.499999, 0.499999, -0.500001, -0.500001),
    ),
    (
        "Spine",
        "Pelvis",
        (-0.005777, 0.004794, 0.050409),
        (2e-06, -0.000398, -1e-06, -1.0),
    ),
    ("Spine1", "Spine", (0.282019, 0.0, 0.000216), (0.0, 0.0, 0.0, -1.0)),
    ("Neck", "Spine1", (0.271827, 0.0, 0.000111), (0.0, -0.143385, 0.0, -0.989667)),
    ("Head", "Neck", (0.145953, 0.0, 0.0), (0.0, 0.120206, 0.0, -0.992749)),
    (
        "Jaw",
        "Head",
        (0.012406, -0.000416, -0.017401),
        (-1e-06, -0.823015, -1e-06, -0.56802),
    ),
    (
        "L_Brow",
        "Head",
        (0.084491, 0.023799, 0.015902),
        (-0.039351, -0.649359, -0.067879, -0.756424),
    ),
    (
        "R_Brow",
        "Head",
        (0.08398, -0.020129, 0.016174),
        (0.039765, -0.650167, 0.046321, -0.757334),
    ),
    (
        "Bip01_L_Clavicle",
        "Neck",
        (-5e-06, 0.031831, -9.9e-05),
        (-0.648785, -0.747216, -0.100913, -0.102772),
    ),
    (
        "L_UpperArm",
        "Bip01_L_Clavicle",
        (0.166804, 0.0, 0.0),
        (-0.006973, 0.003594, 0.51356, -0.858018),
    ),
    ("L_ForeArm", "L_UpperArm", (0.295047, 0.0, 0.0), (0.0, 0.007224, 0.0, -0.999974)),
    (
        "L_Hand",
        "L_ForeArm",
        (0.281116, 0.0, 0.0),
        (0.705223, -0.00186, -0.056697, -0.706713),
    ),
    (
        "L_Finger",
        "L_Hand",
        (0.088375, 0.0, 0.0),
        (0.000392, -0.181382, 7.2e-05, -0.983413),
    ),
    ("L_Finger01", "L_Finger", (0.062156, 0.0, 0.0), (0.0, -0.334521, 0.0, -0.942388)),
    (
        "Bip01_R_Clavicle",
        "Neck",
        (-5e-06, -0.031831, -9.9e-05),
        (0.648785, -0.747216, 0.100911, -0.102774),
    ),
    (
        "R_UpperArm",
        "Bip01_R_Clavicle",
        (0.166804, 0.0, 0.0),
        (0.006906, 0.003608, -0.506802, -0.862028),
    ),
    ("R_ForeArm", "R_UpperArm", (0.295047, 0.0, 0.0), (0.0, 0.007224, 0.0, -0.999974)),
    (
        "R_Hand",
        "R_ForeArm",
        (0.281116, 0.0, 0.0),
        (-0.705223, -0.00186, 0.056697, -0.706713),
    ),
    (
        "R_Finger",
        "R_Hand",
        (0.088375, 0.0, 0.0),
        (-0.000392, -0.181382, -7.2e-05, -0.983413),
    ),
    ("R_Finger01", "R_Finger", (0.062156, 0.0, 0.0), (0.0, -0.334521, 0.0, -0.942388)),
    (
        "L_breast",
        "Spine1",
        (0.136977, 0.101049, 0.068462),
        (-0.110689, -0.645422, 0.073193, -0.752211),
    ),
    (
        "R_breast",
        "Spine1",
        (0.139443, -0.099586, 0.068463),
        (0.051091, -0.670448, -0.022332, -0.739858),
    ),
    (
        "Belly",
        "Spine",
        (0.17396, -0.000416, 0.069963),
        (-1e-06, -0.695434, -1e-06, -0.71859),
    ),
    (
        "L_Thigh",
        "Pelvis",
        (0.0, 0.120501, 0.0),
        (0.052447, -4.5e-05, 0.997996, 0.035412),
    ),
    ("L_Calf", "L_Thigh", (0.46525, 0.0, 0.0), (0.0, 0.005859, 0.0, -0.999983)),
    (
        "L_Foot",
        "L_Calf",
        (0.411655, 0.0, 0.0),
        (-0.000253, -0.058294, -0.035411, -0.997671),
    ),
    (
        "L_Toe0",
        "L_Foot",
        (0.129687, 0.0, -0.149308),
        (1e-06, -0.707106, -1e-06, -0.707107),
    ),
    (
        "R_Thigh",
        "Pelvis",
        (0.0, -0.120501, 0.0),
        (0.050715, -1.5e-05, 0.998085, -0.035421),
    ),
    ("R_Calf", "R_Thigh", (0.46525, 0.0, 0.0), (0.0, 0.005859, 0.0, -0.999983)),
    (
        "R_Foot",
        "R_Calf",
        (0.411655, 0.0, 0.0),
        (0.000192, -0.056563, 0.03542, -0.997771),
    ),
    ("R_Toe0", "R_Foot", (0.129687, 0.0, -0.149308), (0.0, -0.707106, 0.0, -0.707107)),
]


def unit(q: Quat) -> Quat:
    length = math.sqrt(sum(c * c for c in q))
    return (q[0] / length, q[1] / length, q[2] / length, q[3] / length)


def bone_globals() -> dict[str, tuple[Quat, Vec3]]:
    """Each bone's rotation and position in the model's space at rest."""
    out: dict[str, tuple[Quat, Vec3]] = {}
    for name, parent, t, r in BONES:
        if parent is None:
            out[name] = (unit(r), t)
        else:
            pq, pt = out[parent]
            out[name] = (unit(quat_mul(pq, unit(r))), add(pt, quat_rotate(pq, t)))
    return out


def inverse_bind(q: Quat, t: Vec3) -> list[float]:
    """The column-major inverse of the rigid transform (q, t)."""
    inv = (-q[0], -q[1], -q[2], q[3])
    cols = [
        quat_rotate(inv, axis)
        for axis in ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))
    ]
    move = scale(quat_rotate(inv, t), -1.0)
    return [*cols[0], 0.0, *cols[1], 0.0, *cols[2], 0.0, *move, 1.0]


def build_courier() -> None:
    names = [b[0] for b in BONES]
    glob = bone_globals()
    lateral = normalize(sub(glob["L_Thigh"][1], glob["R_Thigh"][1]))
    prims: dict[str, Primitive] = {}

    def segment(
        material: str,
        bone: str,
        end: Vec3,
        half_wide: float,
        half_deep: float,
        far_bone: str | None = None,
        widen: float = 1.0,
        start: Vec3 | None = None,
    ) -> None:
        """A box from `start` (the bone's own place by default) to `end`; its near end follows `bone`, its far end half
        `bone` and half `far_bone`."""
        start = start or glob[bone][1]
        a = normalize(sub(end, start))
        side = sub(lateral, scale(a, dot(lateral, a)))
        u = (
            normalize(side)
            if dot(side, side) > 1e-4
            else normalize(cross(a, (0.0, 0.0, 1.0)))
        )
        v = cross(a, u)
        near = (names.index(bone), 0, 0, 0), (1.0, 0.0, 0.0, 0.0)
        far = (
            near
            if far_bone is None
            else (
                (names.index(bone), names.index(far_bone), 0, 0),
                (0.5, 0.5, 0.0, 0.0),
            )
        )
        ring = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]

        def corner(at_end: bool, s: Vec2) -> Vec3:
            k = widen if at_end else 1.0
            return add(
                add(end if at_end else start, scale(u, s[0] * half_wide * k)),
                scale(v, s[1] * half_deep * k),
            )

        prim = target.setdefault(material, Primitive())

        def quad(points: list[tuple[Vec3, Vec2, bool]], n: Vec3) -> None:
            base = len(prim.positions)
            for p, uv, at_end in points:
                prim.positions.append(p)
                prim.normals.append(n)
                prim.uvs.append(uv)
                joints, weights = far if at_end else near
                prim.joints.append(joints)
                prim.weights.append(weights)
            e = cross(sub(points[1][0], points[0][0]), sub(points[2][0], points[0][0]))
            if dot(e, n) >= 0:
                prim.indices += [base, base + 1, base + 2, base, base + 2, base + 3]
            else:
                prim.indices += [base, base + 2, base + 1, base, base + 3, base + 2]

        for k in range(4):
            s0, s1 = ring[k], ring[(k + 1) % 4]
            n = normalize(add(scale(u, s0[0] + s1[0]), scale(v, s0[1] + s1[1])))
            quad(
                [
                    (corner(False, s0), (0.0, 0.0), False),
                    (corner(False, s1), (1.0, 0.0), False),
                    (corner(True, s1), (1.0, 1.0), True),
                    (corner(True, s0), (0.0, 1.0), True),
                ],
                n,
            )
        for at_end, sign in ((False, -1.0), (True, 1.0)):
            quad(
                [
                    (corner(at_end, s), (s[0] * 0.5 + 0.5, s[1] * 0.5 + 0.5), at_end)
                    for s in ring
                ],
                scale(a, sign),
            )

    def along(bone: str, meters: float) -> Vec3:
        q, t = glob[bone]
        return add(t, quat_rotate(q, (meters, 0.0, 0.0)))

    def at(bone: str) -> Vec3:
        return glob[bone][1]

    up = normalize(sub(at("Spine1"), at("Spine")))
    hips = sub(at("Pelvis"), scale(up, 0.12))
    target = prims
    segment(
        "trousers", "Pelvis", add(at("Spine"), scale(up, 0.08)), 0.17, 0.11, start=hips
    )
    segment("jacket", "Spine", at("Spine1"), 0.17, 0.11, "Spine1")
    segment("jacket", "Spine1", at("Neck"), 0.19, 0.12, "Neck", widen=1.15)
    segment("skin", "Neck", at("Head"), 0.05, 0.05, "Head")
    segment("skin", "Head", along("Head", 0.24), 0.09, 0.1)
    # A cap over the top of the head, above the face.
    cap_start = along("Head", 0.17)
    segment("jacket", "Head", along("Head", 0.27), 0.1, 0.11, start=cap_start)
    for s in ("L", "R"):
        segment(
            "jacket", f"{s}_UpperArm", at(f"{s}_ForeArm"), 0.06, 0.06, f"{s}_ForeArm"
        )
        segment("jacket", f"{s}_ForeArm", at(f"{s}_Hand"), 0.05, 0.05, f"{s}_Hand")
        segment("skin", f"{s}_Hand", at(f"{s}_Finger"), 0.04, 0.02, f"{s}_Finger")
        segment("skin", f"{s}_Finger", along(f"{s}_Finger", 0.07), 0.035, 0.015)
        segment("trousers", f"{s}_Thigh", at(f"{s}_Calf"), 0.08, 0.08, f"{s}_Calf")
        segment("trousers", f"{s}_Calf", at(f"{s}_Foot"), 0.065, 0.065, f"{s}_Foot")
        segment("shoes", f"{s}_Foot", at(f"{s}_Toe0"), 0.055, 0.05, f"{s}_Toe0")
        segment("shoes", f"{s}_Toe0", along(f"{s}_Toe0", 0.08), 0.05, 0.035)

    # Levels of detail on the same bones and in the same materials. lod1 leaves out the fingers, the toes and the cap.
    lod1: dict[str, Primitive] = {}
    target = lod1
    segment(
        "trousers", "Pelvis", add(at("Spine"), scale(up, 0.08)), 0.17, 0.11, start=hips
    )
    segment("jacket", "Spine", at("Spine1"), 0.17, 0.11, "Spine1")
    segment("jacket", "Spine1", at("Neck"), 0.19, 0.12, "Neck", widen=1.15)
    segment("skin", "Neck", at("Head"), 0.05, 0.05, "Head")
    segment("skin", "Head", along("Head", 0.24), 0.09, 0.1)
    for s in ("L", "R"):
        segment(
            "jacket", f"{s}_UpperArm", at(f"{s}_ForeArm"), 0.06, 0.06, f"{s}_ForeArm"
        )
        segment("jacket", f"{s}_ForeArm", at(f"{s}_Hand"), 0.05, 0.05, f"{s}_Hand")
        segment("skin", f"{s}_Hand", at(f"{s}_Finger"), 0.04, 0.02, f"{s}_Finger")
        segment("trousers", f"{s}_Thigh", at(f"{s}_Calf"), 0.08, 0.08, f"{s}_Calf")
        segment("trousers", f"{s}_Calf", at(f"{s}_Foot"), 0.065, 0.065, f"{s}_Foot")
        segment("shoes", f"{s}_Foot", at(f"{s}_Toe0"), 0.055, 0.05, f"{s}_Toe0")
    # lod2 is eleven boxes: the hips, the torso up to the neck, the head, and each limb in two, bending where it bends.
    lod2: dict[str, Primitive] = {}
    target = lod2
    segment(
        "trousers", "Pelvis", add(at("Spine"), scale(up, 0.08)), 0.17, 0.11, start=hips
    )
    segment("jacket", "Spine", at("Neck"), 0.18, 0.115, "Neck")
    segment("skin", "Head", along("Head", 0.24), 0.09, 0.1, start=at("Neck"))
    for s in ("L", "R"):
        segment(
            "jacket", f"{s}_UpperArm", at(f"{s}_ForeArm"), 0.06, 0.06, f"{s}_ForeArm"
        )
        segment("jacket", f"{s}_ForeArm", at(f"{s}_Finger"), 0.05, 0.05, f"{s}_Hand")
        segment("trousers", f"{s}_Thigh", at(f"{s}_Calf"), 0.08, 0.08, f"{s}_Calf")
        segment("trousers", f"{s}_Calf", at(f"{s}_Toe0"), 0.065, 0.065, f"{s}_Foot")

    materials = {
        "jacket": Material("jacket", image=jacket((235, 110, 20, 255))),
        "trousers": Material("trousers", color=(0.08, 0.1, 0.18, 1.0)),
        "shoes": Material("shoes", color=(0.05, 0.05, 0.05, 1.0)),
        "skin": Material("skin", color=(0.55, 0.36, 0.24, 1.0), roughness=0.6),
    }
    g = Gltf()
    meshes: list[int] = []
    for parts in (prims, lod1, lod2):
        mesh = Mesh()
        mesh.parts = parts
        meshes.append(g.mesh(mesh, materials))
    joints: list[int] = []
    for name, parent, t, r in BONES:
        joint = g.node(name, translation=t, rotation=unit(r), root=parent is None)
        if parent is not None:
            g.attach(joints[names.index(parent)], joint)
        joints.append(joint)
    # The micro uzi sits in the right hand where this node puts it: a node named `<weapon model>_socket` right under
    # R_Hand, in the bone's axes. Here it is where the player character holds the gun, its barrel tipped 7 degrees.
    socket = g.node(
        "micro_uzi_socket",
        translation=(0.018, 0.023, -0.011),
        rotation=quat_axis_angle((0.0, 0.0, 1.0), -7.333),
    )
    g.attach(joints[names.index("R_Hand")], socket)
    ibm = [c for name in names for c in inverse_bind(*glob[name])]
    g.extra["skins"] = [
        {
            "joints": joints,
            "inverseBindMatrices": g.accessor(ibm, FLOAT, "MAT4", len(names)),
        }
    ]
    # A level of detail is a mesh named lod1 .. lod3 on the same skin.
    for name, mesh in zip(("courier", "lod1", "lod2"), meshes, strict=True):
        _ = g.node(name, mesh, root=True, skin=0)
    g.write(RESOURCE / "models" / "courier.glb")


# ---- target: surfaces of a glb collision -----------------------------------------------------------------------------


def build_target() -> None:
    """A wooden wall behind a narrower chain-link fence. The drawn triangles collide, and resource.toml gives their
    materials the game's surfaces: bullets pass the fence and throw wood chips from the wall."""
    mesh = Mesh()
    mesh.box("planks", (-3.5, 1.0, 0.0), (3.5, 1.25, 2.5), planar_uv(1.0))
    mesh.box("chain_link", (-1.2, -1.03, 0.0), (1.2, -0.97, 2.2), planar_uv(1.0))
    for x in (-1.3, 1.2):
        mesh.box("post", (x, -1.05, 0.0), (x + 0.1, -0.95, 2.3))
    materials = {
        "planks": Material("planks", image=planks()),
        "chain_link": Material(
            "chain_link",
            image=chain_link(),
            metallic=0.8,
            roughness=0.4,
            alpha_mode="MASK",
        ),
        "post": Material(
            "post", color=(0.3, 0.32, 0.35, 1.0), metallic=0.8, roughness=0.5
        ),
    }
    g = Gltf()
    _ = g.node("target", g.mesh(mesh, materials), root=True)
    g.write(RESOURCE / "models" / "target.glb")


def main() -> None:
    build_ramp()
    build_windmill()
    build_lantern()
    build_globe()
    build_drum()
    build_roadster()
    build_courier()
    build_target()
    save(RESOURCE / "textures" / "hydrant.png", hydrant_paint())
    save(RESOURCE / "textures" / "parcels.png", parcel_paint())
    save(RESOURCE / "images" / "red_jacket.png", jacket((200, 25, 25, 255)))
    save(RESOURCE / "images" / "sticker.png", sticker())
    save(RESOURCE / "images" / "advert_stickers.png", advert_stickers())


if __name__ == "__main__":
    main()
