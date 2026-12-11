"""Writes the DFF, TXD and COL files the tests of `import-model` read, as the tools of SA Classic mods write them.

Four models: `crate` (an object with a damaged look and a COL1 collision in a COL file of two models), `roadster`
(a car whose collision is inside its DFF), `skiff` (a boat without a `chassis` frame) and `courier` (a skin on the
game's 32 ped bones). Every texture is made of
solid 4 x 4 blocks of colors that 16-bit color holds exactly, so the decoded pixels are known. Run it with Python 3.10
or later; it needs nothing else:

    python build_fixtures.py
"""

from __future__ import annotations

import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
# RenderWare 3.6.0.3, as the game's own files.
STAMP = 0x1803FFFF

Vec3 = tuple[float, float, float]
Mat3 = tuple[Vec3, Vec3, Vec3]  # columns: right, up, at
Color = tuple[int, int, int, int]
IDENTITY3: Mat3 = ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))


# ---- RenderWare stream ----------------------------------------------------------------------------------------------


def chunk(cid: int, body: bytes) -> bytes:
    return struct.pack("<III", cid, len(body), STAMP) + body


def rw_struct(body: bytes) -> bytes:
    return chunk(0x01, body)


def rw_string(text: str) -> bytes:
    raw = text.encode() + b"\0"
    raw += b"\0" * (-len(raw) % 4)
    return chunk(0x02, raw)


def extension(*children: bytes) -> bytes:
    return chunk(0x03, b"".join(children))


class Frame:
    def __init__(
        self,
        name: str,
        parent: int,
        pos: Vec3 = (0.0, 0.0, 0.0),
        rot: Mat3 = IDENTITY3,
        bone: int | None = None,
        hierarchy: list[int] | None = None,
    ) -> None:
        self.name: str = name
        self.parent: int = parent
        self.pos: Vec3 = pos
        self.rot: Mat3 = rot
        self.bone: int | None = bone
        self.hierarchy: list[int] | None = hierarchy


def frame_list(frames: list[Frame]) -> bytes:
    body = struct.pack("<i", len(frames))
    for f in frames:
        body += struct.pack("<9f", *f.rot[0], *f.rot[1], *f.rot[2])
        body += struct.pack("<3fiI", *f.pos, f.parent, 0)
    exts = b""
    for f in frames:
        parts = chunk(0x253F2FE, f.name.encode())
        if f.bone is not None:
            nodes = f.hierarchy or []
            hanim = struct.pack("<iii", 0x100, f.bone, len(nodes))
            if nodes:
                hanim += struct.pack("<ii", 0, 36)
                for index, node in enumerate(nodes):
                    hanim += struct.pack("<iii", node, index, 0)
            parts += chunk(0x11E, hanim)
        exts += extension(parts)
    return chunk(0x0E, rw_struct(body) + exts)


class Material:
    def __init__(
        self, color: Color, texture: str | None = None, effects: bool = False
    ) -> None:
        self.color: Color = color
        self.texture: str | None = texture
        self.effects: bool = effects


def material(m: Material) -> bytes:
    body = struct.pack("<I4BIi3f", 0, *m.color, 0, 1 if m.texture else 0, 1.0, 1.0, 1.0)
    texture = b""
    if m.texture:
        texture = chunk(
            0x06,
            rw_struct(struct.pack("<I", 0x1106))
            + rw_string(m.texture)
            + rw_string("")
            + extension(),
        )
    ext = (
        extension(chunk(0x120, struct.pack("<II", 2, 0))) if m.effects else extension()
    )
    return chunk(0x07, rw_struct(body) + texture + ext)


class Skin:
    def __init__(
        self,
        bones: list[tuple[int, int, int, int]],
        weights: list[tuple[float, float, float, float]],
        inverse: list[list[float]],
    ) -> None:
        self.bones: list[tuple[int, int, int, int]] = bones
        self.weights: list[tuple[float, float, float, float]] = weights
        self.inverse: list[list[float]] = inverse


class Mesh:
    """Triangles in model space, counter-clockwise seen from the front, each with a material."""

    def __init__(self) -> None:
        self.positions: list[Vec3] = []
        self.normals: list[Vec3] = []
        self.uvs: list[tuple[float, float]] = []
        self.triangles: list[tuple[int, int, int, int]] = []
        self.bones: list[tuple[int, int, int, int]] = []
        self.weights: list[tuple[float, float, float, float]] = []

    def quad(
        self,
        corners: list[Vec3],
        mat: int,
        normal: Vec3,
        skin: list[tuple[tuple[int, int, int, int], tuple[float, float, float, float]]]
        | None = None,
    ) -> None:
        base = len(self.positions)
        for k, (p, uv) in enumerate(
            zip(corners, [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)])
        ):
            self.positions.append(p)
            self.normals.append(normal)
            self.uvs.append(uv)
            if skin is not None:
                self.bones.append(skin[k][0])
                self.weights.append(skin[k][1])
        e1 = [corners[1][i] - corners[0][i] for i in range(3)]
        e2 = [corners[2][i] - corners[0][i] for i in range(3)]
        face = (
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        )
        if sum(face[i] * normal[i] for i in range(3)) >= 0:
            self.triangles += [
                (base, base + 1, base + 2, mat),
                (base, base + 2, base + 3, mat),
            ]
        else:
            self.triangles += [
                (base, base + 2, base + 1, mat),
                (base, base + 3, base + 2, mat),
            ]

    def box(self, lo: Vec3, hi: Vec3, mat: int, top: int | None = None) -> None:
        x0, y0, z0 = lo
        x1, y1, z1 = hi
        self.quad(
            [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)],
            mat,
            (0.0, -1.0, 0.0),
        )
        self.quad(
            [(x1, y1, z0), (x0, y1, z0), (x0, y1, z1), (x1, y1, z1)],
            mat,
            (0.0, 1.0, 0.0),
        )
        self.quad(
            [(x0, y1, z0), (x0, y0, z0), (x0, y0, z1), (x0, y1, z1)],
            mat,
            (-1.0, 0.0, 0.0),
        )
        self.quad(
            [(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)],
            mat,
            (1.0, 0.0, 0.0),
        )
        self.quad(
            [(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)],
            mat if top is None else top,
            (0.0, 0.0, 1.0),
        )
        self.quad(
            [(x0, y1, z0), (x1, y1, z0), (x1, y0, z0), (x0, y0, z0)],
            mat,
            (0.0, 0.0, -1.0),
        )


