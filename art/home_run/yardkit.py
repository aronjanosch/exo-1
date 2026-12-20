"""Drip Rock dispatch yard kit: palette, text, split arch and beam helpers on top of the city kit.

All yard geometry is authored in the place frame (metres: x east, y north, z up, origin = centre of
pad `main`) and a piece is then moved so that its own origin sits on its layout position
(`Part.placed`). Blender (x, y, z) is the place's (east, north, up); a model with turn 0 faces -Y,
which is south (`town::Frame::rotation`).
"""

import importlib.util
import math
import os
import sys

import bmesh
from mathutils import Matrix, Vector

_HERE = os.path.dirname(os.path.abspath(__file__))
_CITY = os.path.join(os.path.dirname(_HERE), "city", "kit.py")
sys.path.insert(0, os.path.dirname(_HERE))  # for mesh_checks, which the city kit imports
_spec = importlib.util.spec_from_file_location("city_kit", _CITY)
ck = importlib.util.module_from_spec(_spec)
sys.modules["city_kit"] = ck
_spec.loader.exec_module(ck)

Part = ck.Part
colour = ck.colour
ck.TRI_GUIDE["yard"] = 40_000  # a yard piece (hoist, workshop block): whole yard stays under ~150k

# Palette: panels, structure and work light come from the round's visual key (#349).
PALE = colour("#d9d4c7")
PALE_D = colour("#bcb6a6")
TEAL = colour("#3f7f78")
TEAL_D = colour("#2b5753")
TEAL_L = colour("#6aa59b")
WARM = colour("#ffb35c")
DARK = colour("#2d3036")
STEEL = colour("#7b8087")
CONCRETE = colour("#a3a39b")
ASPHALT = colour("#55575c")
WHITE = colour("#f1eee6")
RUST = colour("#a8633a")
TAN = colour("#c4a373")
BLUE = colour("#6fb8ff")  # freight operator accent, used sparingly
GLASS_DARK = colour("#27343a")

SHAPES = {
    "A": ".###.|#...#|#...#|#####|#...#|#...#|#...#",
    "B": "####.|#...#|#...#|####.|#...#|#...#|####.",
    "C": ".####|#....|#....|#....|#....|#....|.####",
    "D": "####.|#...#|#...#|#...#|#...#|#...#|####.",
    "E": "#####|#....|#....|####.|#....|#....|#####",
    "F": "#####|#....|#....|####.|#....|#....|#....",
    "G": ".####|#....|#....|#.###|#...#|#...#|.####",
    "H": "#...#|#...#|#...#|#####|#...#|#...#|#...#",
    "I": "#####|..#..|..#..|..#..|..#..|..#..|#####",
    "K": "#...#|#..#.|#.#..|##...|#.#..|#..#.|#...#",
    "L": "#....|#....|#....|#....|#....|#....|#####",
    "M": "#...#|##.##|#.#.#|#.#.#|#...#|#...#|#...#",
    "N": "#...#|##..#|##..#|#.#.#|#..##|#..##|#...#",
    "O": ".###.|#...#|#...#|#...#|#...#|#...#|.###.",
    "P": "####.|#...#|#...#|####.|#....|#....|#....",
    "R": "####.|#...#|#...#|####.|#.#..|#..#.|#...#",
    "S": ".####|#....|#....|.###.|....#|....#|####.",
    "T": "#####|..#..|..#..|..#..|..#..|..#..|..#..",
    "U": "#...#|#...#|#...#|#...#|#...#|#...#|.###.",
    "V": "#...#|#...#|#...#|.#.#.|.#.#.|..#..|..#..",
    "X": "#...#|.#.#.|..#..|..#..|..#..|.#.#.|#...#",
    "Y": "#...#|#...#|.#.#.|..#..|..#..|..#..|..#..",
    "1": "..#..|.##..|..#..|..#..|..#..|..#..|.###.",
    "2": ".###.|#...#|....#|...#.|..#..|.#...|#####",
    " ": ".....|.....|.....|.....|.....|.....|.....",
}
# reading direction (right), outward normal, text up, per face of the surface the text sits on
FACES = {
    "S": ((1, 0, 0), (0, -1, 0), (0, 0, 1)),
    "N": ((-1, 0, 0), (0, 1, 0), (0, 0, 1)),
    "E": ((0, 1, 0), (1, 0, 0), (0, 0, 1)),
    "W": ((0, -1, 0), (-1, 0, 0), (0, 0, 1)),
    "U": ((1, 0, 0), (0, 0, 1), (0, 1, 0)),
}


def text_width(s, cell):
    return (6 * len(s) - 1) * cell


