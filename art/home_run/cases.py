"""Cargo cases for the home run: two 0.5 m cubes and the floor restraint.

    case_instrument           fragile: pale shell, orange corner bumpers, lens-in-ring pictogram + INSTRUMENT on the
                              lid and on the two opposite sides (+-X), a small indicator window on +Y
    case_instrument_damaged   the battered state below as its own file: the game swaps it in today
    case_hardware             teal shell with ribs and edge irons, hex-nut pictogram + BOLTS on lid and +-X
    restraint                 floor clamp for one case against a wall, with the node `latch` (see LATCH below)

Condition states, one file per case for a later game change:

    case_instrument_states.glb, case_hardware_states.glb
        three root nodes, `state_intact`, `state_battered`, `state_wrecked`, each a whole case with its
        origin at the case centre. They lie on top of each other: the game shows exactly ONE by node
        visibility and hides the other two. Loading the scene as is would draw all three.
        intact    as case_instrument / case_hardware
        battered  grimy shell, big dents and scuffs on all six faces, one top corner crushed in
        wrecked   low tray, lid sprung at a tilt, contents out (eyeball on a spring and loose wires;
                  bolts and nuts with one far too big)

The outer size of both cases is exactly 0.5 m on every axis (the check enforces it), centred on the origin, so
the physics box is the 0.5 m cuboid of content/cargo/crates.json. The restraint's origin is the floor point
under the case centre; the wall is at +Y (north at turn 0), the open side faces -Y.

Run: blender -b -P art/home_run/cases.py -- --out content/home_run/cases
"""

import math
import os
import sys

import bmesh
import bpy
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
    "bottom": ((0, 0, -1), (1, 0, 0), (0, -1, 0)),
}


def on_face(face, surface):
    """Matrix for p.placed(): local +Z points out of the face, local z = 0 is EMBED inside the surface."""
    n, r, u = (Vector(x) for x in FACES[face])
    basis = Matrix(((r.x, u.x, n.x), (r.y, u.y, n.y), (r.z, u.z, n.z))).to_4x4()
    return Matrix.Translation(n * (surface - EMBED)) @ basis


def lens_mark(p, face, surface, cy=0.0, scale=1.0, segments=24):
    """A lens inside a protective ring: bold ring, round lens, a glint, four bracket ticks. 0.018 thick."""
    with p.placed(on_face(face, surface)):
        p.ring_wall((0, cy), 0.095 * scale, 0.14 * scale, 0, 0.018, ORANGE, segments=segments)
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


def corners(p, rgb, size, skip=None):
    """A cube of `size` in each of the eight corners, flush with the 0.5 m outer size."""
    for sx in (-1, 1):
        for sy in (-1, 1):
            for sz in (-1, 1):
                if (sx, sy, sz) == skip:
                    continue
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


# ---------------------------------------------------------------- wear

GRIME = colour("#a59c89")          # the pale shell, knocked about: clearly darker than new
DENT = colour("#524b40")
DENT_EDGE = colour("#c7c0ae")
SCUFF = colour("#3b3833")
FOAM = colour("#1d1f23")
FADED = colour("#2f5f5b")          # the teal shell, knocked about
RUST = colour("#d0a044")
BRASS = colour("#d9a63c")


def dent(p, face, surface, cu, cv, r, seed, pit=DENT, edge=DENT_EDGE):
    """A big knock: a ragged bright rim round an off-centre dark pit. Flat, inside the outer size."""
    def ring(x, y, rad, k0):
        return [(x + rad * (0.8 + 0.3 * math.sin(seed + k0 + 2.3 * k)) * math.cos(seed + k * math.pi / 4),
                 y + rad * (0.8 + 0.3 * math.sin(seed + k0 + 2.3 * k)) * math.sin(seed + k * math.pi / 4)) for k in range(8)]
    with p.placed(on_face(face, surface)):
        p.prism(ring(cu, cv, r, 0.0), 0, 0.0065, edge)
        p.prism(ring(cu + 0.18 * r, cv - 0.18 * r, 0.68 * r, 1.0), 0.004, 0.0085, pit)


def scuff(p, face, surface, cu, cv, length, width, deg, rgb=SCUFF):
    """A long gouge."""
    with p.placed(on_face(face, surface) @ Matrix.Translation((cu, cv, 0)) @ Matrix.Rotation(math.radians(deg), 4, "Z")):
        h, w = length / 2, width / 2
        p.prism([(-h, 0), (-h * 0.4, -w), (h * 0.5, -w * 0.7), (h, w * 0.2), (h * 0.3, w), (-h * 0.5, w * 0.6)], 0, 0.0075, rgb)