def geometry(
    mesh: Mesh, materials: list[Material], prelit: bool = True, skin: Skin | None = None
) -> bytes:
    n = len(mesh.positions)
    # positions, textured, normals, modulate material color; prelit when asked; one set of texture coordinates.
    flags = 0x02 | 0x04 | 0x10 | 0x40 | (0x08 if prelit else 0)
    body = struct.pack("<Iiii", flags | (1 << 16), len(mesh.triangles), n, 1)
    if prelit:
        body += b"".join(struct.pack("<4B", 90, 90, 90, 255) for _ in range(n))
    body += b"".join(struct.pack("<2f", *uv) for uv in mesh.uvs)
    # RenderWare writes a triangle as two words: (v0 << 16 | v1) and (v2 << 16 | material).
    for a, b, c, m in mesh.triangles:
        body += struct.pack("<II", (a << 16) | b, (c << 16) | m)
    body += struct.pack("<4f", 0.0, 0.0, 0.0, 5.0) + struct.pack("<ii", 1, 1)
    body += b"".join(struct.pack("<3f", *p) for p in mesh.positions)
    body += b"".join(struct.pack("<3f", *p) for p in mesh.normals)
    mat_list = rw_struct(
        struct.pack("<i", len(materials))
        + struct.pack(f"<{len(materials)}i", *([-1] * len(materials)))
    )
    mat_list += b"".join(material(m) for m in materials)
    # The bin mesh: the same triangles split by material, as a triangle list.
    by_material: dict[int, list[int]] = {}
    for a, b, c, m in mesh.triangles:
        by_material.setdefault(m, []).extend([a, b, c])
    bin_mesh = struct.pack(
        "<III", 0, len(by_material), sum(len(v) for v in by_material.values())
    )
    for m, indices in by_material.items():
        bin_mesh += struct.pack("<II", len(indices), m) + struct.pack(
            f"<{len(indices)}I", *indices
        )
    exts = chunk(0x50E, bin_mesh)
    if skin is not None:
        count = len(skin.inverse)
        data = struct.pack("<4B", count, count, 2, 0) + bytes(range(count))
        data += b"".join(struct.pack("<4B", *b) for b in skin.bones)
        data += b"".join(struct.pack("<4f", *w) for w in skin.weights)
        for m in skin.inverse:
            data += struct.pack("<16f", *m)
        # Splitting data: bone limit, meshes and runs, none.
        data += struct.pack("<3i", 0, 0, 0)
        exts += chunk(0x116, data)
    return chunk(0x0F, rw_struct(body) + chunk(0x08, mat_list) + extension(exts))


def clump(
    frames: list[Frame],
    geometries: list[bytes],
    atomics: list[tuple[int, int]],
    collision: bytes | None = None,
) -> bytes:
    body = rw_struct(struct.pack("<iii", len(atomics), 0, 0)) + frame_list(frames)
    body += chunk(
        0x1A, rw_struct(struct.pack("<i", len(geometries))) + b"".join(geometries)
    )
    for f, g in atomics:
        body += chunk(0x14, rw_struct(struct.pack("<iiii", f, g, 5, 0)) + extension())
    body += extension(chunk(0x253F2FA, collision)) if collision else extension()
    return chunk(0x10, body)


# ---- Textures -------------------------------------------------------------------------------------------------------


def rgb565(c: Color) -> int:
    return ((c[0] >> 3) << 11) | ((c[1] >> 2) << 5) | (c[2] >> 3)


