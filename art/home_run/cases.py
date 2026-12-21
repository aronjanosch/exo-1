"""Cargo cases for the home run: two 0.5 m cubes and the floor restraint.

    case_instrument           fragile: pale shell, orange corner bumpers, lens-in-ring pictogram + INSTRUMENT on the
                              lid and on the two opposite sides (+-X), a small indicator window on +Y
    case_instrument_damaged   the same with a cracked window and a displaced telltale (a separate file)
    case_hardware             teal shell with ribs and edge irons, hex-nut pictogram + BOLTS on lid and +-X
    restraint                 floor clamp for one case against a wall, with the node `latch` (see LATCH below)

The outer size of both cases is exactly 0.5 m on every axis (the check enforces it), centred on the origin, so
the physics box is the 0.5 m cuboid of content/cargo/crates.json. The restraint's origin is the floor point
under the case centre; the wall is at +Y (north at turn 0), the open side faces -Y.

Run: blender -b -P art/home_run/cases.py -- --out content/home_run/cases
"""

import math
import os
import sys

from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relay_kit as rk  # noqa: E402
from relay_kit import DARK, METAL, ORANGE, PALE, RED, TEAL, WARM, WHITE, Part, PivotPart, colour, text  # noqa: E402

H = 0.25                       # half edge of a case
SHELL = 0.236                  # instrument shell half edge: bumpers and decals reach exactly 0.25
INK = colour("#23272c")
GLASS = rk.GLASS
GREEN = colour("#5fd08a")
EMBED = 0.004

# Faces of a cube as (outward direction, right, up): text and pictograms read upright from outside.
FACES = {
    "lid": ((0, 0, 1), (1, 0, 0), (0, 1, 0)),
    "+x": ((1, 0, 0), (0, 1, 0), (0, 0, 1)),
    "-x": ((-1, 0, 0), (0, -1, 0), (0, 0, 1)),
    "+y": ((0, 1, 0), (-1, 0, 0), (0, 0, 1)),
    "-y": ((0, -1, 0), (1, 0, 0), (0, 0, 1)),
}


def on_face(face, surface):
    """Matrix for p.placed(): local +Z points out of the face, local z = 0 is EMBED inside the surface."""
    n, r, u = (Vector(x) for x in FACES[face])
    basis = Matrix(((r.x, u.x, n.x), (r.y, u.y, n.y), (r.z, u.z, n.z))).to_4x4()
    return Matrix.Translation(n * (surface - EMBED)) @ basis


def lens_mark(p, face, surface, cy=0.0, scale=1.0):
    """A lens inside a protective ring: bold ring, round lens, a glint, four bracket ticks. 0.018 thick."""
    with p.placed(on_face(face, surface)):
        p.ring_wall((0, cy), 0.095 * scale, 0.14 * scale, 0, 0.018, ORANGE, segments=24)
        p.cylinder((0, cy, 0), 0.066 * scale, 0.014, GLASS, segments=20)
        p.cylinder((-0.022 * scale, cy + 0.024 * scale, 0.014), 0.018 * scale, 0.004, WHITE, segments=8)
        for a in (45, 135, 225, 315):
            x, y = math.cos(math.radians(a)) * 0.158 * scale, math.sin(math.radians(a)) * 0.158 * scale + cy
            k = 0.013 * scale
            p.box((x - k, y - k, 0), (x + k, y + k, 0.018), ORANGE)


def nut_mark(p, face, surface, cy=0.0, scale=1.0):
    """A hex nut: bold hexagon with a dark bore. 0.012 thick."""
    with p.placed(on_face(face, surface)):
        outline = [(0.12 * scale * math.cos(math.radians(60 * i)), cy + 0.12 * scale * math.sin(math.radians(60 * i))) for i in range(6)]
        p.prism(outline, 0, 0.012, PALE)
        p.cylinder((0, cy, 0.009), 0.058 * scale, 0.003, INK, segments=16)


def label(p, face, s, size, y, rgb, surface):
    n, r, u = (Vector(x) for x in FACES[face])
    text(p, s, n * surface + u * y, r, u, size, rgb, depth=0.006, embed=0.002)