def cut_cube(p, half, sign, cut, rgb, scar):
    """A cube with the corner towards `sign` sliced off `cut` along each edge; the break shows `scar`."""
    pts = []
    for sx in (-1, 1):
        for sy in (-1, 1):
            for sz in (-1, 1):
                if (sx, sy, sz) != sign:
                    pts.append(Vector((sx, sy, sz)) * half)
    corner = Vector(sign) * half
    for axis in range(3):
        q = corner.copy()
        q[axis] -= sign[axis] * cut
        pts.append(q)
    verts = [p.bm.verts.new(q) for q in pts]
    hull = bmesh.ops.convex_hull(p.bm, input=verts)
    faces = [f for f in hull["geom"] if isinstance(f, bmesh.types.BMFace)]
    bmesh.ops.recalc_face_normals(p.bm, faces=faces)
    n = Vector(sign).normalized()
    p._paint([f for f in faces if f.normal.dot(n) < 0.99], rgb, "paint")
    p._paint([f for f in faces if f.normal.dot(n) >= 0.99], scar, "paint")


def squash(p):
    """Whatever bends or hangs past the 0.5 m cube is pressed flat against it: a case never outgrows its collider."""
    for v in p.bm.verts:
        v.co.x, v.co.y, v.co.z = (max(-H, min(H, c)) for c in v.co)


def cut_frame(half, sign, cut):
    """Matrix on the broken face: local +Z out of it."""
    centre = Vector(sign) * (half - cut / 3)
    rot = Vector((0, 0, 1)).rotation_difference(Vector(sign).normalized()).to_matrix().to_4x4()
    return Matrix.Translation(centre) @ rot


BROKEN = (1, 1, 1)                 # the crushed corner: clear of the lettering and pictograms
CRUSH = 0.215                      # how far along each edge: big enough to notch the silhouette from 5 m


def case_instrument(damaged=False, name=None):
    p = Part(name or ("case_instrument_damaged" if damaged else "case_instrument"), "case")
    if damaged:
        cut_cube(p, SHELL, BROKEN, CRUSH, GRIME, INK)
    else:
        p.box((-SHELL, -SHELL, -SHELL), (SHELL, SHELL, SHELL), PALE)
    if damaged:
        corners(p, ORANGE, 0.075, skip=BROKEN)
        # what is left of the eighth bumper: folded over the break, one flap bent up
        with p.placed(cut_frame(SHELL, BROKEN, CRUSH)):
            p.prism([(-0.08, -0.04), (0.025, -0.08), (0.062, -0.005), (-0.005, 0.025)], -0.004, 0.018, ORANGE)
            with p.placed(Matrix.Translation((0.02, 0.045, 0.012)) @ Matrix.Rotation(math.radians(34), 4, "X")):
                p.box((-0.05, -0.02, -0.009), (0.04, 0.04, 0.009), ORANGE)
    else:
        corners(p, ORANGE, 0.075)
    for face in ("lid", "+x", "-x"):
        lens_mark(p, face, SHELL, cy=0.035, scale=0.95, segments=16 if damaged else 24)
        label(p, face, "INSTRUMENT", 0.04, -0.17, INK, SHELL)
    indicator_window(p, damaged)
    with p.placed(on_face("-y", SHELL)):          # a flat grab handle
        if damaged:                                # torn loose at one end
            with p.placed(Matrix.Translation((0.0, -0.03, 0)) @ Matrix.Rotation(math.radians(-24), 4, "Z")):
                p.box((-0.1, -0.02, 0), (0.1, 0.02, 0.014), INK)
        else:
            p.box((-0.1, -0.02, 0), (0.1, 0.02, 0.014), INK)
    if damaged:
        for face, u, v, r, seed in (("lid", -0.13, 0.11, 0.085, 0.3), ("+x", 0.12, -0.07, 0.09, 1.4), ("-x", -0.11, 0.09, 0.085, 2.2),
                                    ("+y", -0.11, 0.11, 0.09, 0.9), ("-y", 0.07, 0.09, 0.095, 2.9), ("bottom", -0.05, 0.06, 0.11, 1.9)):
            dent(p, face, SHELL, u, v, r, seed)
        for face, u, v, length, deg in (("lid", 0.06, -0.09, 0.2, 32), ("+x", -0.08, 0.1, 0.19, -38), ("-x", 0.07, -0.08, 0.22, 28),
                                        ("+y", 0.06, -0.14, 0.24, -12), ("-y", -0.07, -0.11, 0.2, 48), ("bottom", 0.08, -0.09, 0.22, -35)):
            scuff(p, face, SHELL, u, v, length, 0.036, deg)
        squash(p)
    return p