def blocks(w: int, h: int, color_at: BlockColor) -> list[list[Color]]:
    """The color of each 4 x 4 block, rows of blocks from the top."""
    return [[color_at(bx, by) for bx in range(w // 4)] for by in range(h // 4)]


class BlockColor:
    def __init__(self, a: Color, b: Color, cell: int) -> None:
        self.a: Color = a
        self.b: Color = b
        self.cell: int = cell

    def __call__(self, bx: int, by: int) -> Color:
        return self.a if (bx // self.cell + by // self.cell) % 2 == 0 else self.b


def dxt(grid: list[list[Color]], with_alpha: bool) -> bytes:
    out = b""
    for row in grid:
        for c in row:
            if with_alpha:
                out += struct.pack("<BB6s", c[3], c[3], b"\0" * 6)
            # Both end colors the same and every index 0: the block is that color.
            out += struct.pack("<HHI", rgb565(c), rgb565(c), 0)
    return out


def pixels(grid: list[list[Color]]) -> list[Color]:
    out: list[Color] = []
    for row in grid:
        for _ in range(4):
            for c in row:
                out += [c] * 4
    return out


def texture_native(
    name: str,
    w: int,
    h: int,
    platform: int,
    raster: int,
    format_or_alpha: int,
    flags: int,
    data: bytes,
    palette: bytes = b"",
) -> bytes:
    body = struct.pack("<II", platform, 0x1106)
    body += name.encode().ljust(32, b"\0") + b"".ljust(32, b"\0")
    body += struct.pack(
        "<IIHHBBBB",
        raster,
        format_or_alpha,
        w,
        h,
        16 if raster & 0x0F00 in (0x100, 0x200) else 32,
        1,
        4,
        flags,
    )
    body += palette + struct.pack("<I", len(data)) + data
    return chunk(0x15, rw_struct(body) + extension())


def dxt1_d3d9(name: str, w: int, h: int, grid: list[list[Color]]) -> bytes:
    return texture_native(
        name, w, h, 9, 0x0200, int.from_bytes(b"DXT1", "little"), 8, dxt(grid, False)
    )


def dxt5_d3d9(name: str, w: int, h: int, grid: list[list[Color]]) -> bytes:
    return texture_native(
        name, w, h, 9, 0x0500, int.from_bytes(b"DXT5", "little"), 8 | 1, dxt(grid, True)
    )


def bgra8888_d3d8(name: str, w: int, h: int, grid: list[list[Color]]) -> bytes:
    data = b"".join(struct.pack("<4B", c[2], c[1], c[0], c[3]) for c in pixels(grid))
    return texture_native(name, w, h, 8, 0x0500, 1, 0, data)


def rgb565_d3d8(name: str, w: int, h: int, grid: list[list[Color]]) -> bytes:
    data = b"".join(struct.pack("<H", rgb565(c)) for c in pixels(grid))
    return texture_native(name, w, h, 8, 0x0200, 0, 0, data)


def pal8_d3d8(name: str, w: int, h: int, grid: list[list[Color]]) -> bytes:
    colors: list[Color] = []
    for row in grid:
        for c in row:
            if c not in colors:
                colors.append(c)
    palette = b"".join(struct.pack("<4B", *c) for c in colors) + b"\0" * (
        4 * (256 - len(colors))
    )
    data = bytes(colors.index(c) for c in pixels(grid))
    return texture_native(name, w, h, 8, 0x2000 | 0x0500, 0, 0, data, palette)


def txd(*natives: bytes) -> bytes:
    return chunk(
        0x16,
        rw_struct(struct.pack("<HH", len(natives), 2))
        + b"".join(natives)
        + extension(),
    )


# Colors 16-bit color holds exactly.
LIGHT_WOOD: Color = (206, 150, 90, 255)
DARK_WOOD: Color = (132, 89, 49, 255)
GRATE: Color = (66, 65, 66, 255)
CLEAR: Color = (0, 0, 0, 0)
PAINT: Color = (255, 255, 255, 255)
STRIPE: Color = (132, 130, 132, 255)
TIRE: Color = (33, 32, 33, 255)
JACKET: Color = (255, 109, 16, 255)
JACKET_SEAM: Color = (189, 32, 16, 255)


# ---- Collision ------------------------------------------------------------------------------------------------------


Surface = tuple[int, int, int, int]
WOOD: Surface = (9, 0, 0, 255)
CAR: Surface = (63, 0, 0, 255)


def col1(
    name: str,
    spheres: list[tuple[Vec3, float]],
    boxes: list[tuple[Vec3, Vec3]],
    vertices: list[Vec3],
    faces: list[tuple[int, int, int]],
) -> bytes:
    body = name.encode().ljust(22, b"\0") + struct.pack("<H", 0)
    body += struct.pack("<4f", 2.0, 0.0, 0.0, 0.5) + struct.pack(
        "<6f", -1.0, -1.0, 0.0, 1.0, 1.0, 1.0
    )
    body += struct.pack("<I", len(spheres))
    for center, radius in spheres:
        body += struct.pack("<4f4B", radius, *center, *WOOD)
    body += struct.pack("<I", 0)
    body += struct.pack("<I", len(boxes))
    for lo, hi in boxes:
        body += struct.pack("<6f4B", *lo, *hi, *WOOD)
    body += struct.pack("<I", len(vertices)) + b"".join(
        struct.pack("<3f", *v) for v in vertices
    )
    body += struct.pack("<I", len(faces))
    for a, b, c in faces:
        body += struct.pack("<3I4B", a, b, c, *WOOD)
    return b"COLL" + struct.pack("<I", len(body)) + body


def col23(
    tag: bytes,
    name: str,
    spheres: list[tuple[Vec3, float]],
    boxes: list[tuple[Vec3, Vec3]],
    surface: Surface,
    lines: int = 0,
) -> bytes:
    """A COL2 or COL3 model of spheres and boxes; `lines` suspension lines of zeros."""
    header = 120 if tag == b"COL3" else 108
    sections = b""
    at_spheres = header
    for center, radius in spheres:
        sections += struct.pack("<4f4B", *center, radius, *surface)
    at_boxes = header + len(sections)
    for lo, hi in boxes:
        sections += struct.pack("<6f4B", *lo, *hi, *surface)
    at_lines = header + len(sections)
    sections += b"\0" * (32 * lines)
    body = name.encode().ljust(22, b"\0") + struct.pack("<H", 0)
    body += struct.pack("<10f", -2.0, -3.0, -1.0, 2.0, 3.0, 2.0, 0.0, 0.0, 0.5, 3.5)
    body += struct.pack("<HHHBBI", len(spheres), len(boxes), 0, lines, 0, 2)
    # Offsets count from the model's fifth byte.
    body += struct.pack(
        "<6I", at_spheres - 4, at_boxes - 4, at_lines - 4 if lines else 0, 0, 0, 0
    )
    if tag == b"COL3":
        body += struct.pack("<3I", 0, 0, 0)
    body += sections
    return tag + struct.pack("<I", len(body)) + body


# ---- crate: an object with a damaged look -------------------------------------------------------------------------


def build_crate() -> None:
    whole = Mesh()
    whole.box((-0.5, -0.5, 0.0), (0.5, 0.5, 1.0), 0, top=1)
    broken = Mesh()
    broken.box((-0.5, -0.5, 0.0), (0.5, 0.5, 0.3), 0)
    materials = [
        Material((255, 255, 255, 255), "crate_wood"),
        Material((255, 255, 255, 255), "crate_grate", effects=True),
    ]
    damaged = [Material((200, 180, 160, 255), "crate_broken")]
    # The game draws an object's atomic without its frame's place: the frame stands 5 m up, the crate on the ground.
    frames = [Frame("crate", -1, (0.0, 0.0, 5.0)), Frame("crate_dam", -1)]
    dff = clump(
        frames,
        [geometry(whole, materials), geometry(broken, damaged)],
        [(0, 0), (1, 1)],
    )
    _ = (HERE / "crate.dff").write_bytes(dff)
    _ = (HERE / "crate.txd").write_bytes(
        txd(
            dxt1_d3d9(
                "crate_wood",
                32,
                32,
                blocks(32, 32, BlockColor(LIGHT_WOOD, DARK_WOOD, 1)),
            ),
            bgra8888_d3d8(
                "crate_grate", 16, 16, blocks(16, 16, BlockColor(GRATE, CLEAR, 1))
            ),
            pal8_d3d8(
                "crate_broken",
                16,
                16,
                blocks(16, 16, BlockColor(DARK_WOOD, LIGHT_WOOD, 2)),
            ),
        )
    )
    other = col23(b"COL2", "other", [((0.0, 0.0, 0.0), 1.0)], [], WOOD)
    crate = col1(
        "crate",
        [((0.0, 0.0, 1.2), 0.2)],
        [((-0.5, -0.5, 0.0), (0.5, 0.5, 1.0))],
        [(-0.5, -0.5, 1.0), (0.5, -0.5, 1.0), (0.5, 0.5, 1.0), (-0.5, 0.5, 1.0)],
        [(0, 1, 2), (0, 2, 3)],
    )
    _ = (HERE / "crate.col").write_bytes(other + crate)


# ---- roadster: a car ------------------------------------------------------------------------------------------------


def build_roadster() -> None:
    body_materials = [
        Material((60, 255, 0, 255), "roadster_body"),  # the first paint color
        Material((255, 0, 175, 255)),  # the second paint color
        Material((255, 255, 255, 128), "vehiclegeneric256"),  # glass
        Material((255, 175, 0, 255), "vehiclelights128"),
        Material((0, 255, 200, 255), "vehiclelights128"),
        Material((185, 255, 0, 255), "vehiclelights128"),
        Material((255, 60, 0, 255), "vehiclelights128"),
        Material((0, 255, 255, 255)),  # the third paint color
        Material(
            (255, 255, 255, 255), "carplate"
        ),  # where the game draws the plate's text
        Material((255, 255, 255, 255), "carpback"),  # the plate's back
        Material((255, 255, 255, 242), "vehiclescratch64"),  # scratches over the body
        # Cracked glass, opaque as the game's own.
        Material((255, 255, 255, 255), "vehicleshatter128"),
    ]
    body = Mesh()
    body.box((-0.9, -2.2, -0.35), (0.9, 2.2, 0.2), 0)
    body.box((-0.8, -1.0, 0.2), (0.8, 0.85, 0.7), 2)
    body.box((-0.95, -2.25, -0.3), (0.95, -2.2, 0.0), 1)
    body.box((-0.95, 2.2, -0.3), (0.95, 2.25, 0.0), 7)
    for k, (x, y) in enumerate(
        [(-0.62, 2.25), (0.62, 2.25), (-0.62, -2.25), (0.62, -2.25)]
    ):
        body.box((x - 0.2, y - 0.03, -0.12), (x + 0.2, y + 0.03, 0.04), 3 + k)
    # The rear plate on its back, upright and facing back; at the front only a plate's back, leaning back.
    body.quad(
        [
            (-0.17, -2.26, -0.24),
            (0.17, -2.26, -0.24),
            (0.17, -2.26, -0.07),
            (-0.17, -2.26, -0.07),
        ],
        9,
        (0.0, -1.0, 0.0),
    )
    body.quad(
        [
            (-0.15, -2.265, -0.19),
            (0.15, -2.265, -0.19),
            (0.15, -2.265, -0.115),
            (-0.15, -2.265, -0.115),
        ],
        8,
        (0.0, -1.0, 0.0),
    )
    body.quad(
        [
            (0.17, 2.27, -0.24),
            (-0.17, 2.27, -0.24),
            (-0.17, 2.25, -0.07),
            (0.17, 2.25, -0.07),
        ],
        9,
        (0.0, 0.993, 0.117),
    )
    body.quad(
        [
            (0.901, -1.0, -0.2),
            (0.901, 1.0, -0.2),
            (0.901, 1.0, 0.1),
            (0.901, -1.0, 0.1),
        ],
        10,
        (1.0, 0.0, 0.0),
    )
    body.quad(
        [
            (-0.7, 0.86, 0.25),
            (0.7, 0.86, 0.25),
            (0.7, 0.86, 0.6),
            (-0.7, 0.86, 0.6),
        ],
        11,
        (0.0, 1.0, 0.0),
    )
    low = Mesh()
    low.box((-0.9, -2.2, -0.35), (0.9, 2.2, 0.7), 0)
    wheel = Mesh()
    # The outer side of a wheel faces +X, as SA Classic models have it: the game turns the left wheels half round itself.
    wheel.box((-0.12, -0.34, -0.34), (0.12, 0.34, 0.34), 0, top=0)
    wheel.box((0.12, -0.2, -0.2), (0.14, 0.2, 0.2), 1)
    raised_wheel = Mesh()
    raised_wheel.box((-0.12, -0.34, -0.26), (0.12, 0.34, 0.42), 0, top=0)
    raised_wheel.box((0.12, -0.2, -0.12), (0.14, 0.2, 0.28), 1)
    wheel_materials = [
        Material((255, 255, 255, 255), "roadster_tire"),
        Material((255, 255, 255, 255), "roadster_hub"),
    ]
    door = Mesh()
    door.box((-0.05, -1.3, -0.3), (0.0, 0.0, 0.2), 0)
    dented = Mesh()
    dented.box((-0.12, -1.3, -0.3), (0.0, 0.0, 0.15), 0)
    right_door = Mesh()
    right_door.box((0.0, -1.3, -0.3), (0.05, 0.0, 0.2), 0)
    lightbar = Mesh()
    lightbar.box((-0.5, -0.1, -0.05), (0.5, 0.1, 0.05), 0)
    paint = [Material((60, 255, 0, 255), "roadster_body")]
    frames = [
        Frame("roadster", -1),
        Frame("chassis_dummy", 0),
        Frame("chassis", 1),
        Frame("chassis_vlo", 1),
        Frame("wheel_rf_dummy", 1, (0.82, 1.35, -0.3)),
        Frame("wheel", 4),
        Frame("wheel_lf_dummy", 1, (-0.82, 1.35, -0.3)),
        Frame("wheel_rb_dummy", 1, (0.82, -1.35, -0.3)),
        Frame("wheel_lb_dummy", 1, (-0.82, -1.35, -0.3)),
        Frame("door_lf_dummy", 1, (-0.9, 0.7, 0.0)),
        Frame("door_lf_ok", 9),
        Frame("door_lf_dam", 9),
        Frame("door_rf_dummy", 1, (0.9, 0.7, 0.0)),
        Frame("door_rf_ok", 12),
        Frame("ped_frontseat", 1, (0.4, -0.15, -0.05)),
        Frame("headlights", 1, (0.62, 2.22, -0.04)),
        Frame("taillights", 1, (0.62, -2.22, -0.04)),
        Frame("exhaust", 1, (0.45, -2.3, -0.3)),
        Frame("engine", 1, (0.0, 1.5, 0.0)),
        Frame("petrolcap", 1, (0.92, -1.5, 0.05)),
        Frame("supercharger", 1, (0.0, 1.0, 0.3)),
        # A wheel of its own whose geometry stands 8 cm up, put back on the hub by its frame.
        Frame("wheel_rb", 7, (0.0, 0.0, -0.08)),
        # A light bar on the model's root frame, outside every part, and a damaged look of no part under it.
        Frame("lightbar", 0, (0.0, -0.2, 0.75)),
        Frame("lightbar_dam", 22),
        # A second petrol cap: the game takes the one it finds first, the last child in the file.
        Frame("petrolcap", 1, (0.92, -1.0, 0.05)),
        # Frames without geometry far off the model: a point and a part.
        Frame("ped_backseat", 1, (0.0, 2369.8, 2.76)),
        Frame("misc_a", 1, (0.0, 2369.6, 2.57)),
    ]
    geometries = [
        geometry(body, body_materials, prelit=False),
        geometry(low, body_materials[:1], prelit=False),
        geometry(wheel, wheel_materials, prelit=False),
        geometry(door, paint, prelit=False),
        geometry(dented, paint, prelit=False),
        geometry(right_door, paint, prelit=False),
        geometry(raised_wheel, wheel_materials, prelit=False),
        geometry(lightbar, body_materials[1:2], prelit=False),
    ]
    atomics = [
        (2, 0),
        (3, 1),
        (5, 2),
        (10, 3),
        (11, 4),
        (13, 5),
        (21, 6),
        (22, 7),
        (23, 4),
    ]
    # The last sphere has a radius below 0, as some editors write it.
    spheres: list[tuple[Vec3, float]] = [
        ((0.0, y, 0.0), 0.6) for y in (-1.6, -0.5, 0.5, 1.6)
    ] + [((0.0, 1.8, 0.3), -0.05)]
    collision = col23(
        b"COL3",
        "roadster",
        spheres,
        [((-0.9, -2.2, -0.35), (0.9, 2.2, 0.7))],
        CAR,
        lines=4,
    )
    _ = (HERE / "roadster.dff").write_bytes(
        clump(frames, geometries, atomics, collision)
    )
    # Bytes an editor left after the dictionary, which the game never reads.
    _ = (HERE / "roadster.txd").write_bytes(
        txd(
            dxt5_d3d9(
                "roadster_body", 32, 32, blocks(32, 32, BlockColor(PAINT, STRIPE, 2))
            ),
            rgb565_d3d8("roadster_tire", 8, 8, blocks(8, 8, BlockColor(TIRE, TIRE, 1))),
            rgb565_d3d8(
                "roadster_hub", 8, 8, blocks(8, 8, BlockColor(STRIPE, PAINT, 1))
            ),
        )
        + struct.pack("<II", 0x72CA93EE, 0x7FFFFFFF)
        + bytes(range(40))
    )


# ---- skiff: a boat without a chassis frame ---------------------------------------------------------------------------


def build_skiff() -> None:
    """A boat as the game's own: its hull on a frame named after the model, no `chassis`, and as a mod's: the blur of a
    spinning propeller beside its blades, and the blades and the flaps fully clear as the game sets them. `static_bar_3`
    holds a geometry without triangles, for tests to rename onto a propeller."""
    white = [Material((255, 255, 255, 255))]
    hull = Mesh()
    hull.box((-0.8, -2.0, -0.3), (0.8, 2.0, 0.3), 0)
    flap = Mesh()
    flap.box((-0.1, -0.05, -0.1), (0.1, 0.05, 0.1), 0)
    blades = Mesh()
    blades.box((-0.15, -0.02, -0.15), (0.15, 0.02, 0.15), 0)
    blur = Mesh()
    blur.box((-0.2, -0.01, -0.2), (0.2, 0.01, 0.2), 0)
    frames = [
        Frame("skiff", -1),
        Frame("boat_hi", 0, (0.0, 0.3, 0.35)),
        Frame("boat_rearflap_right", 1, (0.35, -1.85, -0.2)),
        Frame("moving_prop", 2, (0.0, -0.35, -0.4)),
        Frame("static_prop", 2, (0.0, -0.35, -0.4)),
        Frame("boat_rearflap_left", 1, (-0.35, -1.85, -0.2)),
        Frame("static_prop2", 5, (0.0, -0.35, -0.4)),
        Frame("moving_prop2", 5, (0.0, -0.35, -0.4)),
        Frame("ped_frontseat", 0, (0.0, -1.2, 1.0)),
        Frame("static_bar_3", 5, (0.0, -0.35, -0.4)),
    ]
    geometries = [
        geometry(hull, white, prelit=False),
        geometry(flap, [Material((150, 150, 150, 0))], prelit=False),
        geometry(blades, [Material((150, 150, 150, 0))], prelit=False),
        geometry(blur, [Material((255, 255, 255, 80))], prelit=False),
        geometry(Mesh(), white, prelit=False),
    ]
    atomics = [(1, 0), (2, 1), (3, 3), (4, 2), (5, 1), (6, 2), (7, 3), (9, 4)]
    collision = col23(
        b"COL3",
        "skiff",
        [((0.0, y, 0.3), 0.7) for y in (-1.2, 0.0, 1.2)],
        [((-0.8, -2.0, 0.05), (0.8, 2.0, 0.65))],
        CAR,
    )
    _ = (HERE / "skiff.dff").write_bytes(clump(frames, geometries, atomics, collision))


# ---- courier: a skin on the game's ped bones -------------------------------------------------------------------------

# The rest pose of the game's ped skeleton in glTF axes, as resources/model_showcase/source/build_models.py has it:
# node id, frame name, parent, translation and rotation on the parent.
BONES: list[tuple[int, str, str | None, Vec3, tuple[float, float, float, float]]] = [
    (0, "Root", None, (0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0)),
    (
        1,
        " Pelvis",
        "Root",
        (-0.020704, 0.0, 0.003663),
        (0.499999, 0.499999, -0.500001, -0.500001),
    ),
    (
        2,
        " Spine",
        " Pelvis",
        (-0.005777, 0.004794, 0.050409),
        (2e-06, -0.000398, -1e-06, -1.0),
    ),
    (3, " Spine1", " Spine", (0.282019, 0.0, 0.000216), (0.0, 0.0, 0.0, -1.0)),
    (
        4,
        " Neck",
        " Spine1",
        (0.271827, 0.0, 0.000111),
        (0.0, -0.143385, 0.0, -0.989667),
    ),
    (5, " Head", " Neck", (0.145953, 0.0, 0.0), (0.0, 0.120206, 0.0, -0.992749)),
    (
        8,
        "Jaw",
        " Head",
        (0.012406, -0.000416, -0.017401),
        (-1e-06, -0.823015, -1e-06, -0.56802),
    ),
    (
        6,
        "L Brow",
        " Head",
        (0.084491, 0.023799, 0.015902),
        (-0.039351, -0.649359, -0.067879, -0.756424),
    ),
    (
        7,
        "R Brow",
        " Head",
        (0.08398, -0.020129, 0.016174),
        (0.039765, -0.650167, 0.046321, -0.757334),
    ),
    (
        31,
        "Bip01 L Clavicle",
        " Neck",
        (-5e-06, 0.031831, -9.9e-05),
        (-0.648785, -0.747216, -0.100913, -0.102772),
    ),
    (
        32,
        " L UpperArm",
        "Bip01 L Clavicle",
        (0.166804, 0.0, 0.0),
        (-0.006973, 0.003594, 0.51356, -0.858018),
    ),
    (
        33,
        " L ForeArm",
        " L UpperArm",
        (0.295047, 0.0, 0.0),
        (0.0, 0.007224, 0.0, -0.999974),
    ),
    (
        34,
        " L Hand",
        " L ForeArm",
        (0.281116, 0.0, 0.0),
        (0.705223, -0.00186, -0.056697, -0.706713),
    ),
    (
        35,
        " L Finger",
        " L Hand",
        (0.088375, 0.0, 0.0),
        (0.000392, -0.181382, 7.2e-05, -0.983413),
    ),
    (
        36,
        "L Finger01",
        " L Finger",
        (0.062156, 0.0, 0.0),
        (0.0, -0.334521, 0.0, -0.942388),
    ),
    (
        21,
        "Bip01 R Clavicle",
        " Neck",
        (-5e-06, -0.031831, -9.9e-05),
        (0.648785, -0.747216, 0.100911, -0.102774),
    ),
    (
        22,
        " R UpperArm",
        "Bip01 R Clavicle",
        (0.166804, 0.0, 0.0),
        (0.006906, 0.003608, -0.506802, -0.862028),
    ),
    (
        23,
        " R ForeArm",
        " R UpperArm",
        (0.295047, 0.0, 0.0),
        (0.0, 0.007224, 0.0, -0.999974),
    ),
    (
        24,
        " R Hand",
        " R ForeArm",
        (0.281116, 0.0, 0.0),
        (-0.705223, -0.00186, 0.056697, -0.706713),
    ),
    (
        25,
        " R Finger",
        " R Hand",
        (0.088375, 0.0, 0.0),
        (-0.000392, -0.181382, -7.2e-05, -0.983413),
    ),
    (
        26,
        "R Finger01",
        " R Finger",
        (0.062156, 0.0, 0.0),
        (0.0, -0.334521, 0.0, -0.942388),
    ),
    (
        302,
        "L breast",
        " Spine1",
        (0.136977, 0.101049, 0.068462),
        (-0.110689, -0.645422, 0.073193, -0.752211),
    ),
    (
        301,
        "R breast",
        " Spine1",
        (0.139443, -0.099586, 0.068463),
        (0.051091, -0.670448, -0.022332, -0.739858),
    ),
    (
        201,
        "Belly",
        " Spine",
        (0.17396, -0.000416, 0.069963),
        (-1e-06, -0.695434, -1e-06, -0.71859),
    ),
    (
        41,
        " L Thigh",
        " Pelvis",
        (0.0, 0.120501, 0.0),
        (0.052447, -4.5e-05, 0.997996, 0.035412),
    ),
    (42, " L Calf", " L Thigh", (0.46525, 0.0, 0.0), (0.0, 0.005859, 0.0, -0.999983)),
    (
        43,
        " L Foot",
        " L Calf",
        (0.411655, 0.0, 0.0),
        (-0.000253, -0.058294, -0.035411, -0.997671),
    ),
    (
        44,
        " L Toe0",
        " L Foot",
        (0.129687, 0.0, -0.149308),
        (1e-06, -0.707106, -1e-06, -0.707107),
    ),
    (
        51,
        " R Thigh",
        " Pelvis",
        (0.0, -0.120501, 0.0),
        (0.050715, -1.5e-05, 0.998085, -0.035421),
    ),
    (52, " R Calf", " R Thigh", (0.46525, 0.0, 0.0), (0.0, 0.005859, 0.0, -0.999983)),
    (
        53,
        " R Foot",
        " R Calf",
        (0.411655, 0.0, 0.0),
        (0.000192, -0.056563, 0.03542, -0.997771),
    ),
    (
        54,
        " R Toe0",
        " R Foot",
        (0.129687, 0.0, -0.149308),
        (0.0, -0.707106, 0.0, -0.707107),
    ),
]

Mat4 = list[float]  # column-major


def quat_matrix(q: tuple[float, float, float, float]) -> list[list[float]]:
    """Rows of the rotation of a unit quaternion (x, y, z, w)."""
    n = math.sqrt(sum(c * c for c in q))
    x, y, z, w = (c / n for c in q)
    return [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ]


# glTF axes from the game's: (x, y, z) -> (x, z, -y); its inverse takes them back.
TO_GL = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]]
FROM_GL = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]]