def text(p, s, at, cell, face, rgb, mat="paint", depth=0.1, centre=True):
    """Block letters (5x7 cells, merged into runs) standing out of the surface at `at`, which is the
    bottom centre (centre=True) or the bottom left of the text as the reader sees it. The letters
    sink 3 cm into the surface so they never share a plane with it."""
    right, normal, up = (Vector(v) for v in FACES[face])
    o = Vector(at)
    if centre:
        o -= right * (text_width(s, cell) / 2)
    for ci, ch in enumerate(s):
        rows = SHAPES[ch].split("|")
        for ri, row in enumerate(rows):
            v0 = (6 - ri) * cell
            x = 0
            while x < 5:
                if row[x] != "#":
                    x += 1
                    continue
                x1 = x
                while x1 < 5 and row[x1] == "#":
                    x1 += 1
                u0, u1 = (ci * 6 + x) * cell, (ci * 6 + x1) * cell
                a = o + right * u0 + up * v0 - normal * 0.03
                b = o + right * u1 + up * (v0 + cell) + normal * depth
                p.box(tuple(min(a[i], b[i]) for i in range(3)), tuple(max(a[i], b[i]) for i in range(3)), rgb, mat)
                x = x1


def beam(p, a, b, w, h, rgb, mat="paint"):
    """A bar of section w x h from point a to point b (struts, braces, cables)."""
    a, b = Vector(a), Vector(b)
    d = b - a
    length = d.length
    rot = d.to_track_quat("Z", "Y").to_matrix().to_4x4()
    m = Matrix.Translation((a + b) / 2) @ rot @ Matrix.Diagonal((w, h, length, 1))
    res = bmesh.ops.create_cube(p.bm, size=1.0, matrix=m)
    p._paint({f for v in res["verts"] for f in v.link_faces}, rgb, mat)


def box_yaw(p, centre, size, yaw_deg, rgb, mat="paint"):
    """Box of `size` (x, y, z) standing on z = centre[2] - size[2] / 2, turned about Z."""
    m = Matrix.Translation(centre) @ Matrix.Rotation(math.radians(yaw_deg), 4, "Z") @ Matrix.Diagonal((*size, 1))
    res = bmesh.ops.create_cube(p.bm, size=1.0, matrix=m)
    p._paint({f for v in res["verts"] for f in v.link_faces}, rgb, mat)


def split_arch(p, cx, cy, z0, span, height, thick, depth, axis, rgb, gap=0.6, step=0.4, slit=WARM, blade=0.0):
    """The yard's motif: two half arches with a glowing slit between them, the right half a step
    taller. axis "X": the arch spans along x (faces north/south); "Y": spans along y (faces east/west).
    `blade` > 0 hangs a glowing keystone blade that long from the crown through the gap."""
    s = height * 0.45                      # straight legs up to here
    a = span / 2 - gap / 2
    b0 = height - s
    n = 10

    def half(sign, extra):
        b = b0 + extra
        pts = [(span / 2, 0.0), (span / 2, s)]
        pts += [(gap / 2 + a * math.cos(math.pi / 2 * k / n), s + b * math.sin(math.pi / 2 * k / n)) for k in range(1, n + 1)]
        pts += [(gap / 2 + (a - thick) * math.cos(math.pi / 2 * k / n), s + (b - thick) * math.sin(math.pi / 2 * k / n))
                for k in range(n, -1, -1)]
        pts += [(span / 2 - thick, 0.0)]
        return [(sign * u, v) for u, v in pts][::sign]

    for sign, extra in ((-1, 0.0), (1, step)):
        pts = half(sign, extra)
        if axis == "X":
            p.prism([(cx + u, z0 + v) for u, v in pts], cy - depth / 2, cy + depth / 2, rgb, plane="XZ")
        else:
            p.prism([(cy + u, z0 + v) for u, v in pts], cx - depth / 2, cx + depth / 2, rgb, plane="YZ")
    top = z0 + height
    lo_z = top - thick - 0.05 if blade <= 0 else top - blade
    if axis == "X":
        p.box((cx - gap / 2 - 0.05, cy - depth / 2 + 0.1, lo_z), (cx + gap / 2 + 0.05, cy + depth / 2 - 0.1, top + step - 0.05), slit, "glow")
    else:
        p.box((cx - depth / 2 + 0.1, cy - gap / 2 - 0.05, lo_z), (cx + depth / 2 - 0.1, cy + gap / 2 + 0.05, top + step - 0.05), slit, "glow")


def lamp_post(p, x, y, h, head_dir=(0, 0), reach=1.4):
    """Slim teal pole with a warm work-light head leaning over the working side."""
    p.box((x - 0.12, y - 0.12, 0), (x + 0.12, y + 0.12, h + 0.1), TEAL_D)
    hx, hy = head_dir[0] * reach, head_dir[1] * reach
    p.box((x - 0.1 + min(0, hx), y - 0.1 + min(0, hy), h - 0.2), (x + 0.1 + max(0, hx), y + 0.1 + max(0, hy), h), TEAL_D)
    p.box((x + hx - 0.45, y + hy - 0.45, h - 0.4), (x + hx + 0.45, y + hy + 0.45, h - 0.2), WARM, "glow")


def crate(p, x, y, z, w, d, h, rgb, yaw=0.0, band=None):
    box_yaw(p, (x, y, z + h / 2), (w, d, h), yaw, rgb)
    if band:
        box_yaw(p, (x, y, z + h / 2), (w + 0.04, d + 0.04, h * 0.18), yaw, band)


def barrel(p, x, y, z, r, h, rgb):
    p.cylinder((x, y, z), r, h, rgb, segments=10)
    p.cylinder((x, y, z + h * 0.45), r + 0.02, h * 0.1, DARK, segments=10)