def corners(p, rgb, size):
    """A cube of `size` in each of the eight corners, flush with the 0.5 m outer size."""
    for sx in (-1, 1):
        for sy in (-1, 1):
            for sz in (-1, 1):
                lo = [(H - size) if s > 0 else -H for s in (sx, sy, sz)]
                hi = [H if s > 0 else (-H + size) for s in (sx, sy, sz)]
                p.box(lo, hi, rgb)


def indicator_window(p, damaged):
    """A small window on +Y: bezel, glass, a telltale bar mid-window when the case is fine."""
    with p.placed(on_face("+y", SHELL)):
        p.box((-0.085, -0.06, 0), (0.085, 0.06, 0.012), INK)
        p.box((-0.07, -0.045, 0.010), (0.07, 0.045, 0.0135), GLASS)
        if not damaged:
            p.box((-0.05, -0.012, 0.0125), (0.05, 0.012, 0.0165), GREEN, "glow")
        else:
            # the telltale slipped to a corner and tilted; a crack runs across the glass
            with p.placed(Matrix.Translation((0.035, 0.022, 0)) @ Matrix.Rotation(math.radians(35), 4, "Z")):
                p.box((-0.035, -0.01, 0.0125), (0.035, 0.01, 0.0165), RED, "glow")
            pts = [(-0.07, 0.042), (-0.03, 0.012), (-0.048, -0.012), (-0.0, -0.028), (-0.012, -0.045)]
            for a, b in zip(pts, pts[1:]):
                d = Vector((b[0] - a[0], b[1] - a[1], 0))
                mid = (Vector((a[0], a[1], 0)) + Vector((b[0], b[1], 0))) / 2
                with p.placed(Matrix.Translation(mid) @ Matrix.Rotation(math.atan2(d.y, d.x), 4, "Z")):
                    p.box((-d.length / 2 - 0.004, -0.0035, 0.0125), (d.length / 2 + 0.004, 0.0035, 0.018), INK)


def case_instrument(damaged=False):
    p = Part("case_instrument_damaged" if damaged else "case_instrument", "case")
    p.box((-SHELL, -SHELL, -SHELL), (SHELL, SHELL, SHELL), PALE)
    corners(p, ORANGE, 0.075)
    for face in ("lid", "+x", "-x"):
        lens_mark(p, face, SHELL, cy=0.035, scale=0.95)
        label(p, face, "INSTRUMENT", 0.04, -0.17, INK, SHELL)
    indicator_window(p, damaged)
    with p.placed(on_face("-y", SHELL)):          # a flat grab handle
        p.box((-0.1, -0.02, 0), (0.1, 0.02, 0.014), INK)
    return p


def case_hardware():
    p = Part("case_hardware", "case")
    S = 0.228
    p.box((-S, -S, -S), (S, S, S), TEAL)
    bar = 0.045
    lo = lambda s: (H - bar) if s > 0 else -H      # noqa: E731
    hi = lambda s: H if s > 0 else (-H + bar)      # noqa: E731
    # twelve edge irons, reaching exactly 0.25
    for sa in (-1, 1):
        for sb in (-1, 1):
            p.box((lo(sa), lo(sb), -H), (hi(sa), hi(sb), H), DARK)      # vertical
            p.box((-H + bar, lo(sa), lo(sb)), (H - bar, hi(sa), hi(sb)), DARK)      # along X
            p.box((lo(sa), -H + bar, lo(sb)), (hi(sa), H - bar, hi(sb)), DARK)      # along Y
    # ribs, reaching 0.25: three bands on the plain faces; two margin ribs and a plate on the pictogram faces
    for face in ("+y", "-y"):
        with p.placed(on_face(face, S)):
            for z in (-0.12, 0.0, 0.12):
                p.box((-0.2, z - 0.02, 0), (0.2, z + 0.02, 0.024), METAL)
    for face in ("lid", "+x", "-x"):
        with p.placed(on_face(face, S)):
            for x in (-0.2, 0.2):
                p.box((x - 0.016, -0.2, 0), (x + 0.016, 0.2, 0.024), METAL)
            p.box((-0.165, -0.2, 0), (0.165, 0.2, 0.014), INK)         # plate behind nut and word
        nut_mark(p, face, S + 0.010, cy=0.04, scale=0.85)
        label(p, face, "BOLTS", 0.06, -0.14, PALE, S + 0.010)
    return p