def case_hardware(damaged=False, name="case_hardware"):
    p = Part(name, "case")
    S = 0.228
    cut = 0.22
    if damaged:
        cut_cube(p, S, BROKEN, cut, FADED, INK)
    else:
        p.box((-S, -S, -S), (S, S, S), TEAL)
    bar = 0.045
    lo = lambda s: (H - bar) if s > 0 else -H      # noqa: E731
    hi = lambda s: H if s > 0 else (-H + bar)      # noqa: E731
    # twelve edge irons, reaching exactly 0.25
    for sa in (-1, 1):
        for sb in (-1, 1):
            # the three irons at the crushed corner stop short of it
            crushed = damaged and (sa, sb) == (1, 1)
            z1 = H - cut - 0.01 if crushed else H
            x1 = y1 = H - cut - 0.01 if crushed else H - bar
            p.box((lo(sa), lo(sb), -H), (hi(sa), hi(sb), z1), DARK)      # vertical
            p.box((-H + bar, lo(sa), lo(sb)), (x1, hi(sa), hi(sb)), DARK)      # along X
            p.box((lo(sa), -H + bar, lo(sb)), (hi(sa), y1, hi(sb)), DARK)      # along Y
    # ribs, reaching 0.25: three bands on the plain faces; two margin ribs and a plate on the pictogram faces
    for face in ("+y", "-y"):
        with p.placed(on_face(face, S)):
            for z in (-0.12, 0.0, 0.12):
                short = damaged and face == "+y" and z > 0.1           # ends before the break
                p.box((-0.06 if short else -0.2, z - 0.02, 0), (0.2, z + 0.02, 0.024), METAL)
    for face in ("lid", "+x", "-x"):
        with p.placed(on_face(face, S)):
            for x in (-0.2, 0.2):
                v1 = 0.0 if damaged and x > 0 else 0.2
                p.box((x - 0.016, -0.2, 0), (x + 0.016, v1, 0.024), METAL)
            if damaged:                                        # the plate's corner is gone with the case's
                p.prism([(-0.165, -0.2), (0.165, -0.2), (0.165, 0.055), (0.03, 0.19), (-0.165, 0.19)], 0, 0.014, INK)
            else:
                p.box((-0.165, -0.2, 0), (0.165, 0.2, 0.014), INK)         # plate behind nut and word
        nut_mark(p, face, S + 0.010, cy=0.04, scale=0.85)
        label(p, face, "BOLTS", 0.06, -0.14, PALE, S + 0.010)
    if damaged:
        # the bent ends of the irons, folded in over the break
        with p.placed(cut_frame(S, BROKEN, cut)):
            for deg, reach in ((20, 0.068), (140, 0.064), (262, 0.072)):
                with p.placed(Matrix.Rotation(math.radians(deg), 4, "Z") @ Matrix.Rotation(math.radians(-9), 4, "Y")):
                    p.box((0.01, -0.02, -0.002), (reach, 0.02, 0.03), DARK)
        # rust and bare metal, big enough to read on teal
        for face, u, v, r, seed, surface in (("lid", -0.11, 0.12, 0.085, 0.5, S + 0.016), ("+x", 0.1, -0.09, 0.095, 1.7, S + 0.016),
                                             ("-x", -0.09, 0.11, 0.09, 2.4, S + 0.016), ("+y", -0.09, 0.07, 0.11, 0.9, S + 0.012),
                                             ("-y", 0.06, -0.07, 0.11, 2.9, S + 0.012), ("bottom", -0.05, 0.05, 0.12, 1.2, S)):
            dent(p, face, surface - 0.0005 * seed, u, v, r, seed, pit=METAL, edge=RUST)
        for face, u, v, length, deg, surface in (("lid", 0.05, -0.11, 0.24, 28, S + 0.018), ("+x", -0.06, 0.08, 0.22, -40, S + 0.018),
                                                 ("-x", 0.06, -0.09, 0.25, 33, S + 0.018), ("+y", 0.07, -0.08, 0.24, -30, S + 0.015),
                                                 ("-y", -0.08, 0.09, 0.2, 38, S + 0.015), ("bottom", 0.09, -0.08, 0.26, -35, S + 0.008)):
            scuff(p, face, surface, u, v, length, 0.04, deg, RUST)
        squash(p)
    return p