def mat3_mul(a: list[list[float]], b: list[list[float]]) -> list[list[float]]:
    return [
        [sum(a[r][k] * b[k][c] for k in range(3)) for c in range(3)] for r in range(3)
    ]


def mat3_vec(a: list[list[float]], v: Vec3) -> Vec3:
    return (
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2],
    )


def game_local(
    t: Vec3, q: tuple[float, float, float, float]
) -> tuple[list[list[float]], Vec3]:
    """A bone's pose on its parent in glTF axes as the same pose in the game's."""
    return mat3_mul(FROM_GL, mat3_mul(quat_matrix(q), TO_GL)), mat3_vec(FROM_GL, t)


def corner(
    at: Vec3, s: tuple[float, float], half: float, u: list[float], v: list[float]
) -> Vec3:
    """A corner of a box around a bone: `half` along `u` and `v` by the signs `s`."""
    return (
        at[0] + half * (s[0] * u[0] + s[1] * v[0]),
        at[1] + half * (s[0] * u[1] + s[1] * v[1]),
        at[2] + half * (s[0] * u[2] + s[1] * v[2]),
    )


def build_courier() -> None:
    names = [b[1] for b in BONES]
    worlds: list[tuple[list[list[float]], Vec3]] = []
    frames = [Frame("courier", -1)]
    for k, (node, name, parent, t, q) in enumerate(BONES):
        rot, pos = game_local(t, q)
        columns: Mat3 = (
            (rot[0][0], rot[1][0], rot[2][0]),
            (rot[0][1], rot[1][1], rot[2][1]),
            (rot[0][2], rot[1][2], rot[2][2]),
        )
        parent_index = 0 if parent is None else names.index(parent) + 1
        hierarchy = [b[0] for b in BONES] if k == 0 else None
        frames.append(Frame(name, parent_index, pos, columns, node, hierarchy))
        if parent is None:
            worlds.append((rot, pos))
        else:
            prot, ppos = worlds[names.index(parent)]
            moved = mat3_vec(prot, pos)
            worlds.append(
                (
                    mat3_mul(prot, rot),
                    (ppos[0] + moved[0], ppos[1] + moved[1], ppos[2] + moved[2]),
                )
            )

    def inverse(k: int) -> list[float]:
        rot, pos = worlds[k]
        # The inverse of a rotation and a place; the fourth float of each row is a flag RenderWare ignores.
        inv = [[rot[c][r] for c in range(3)] for r in range(3)]
        t = mat3_vec(inv, pos)
        return [
            inv[0][0], inv[1][0], inv[2][0], 3.0,
            inv[0][1], inv[1][1], inv[2][1], 0.0,
            inv[0][2], inv[1][2], inv[2][2], 0.0,
            -t[0], -t[1], -t[2], 0.0,
        ]  # fmt: skip

    mesh = Mesh()
    children: dict[int, list[int]] = {}
    for k, b in enumerate(BONES):
        if b[2] is not None:
            children.setdefault(names.index(b[2]), []).append(k)
    for k, (_, name, _, _, _) in enumerate(BONES):
        if k == 0:
            continue
        rot, start = worlds[k]
        kids = children.get(k, [])
        end: Vec3 = (
            worlds[kids[0]][1]
            if kids
            else (
                start[0] + 0.08 * rot[0][0],
                start[1] + 0.08 * rot[1][0],
                start[2] + 0.08 * rot[2][0],
            )
        )
        far = kids[0] if kids else k
        axis = [end[i] - start[i] for i in range(3)]
        length = math.sqrt(sum(c * c for c in axis)) or 1.0
        a = [c / length for c in axis]
        side = (0.0, 0.0, 1.0) if abs(a[2]) < 0.9 else (1.0, 0.0, 0.0)
        u = [
            a[1] * side[2] - a[2] * side[1],
            a[2] * side[0] - a[0] * side[2],
            a[0] * side[1] - a[1] * side[0],
        ]
        ul = math.sqrt(sum(c * c for c in u))
        u = [c / ul for c in u]
        v = [
            a[1] * u[2] - a[2] * u[1],
            a[2] * u[0] - a[0] * u[2],
            a[0] * u[1] - a[1] * u[0],
        ]
        half = 0.13 if name.strip() in ("Spine", "Spine1", "Pelvis") else 0.05
        ring = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]

        near = ((k, 0, 0, 0), (1.0, 0.0, 0.0, 0.0))
        tip = ((k, far, 0, 0), (0.5, 0.5, 0.0, 0.0)) if far != k else near
        mat = 1 if name.strip() in ("Head", "Neck", "L Hand", "R Hand") else 0
        for i in range(4):
            s0, s1 = ring[i], ring[(i + 1) % 4]
            n = tuple(
                s0[0] * u[j] + s1[0] * u[j] + s0[1] * v[j] + s1[1] * v[j]
                for j in range(3)
            )
            nl = math.sqrt(sum(c * c for c in n)) or 1.0
            mesh.quad(
                [
                    corner(start, s0, half, u, v),
                    corner(start, s1, half, u, v),
                    corner(end, s1, half, u, v),
                    corner(end, s0, half, u, v),
                ],
                mat,
                (n[0] / nl, n[1] / nl, n[2] / nl),
                [near, near, tip, tip],
            )
    skin = Skin(mesh.bones, mesh.weights, [inverse(k) for k in range(len(BONES))])
    materials = [
        Material((255, 255, 255, 255), "courier_jacket"),
        Material((140, 92, 60, 255)),
    ]
    dff = clump(frames, [geometry(mesh, materials, prelit=False, skin=skin)], [(0, 0)])
    _ = (HERE / "courier.dff").write_bytes(dff)
    _ = (HERE / "courier.txd").write_bytes(
        txd(
            pal8_d3d8(
                "courier_jacket",
                16,
                16,
                blocks(16, 16, BlockColor(JACKET, JACKET_SEAM, 1)),
            )
        )
    )


def main() -> None:
    build_crate()
    build_roadster()
    build_skiff()
    build_courier()


if __name__ == "__main__":
    main()