# ---------------------------------------------------------------- restraint

# The latch is a bar that swings about a vertical hinge pin on the left post (seen from the open side).
# Closed: it lies along +X across the front of the case at y = -0.32 and ends in the clevis on the catch post.
# Open: turned -90 degrees about +Z (Blender) = about +Y (glTF), so it points out into the cabin (-Y).
LATCH_PIVOT = (-0.36, -0.32, 0.36)     # Blender frame; glTF (x, y, z) = (-0.36, 0.36, 0.32)
LATCH_OPEN_DEG = -90.0
LATCH_CLOSED_DEG = 0.0
FLOOR = 0.035


def restraint():
    p = Part("restraint", "prop")
    p.box((-0.5, -0.44, 0), (0.5, 0.34, FLOOR), DARK)                     # floor plate
    p.box((-0.5, 0.30, 0), (0.5, 0.36, 0.66), PALE)                       # wall plate behind the case
    p.box((-0.42, 0.27, 0.56), (0.42, 0.30, 0.61), WARM, "glow")          # lit strip: reads from down the ramp
    for sx in (-1, 1):                                                     # side rails round the slot (gap 0.53 m)
        p.box((sx * 0.265 if sx > 0 else -0.315, -0.2, FLOOR), (0.315 if sx > 0 else -0.265, 0.30, 0.17), TEAL)
    p.box((-0.265, -0.31, FLOOR), (0.265, -0.265, 0.07), TEAL)             # low front lip
    for sx in (-1, 1):                                                     # hinge post (left) and catch post (right)
        cx = sx * 0.36
        p.box((cx - 0.04, -0.36, FLOOR), (cx + 0.04, -0.28, 0.335), PALE)
    # catch: a clevis over the bar's end
    p.box((0.32, -0.36, 0.335), (0.40, -0.345, 0.385), PALE)
    p.box((0.32, -0.295, 0.335), (0.40, -0.28, 0.385), PALE)
    p.box((0.32, -0.36, 0.385), (0.40, -0.28, 0.43), PALE)
    p.sphere((0.36, -0.32, 0.45), 0.02, WARM, "glow", segments=6)
    # hinge pin standing in the left post
    p.cylinder((-0.36, -0.32, 0.335), 0.022, 0.1, METAL, segments=8)

    latch = PivotPart("latch", "latch", LATCH_PIVOT, hinge_axis_gltf=[0, 1, 0], hinge_axis_blender=[0, 0, 1],
                      closed_deg=LATCH_CLOSED_DEG, open_deg=LATCH_OPEN_DEG)
    latch.box((-0.03, -0.025, -0.025), (0.74, 0.025, 0.025), ORANGE)
    latch.cylinder((0, 0, -0.025), 0.045, 0.05, DARK, segments=10)
    for k in range(6):                                                     # hazard stripes
        x0 = 0.1 + k * 0.1
        latch.box((x0, -0.029, -0.029), (x0 + 0.05, 0.029, 0.029), DARK)
    latch.box((0.5, -0.075, -0.02), (0.58, -0.02, 0.02), DARK)            # pull tab towards the walker
    p.children.append(latch)
    return p


MODELS = {
    "case_instrument": (lambda: case_instrument(False), (-0.25, -0.25, 0.25, 0.25)),
    "case_instrument_damaged": (lambda: case_instrument(True), (-0.25, -0.25, 0.25, 0.25)),
    "case_hardware": (case_hardware, (-0.25, -0.25, 0.25, 0.25)),
    "restraint": (restraint, (-0.5, -0.45, 0.5, 0.37)),
}

rk.kit.run(MODELS, "content/home_run/cases")