# ---------------------------------------------------------------- wrecked

LID_TILT = 34.0
HINGE_Y = 0.197


def sprung_lid(p, half, rgb, bumper, deco):
    """The lid, torn open about a hinge at the back and a little askew. Its highest point is put at
    exactly +0.25, which fixes the height of the tray under it; returns that height (the rim)."""
    before = set(p.bm.verts)
    m = (Matrix.Translation((0, HINGE_Y, 0)) @ Matrix.Rotation(math.radians(4), 4, "Z")
         @ Matrix.Rotation(math.radians(-LID_TILT), 4, "X"))
    with p.placed(m):
        p.box((-half, -0.45, 0), (half, 0, 0.055), rgb)
        for sx in (-1, 1):
            for y in (-0.45, -0.07):
                p.box((sx * half - 0.035 if sx > 0 else -half - 0.006, y - 0.006, -0.006),
                      (half + 0.006 if sx > 0 else -half + 0.035, y + 0.07, 0.061), bumper)
        with p.placed(Matrix.Translation((0, -0.225, 0))):
            deco(0.055)
    new = [v for v in p.bm.verts if v not in before]
    rim = H - max(v.co.z for v in new)
    for v in new:
        v.co.z += rim
    for x in (-0.14, 0.14):                                    # the hinge knuckles
        p.cylinder((x - 0.04, HINGE_Y + 0.004, rim), 0.018, 0.08, DARK, segments=8, axis="X")
    return rim


def tray(p, half, rim, rgb):
    """The lower half: floor, four walls, dark inside."""
    t = 0.028
    p.box((-half, -half, -half), (half, half, -half + 0.05), rgb)
    for x0, x1, y0, y1 in ((-half, -half + t, -half, half), (half - t, half, -half, half),
                           (-half + t, half - t, -half, -half + t), (-half + t, half - t, half - t, half)):
        p.box((x0, y0, -half + 0.05), (x1, y1, rim), rgb)
    p.box((-half + t, -half + t, -half + 0.05), (half - t, half - t, rim - 0.075), FOAM)


def bar(p, a, b, r, rgb, mat="paint"):
    rk.strut(p, a, b, r, rgb, segments=6, mat=mat)


def wire(p, pts, rgb, r=0.011):
    for a, b in zip(pts, pts[1:]):
        bar(p, a, b, r, rgb)


def case_instrument_wrecked(name):
    p = Part(name, "case")

    def top(z):
        lens_mark(p, "lid", z, scale=0.95)
        scuff(p, "lid", z, 0.1, -0.13, 0.17, 0.035, 25)

    rim = sprung_lid(p, 0.212, GRIME, ORANGE, top)
    tray(p, SHELL, rim, GRIME)
    for sx in (-1, 1):                                        # bumpers: bottom four and at the rim
        for sy in (-1, 1):
            corners_at = ((-H, -H + 0.075), (rim - 0.07, rim + 0.006))
            for z0, z1 in corners_at:
                p.box((H - 0.075 if sx > 0 else -H, H - 0.075 if sy > 0 else -H, z0),
                      (H if sx > 0 else -H + 0.075, H if sy > 0 else -H + 0.075, z1), ORANGE)
    for face in ("+x", "-x"):
        label(p, face, "INSTRUMENT", 0.04, -0.14, INK, SHELL)
    dent(p, "-y", SHELL, -0.09, -0.1, 0.09, 2.9)
    dent(p, "+x", SHELL, 0.11, -0.06, 0.07, 1.4)
    dent(p, "-x", SHELL, -0.1, -0.07, 0.075, 2.2)
    dent(p, "+y", SHELL, 0.08, -0.08, 0.09, 0.9)
    dent(p, "bottom", SHELL, -0.05, 0.06, 0.11, 1.9)
    scuff(p, "-y", SHELL, 0.08, -0.13, 0.2, 0.035, 30)

    # the eyeball on its spring, leaning out over the front
    root, eye = Vector((0.03, 0.02, rim - 0.075)), Vector((-0.065, -0.155, rim + 0.115))
    lean = Vector((0, 0, 1)).rotation_difference((eye - root).normalized()).to_matrix().to_4x4()
    length = (eye - root).length
    for k in range(6):
        z = length * k / 7 + 0.012
        with p.placed(Matrix.Translation(root) @ lean @ Matrix.Translation((0, 0, z)) @ Matrix.Rotation(math.radians(13 * (-1) ** k), 4, "Y")):
            p.torus((0, 0, 0), 0.036, 0.0095, METAL, segments=10, sides=4)
    bar(p, root, eye, 0.008, DARK)
    look = Vector((-0.25, -0.9, 0.36)).normalized()
    R = 0.082
    p.sphere(eye, R, WHITE, segments=14)
    for dist, radius, rgb in ((R - 0.012, 0.047, GLASS), (R - 0.004, 0.026, INK)):
        a = eye + look * dist
        bar(p, a, a + look * 0.011, radius, rgb)
    p.sphere(eye + look * (R + 0.008) + Vector((-0.012, 0, 0.012)), 0.0085, WHITE, segments=6)

    # loose wires over the rim, and the telltale dangling off one of them
    wire(p, [(0.09, 0.0, rim - 0.08), (0.17, -0.07, rim + 0.075), (0.238, -0.09, rim + 0.01), (0.241, -0.11, rim - 0.12)], RED)
    wire(p, [(-0.1, 0.03, rim - 0.08), (-0.18, -0.02, rim + 0.09), (-0.238, -0.04, rim + 0.012), (-0.241, 0.01, rim - 0.14)], BRASS)
    wire(p, [(0.1, 0.07, rim - 0.08), (0.12, -0.09, rim + 0.06), (0.1, -0.238, rim + 0.008), (0.115, -0.241, rim - 0.09)], colour("#3f9fd0"))
    p.box((0.09, -H + 0.001, rim - 0.135), (0.14, -0.232, rim - 0.085), RED, "glow")
    for x, y, turn in ((0.12, 0.09, 25), (-0.13, 0.1, -40)):    # broken boards poking up
        with p.placed(Matrix.Translation((x, y, rim - 0.04)) @ Matrix.Rotation(math.radians(turn), 4, "Y")):
            p.box((-0.05, -0.008, -0.05), (0.05, 0.008, 0.055), colour("#3f8a55"))
    squash(p)
    return p


def hex_bolt(p, at, axis, head, length, rgb, threads=0):
    """A bolt lying or standing: shaft along `axis` from the hex head at `at`."""
    at, d = Vector(at), Vector(axis).normalized()
    rk.strut(p, at - d * head * 0.35, at + d * head * 0.35, head, rgb, segments=6)
    rk.strut(p, at, at + d * length, head * 0.5, METAL, segments=8)
    for k in range(threads):
        c = at + d * (length * (0.45 + 0.5 * k / threads))
        rk.strut(p, c, c + d * 0.012, head * 0.62, DARK, segments=8)


def hex_nut(p, at, axis, radius, rgb):
    at, d = Vector(at), Vector(axis).normalized()
    rk.strut(p, at, at + d * radius * 0.7, radius, rgb, segments=6)
    rk.strut(p, at + d * radius * 0.5, at + d * radius * 0.78, radius * 0.45, INK, segments=8)


def case_hardware_wrecked(name):
    p = Part(name, "case")
    S = 0.228

    def top(z):
        with p.placed(Matrix.Translation((0, 0, 0))):
            p.box((-0.14, -0.17, z - 0.004), (0.14, 0.17, z + 0.012), INK)
        nut_mark(p, "lid", z + 0.01, cy=0.04, scale=0.85)
        label(p, "lid", "BOLTS", 0.06, -0.11, PALE, z + 0.012)

    rim = sprung_lid(p, 0.212, FADED, DARK, top)
    tray(p, S, rim, FADED)
    bar_w = 0.045
    for sa in (-1, 1):
        for sb in (-1, 1):
            x0, x1 = (H - bar_w, H) if sa > 0 else (-H, -H + bar_w)
            y0, y1 = (H - bar_w, H) if sb > 0 else (-H, -H + bar_w)
            p.box((x0, y0, -H), (x1, y1, rim + 0.006), DARK)                       # posts
    for s in (-1, 1):
        for z0, z1 in ((-H, -H + bar_w), (rim - 0.035, rim + 0.004)):              # bottom and rim frames
            y0, y1 = (H - bar_w, H) if s > 0 else (-H, -H + bar_w)
            p.box((-H + bar_w, y0, z0), (H - bar_w, y1, z1), DARK)
            x0, x1 = (H - bar_w, H) if s > 0 else (-H, -H + bar_w)
            p.box((x0, -H + bar_w, z0), (x1, H - bar_w, z1), DARK)
    for face in ("+y", "-y", "+x", "-x"):
        with p.placed(on_face(face, S)):
            for z in (-0.13, -0.05):
                p.box((-0.2, z - 0.018, 0), (0.2, z + 0.018, 0.022), METAL)
    dent(p, "-y", S + 0.015, 0.07, -0.08, 0.1, 2.9, pit=METAL, edge=RUST)
    dent(p, "+x", S + 0.015, -0.06, -0.09, 0.085, 1.7, pit=METAL, edge=RUST)
    dent(p, "-x", S + 0.015, 0.07, -0.08, 0.085, 2.4, pit=METAL, edge=RUST)
    dent(p, "bottom", S, -0.05, 0.05, 0.12, 1.2, pit=METAL, edge=RUST)

    # the heap: a dull filling with nuts and bolts on top, spilling over the rim
    p.box((-0.19, -0.19, rim - 0.085), (0.19, 0.17, rim - 0.025), colour("#5d646b"))
    for x, y, z, ax, rad, rgb in ((-0.13, -0.14, 0.005, (0.3, -0.2, 1), 0.048, BRASS), (-0.03, -0.17, -0.02, (0, -0.5, 1), 0.044, METAL),
                                  (-0.15, -0.02, -0.01, (0.5, 0, 1), 0.044, PALE), (-0.05, -0.06, 0.02, (-0.2, -0.3, 1), 0.052, BRASS),
                                  (0.08, -0.15, -0.015, (0.2, -0.6, 1), 0.04, RUST), (-0.11, 0.09, -0.015, (0, 0.2, 1), 0.046, METAL),
                                  (0.02, 0.06, 0.0, (0.4, 0.3, 1), 0.044, RUST), (0.13, 0.08, -0.01, (-0.3, 0, 1), 0.048, PALE),
                                  (0.02, -0.11, 0.035, (0.6, 0.2, 1), 0.036, METAL)):
        hex_nut(p, (x, y, rim + z - 0.012), ax, rad, rgb)
    hex_bolt(p, (-0.09, -0.11, rim + 0.035), (1.0, 0.45, -0.25), 0.032, 0.13, METAL, threads=2)
    hex_bolt(p, (-0.16, 0.05, rim + 0.02), (0.25, -1.0, 0.15), 0.028, 0.11, BRASS)
    hex_nut(p, (-0.16, -H + 0.022, rim - 0.11), (0, -1, 0), 0.036, BRASS)        # one caught on the outside
    # the absurdly big one, head out over the corner
    head = Vector((0.145, -0.15, rim + 0.125))
    hex_bolt(p, head, (-0.62, 0.55, -0.56), 0.087, 0.25, BRASS, threads=4)
    squash(p)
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

def export_states(out, name, makers):
    """One .glb with a root node per condition state, each checked as a case of its own."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    col = rk.kit.fresh_collection()
    for state, make in makers:
        part = make(state)
        obj = part.build(col)
        report = rk.kit.check(obj, part, (-0.25, -0.25, 0.25, 0.25))
        print(f"CITY {name} {state}: {report['triangles']} triangles")
        for problem in report["problems"]:
            print(f"  PROBLEM {name} {state}: {problem}")
    bpy.ops.object.select_all(action="SELECT")
    path = f"{out}/{name}.glb"
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=True,
                              export_extras=True, export_yup=True, export_vertex_color="NAME",
                              export_vertex_color_name="Col", export_all_vertex_colors=False)
    print("wrote", path)


rk.kit.run(MODELS, "content/home_run/cases")
OUT = sys.argv[sys.argv.index("--out") + 1] if "--out" in sys.argv else "content/home_run/cases"
export_states(OUT, "case_instrument_states", (
    ("state_intact", lambda n: case_instrument(False, n)),
    ("state_battered", lambda n: case_instrument(True, n)),
    ("state_wrecked", case_instrument_wrecked)))
export_states(OUT, "case_hardware_states", (
    ("state_intact", lambda n: case_hardware(False, n)),
    ("state_battered", lambda n: case_hardware(True, n)),
    ("state_wrecked", case_hardware_wrecked)))
