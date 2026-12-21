"""Drip Rock dispatch yard (#351, round #349): one enormous cargo hoist over a busy freight stop.

Pieces (each its own .glb so the app can place and cull them): pad (painted pad ring and walking
routes), hoist, workshops, counter, shed, apron, beacon. `layout.json` says where each goes in the
place frame of `drip_rock` (metres east, north, up from the centre of pad `main`; a piece with turn 0
faces south) and carries the colliders and anchors.

    blender -b --python-exit-code 1 -P art/home_run/port.py -- --out content/home_run/port [--renders DIR]

Composition (chosen from two studies, see port_study.py): the ship parks nose west with its ramp
east. East of the pad a column of buildings (counter, shed) lines a covered pedestrian street that
runs north under the workshop canopy to a barrier; the hoist stands behind, its arm reaching west
over the service apron to the north-east, whose service lane leaves east under a split-arch gate.
The home beacon (a tall split arch) stands south of the pad.
"""

import json
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.modules.pop("yardkit", None)
import yardkit as yk  # noqa: E402
from yardkit import (ASPHALT, BLUE, CONCRETE, DARK, GLASS_DARK, PALE, PALE_D, RUST, STEEL, TAN, TEAL,  # noqa: E402
                     TEAL_D, TEAL_L, WARM, WHITE, Part, beam, box_yaw, crate, split_arch, text)

COLL = []           # real blockers, place frame: filled while the pieces are built
ORIGINS = {
    "pad": (0.0, 0.0),
    "hoist": (40.0, 14.0),
    "workshops": (44.0, -2.0),
    "counter": (22.0, -10.0),
    "shed": (22.0, 1.5),
    "apron": (44.0, 28.0),
    "beacon": (8.0, -38.0),
}
# World rectangle each piece may fill (x0, y0, x1, y1): the check keeps the model inside.
WORLD_BOX = {
    "pad": (-16.5, -16.5, 30, 16.5),
    "hoist": (11, 8, 71, 20),
    "workshops": (24, -24, 60, 23),
    "counter": (16.5, -14.5, 27, -5.5),
    "shed": (16.5, -4.5, 27, 7.5),
    "apron": (9, 10, 82, 46),
    "beacon": (-8, -45, 24, -31),
}


def blk(p, x0, y0, x1, y1, z0, z1, rgb, mat="paint", solid=False):
    p.box((x0, y0, z0), (x1, y1, z1), rgb, mat)
    if solid:
        COLL.append({"centre": [round((x0 + x1) / 2, 3), round((y0 + y1) / 2, 3), round((z0 + z1) / 2, 3)],
                     "half": [round((x1 - x0) / 2, 3), round((y1 - y0) / 2, 3), round((z1 - z0) / 2, 3)], "turn_deg": 0.0})


def box_m(p, centre, size, rot, rgb, mat="paint"):
    m = Matrix.Translation(centre) @ rot @ Matrix.Diagonal((*size, 1))
    import bmesh
    res = bmesh.ops.create_cube(p.bm, size=1.0, matrix=m)
    p._paint({f for v in res["verts"] for f in v.link_faces}, rgb, mat)


def wins(p, face, plane, a0, a1, z0, z1, cols, rows, seed=0, w_frac=0.6, h_frac=0.55):
    """A grid of dark window panes on a wall; every third one is lit with work light."""
    cw, rh = (a1 - a0) / cols, (z1 - z0) / rows
    for i in range(cols):
        for j in range(rows):
            lit = (i * 5 + j * 3 + seed) % 3 == 0
            ac, zc = a0 + (i + 0.5) * cw, z0 + (j + 0.5) * rh
            w, h = cw * w_frac, rh * h_frac
            n0, n1 = {"W": (plane - 0.12, plane + 0.03), "E": (plane - 0.03, plane + 0.12),
                      "S": (plane - 0.12, plane + 0.03), "N": (plane - 0.03, plane + 0.12)}[face]
            rgb, mat = (WARM, "glow") if lit else (GLASS_DARK, "glass")
            if face in "WE":
                p.box((n0, ac - w / 2, zc - h / 2), (n1, ac + w / 2, zc + h / 2), rgb, mat)
            else:
                p.box((ac - w / 2, n0, zc - h / 2), (ac + w / 2, n1, zc + h / 2), rgb, mat)


def ac_unit(p, x, y, z, w=1.6, d=1.2, h=0.9):
    blk(p, x - w / 2, y - d / 2, x + w / 2, y + d / 2, z, z + h, STEEL)
    p.cylinder((x, y, z + h), min(w, d) * 0.32, 0.18, DARK, segments=10)


def tank(p, x, y, z, r, h, rgb):
    p.cylinder((x, y, z + 0.6), r, h, rgb, segments=14)
    for dx, dy in ((-r * 0.6, -r * 0.6), (r * 0.6, -r * 0.6), (-r * 0.6, r * 0.6), (r * 0.6, r * 0.6)):
        blk(p, x + dx - 0.12, y + dy - 0.12, x + dx + 0.12, y + dy + 0.12, z, z + 0.6, TEAL_D)
    p.dome((x, y, z + 0.3 + h), r, rgb, segments=14, squash=0.4)


def railing(p, x0, y0, x1, y1, z, h=1.0, rgb=TEAL_D):
    """Post and rail along a straight run (axis-aligned)."""
    n = max(2, int(math.hypot(x1 - x0, y1 - y0) / 1.5) + 1)
    for i in range(n):
        t = i / (n - 1)
        x, y = x0 + (x1 - x0) * t, y0 + (y1 - y0) * t
        p.box((x - 0.045, y - 0.045, z), (x + 0.045, y + 0.045, z + h), rgb)
    p.box((min(x0, x1) - 0.03, min(y0, y1) - 0.03, z + h - 0.05), (max(x0, x1) + 0.03, max(y0, y1) + 0.03, z + h + 0.03), rgb)


def local(name):
    ox, oy = ORIGINS[name]
    return Matrix.Translation((-ox, -oy, 0))


def footprint(name):
    ox, oy = ORIGINS[name]
    x0, y0, x1, y1 = WORLD_BOX[name]
    return (x0 - ox, y0 - oy, x1 - ox, y1 - oy)


# ------------------------------------------------------------------ pad: ring, walking routes

def mk_pad():
    p = Part("port_pad", "yard")
    with p.placed(local("pad")):
        ring = [(14.65 * math.cos(2 * math.pi * i / 64), 14.65 * math.sin(2 * math.pi * i / 64)) for i in range(64)]
        p.ribbon(ring, -0.3, 0.3, 0.0, 0.035, PALE, closed=True)
        # Warm ticks on the four compass points, flush lights the ship can find at dusk.
        for a in range(0, 360, 90):
            c, s = math.cos(math.radians(a)), math.sin(math.radians(a))
            p.prism([(13.2 * c - 0.35 * s, 13.2 * s + 0.35 * c), (14.0 * c - 0.35 * s, 14.0 * s + 0.35 * c),
                     (14.0 * c + 0.35 * s, 14.0 * s - 0.35 * c), (13.2 * c + 0.35 * s, 13.2 * s - 0.35 * c)],
                    0.0, 0.05, WARM, "glow")
        # Pedestrian routes: dashed warm line from the ramp end to the shed front and to the counter.
        def dashes(pts, step=1.6, length=0.8):
            for (xa, ya), (xb, yb) in zip(pts, pts[1:]):
                d = math.hypot(xb - xa, yb - ya)
                ux, uy = (xb - xa) / d, (yb - ya) / d
                t = 0.0
                while t + length <= d:
                    cx, cy = xa + ux * (t + length / 2), ya + uy * (t + length / 2)
                    yaw = math.degrees(math.atan2(uy, ux))
                    box_yaw(p, (cx, cy, 0.0175), (length, 0.22, 0.035), yaw, WARM)
                    t += step
        dashes([(7.4, 0.0), (11.0, 0.0), (15.2, 3.4)])
        dashes([(7.4, 0.0), (11.0, -3.0), (14.0, -7.6), (19.6, -10.2)])
        # Case spots: four painted corners each, kept clear (loose cases appear here).
        for cx, cy in ((15.6, 4.5), (14.0, -9.0)):
            for dx, dy in ((-1, -1), (1, -1), (-1, 1), (1, 1)):
                p.box((cx + dx * 0.8 - (0.4 if dx > 0 else 0), cy + dy * 0.8 - 0.05, 0), (cx + dx * 0.8 + (0 if dx > 0 else 0.4), cy + dy * 0.8 + 0.05, 0.03), WHITE)
                p.box((cx + dx * 0.8 - 0.05, cy + dy * 0.8 - (0.4 if dy > 0 else 0), 0), (cx + dx * 0.8 + 0.05, cy + dy * 0.8 + (0 if dy > 0 else 0.4), 0.036), WHITE)
    return p


# ------------------------------------------------------------------ hoist

def mk_hoist():
    """Mast 42 m, arm top at 43.6 m from x 12 to 70: the landmark, taller and broader than anything else."""
    p = Part("port_hoist", "yard")
    top = 41.6                      # underside of the arm girder
    with p.placed(local("hoist")):
        blk(p, 35.5, 9.5, 44.5, 18.5, 0, 0.9, CONCRETE, solid=True)
        legs = [(37.2, 11.2), (42.8, 11.2), (37.2, 16.8), (42.8, 16.8)]
        for x, y in legs:
            blk(p, x - 0.75, y - 0.75, x + 0.75, y + 0.75, 0.9, top, TEAL)
        for z in (14.0, 28.0):
            blk(p, 36.0, 10.0, 44.0, 18.0, z, z + 0.45, PALE_D)
            for x in (36.0, 44.0):
                p.box((x - 0.05, 10.0, z + 0.45), (x + 0.05, 18.0, z + 1.4), TEAL_D)
        z_levels = (0.9, 14.4, 28.4, top - 0.5)
        for z0, z1 in zip(z_levels, z_levels[1:]):
            for sy in (10.9, 17.1):
                beam(p, (37.2, sy, z0), (42.8, sy, z1), 0.35, 0.35, TEAL_D)
                beam(p, (42.8, sy, z0), (37.2, sy, z1), 0.35, 0.35, TEAL_D)
            for sx in (36.9, 43.1):
                beam(p, (sx, 11.2, z0), (sx, 16.8, z1), 0.35, 0.35, TEAL_D)
                beam(p, (sx, 16.8, z0), (sx, 11.2, z1), 0.35, 0.35, TEAL_D)
        # The motif at the mast foot: a split arch the street ends in.
        split_arch(p, 40.0, 9.8, 0.9, 7.2, 8.0, 1.0, 0.8, "X", TEAL_L, gap=0.7, step=0.5)
        # Operator cab on the west face.
        blk(p, 33.2, 12.0, 36.4, 16.0, 31.0, 35.0, PALE)
        blk(p, 33.0, 11.8, 36.4, 16.2, 30.7, 31.0, TEAL)
        blk(p, 33.0, 11.8, 36.4, 16.2, 35.0, 35.3, TEAL)
        p.box((33.1, 12.4, 32.2), (33.25, 15.6, 34.2), GLASS_DARK, "glass")
        p.box((33.1, 12.4, 31.5), (33.25, 15.6, 32.2), WARM, "glow")
        beam(p, (36.4, 14.0, 30.8), (37.2, 14.0, 30.8), 0.3, 0.3, TEAL_D)
        # Arm: broad box girder from a tip over the apron, across the mast, over the workshop roofs.
        blk(p, 12, 11.8, 70, 16.2, top, top + 2.0, TEAL)
        blk(p, 12, 11.6, 70, 16.4, top + 2.0, top + 2.2, PALE_D)
        blk(p, 14, 13.2, 68, 14.8, top - 2.6, top - 1.7, TEAL_D)
        xs = [14 + 4 * i for i in range(15)]
        for x in xs:
            beam(p, (x, 12.2, top), (x, 14.0, top - 2.3), 0.3, 0.3, TEAL_D)
            beam(p, (x, 15.8, top), (x, 14.0, top - 2.3), 0.3, 0.3, TEAL_D)
        for x0, x1 in zip(xs, xs[1:]):
            beam(p, (x0, 14.0, top - 2.3), (x1, 14.0, top), 0.25, 0.25, STEEL)
        blk(p, 11.8, 11.7, 13.0, 16.3, top - 2.6, top + 1.9, TEAL_D)  # tip cap
        # Visible supports: struts from the mast to the arm on both sides.
        for sy, my in ((12.2, 11.2), (15.8, 16.8)):
            beam(p, (37.2, my, 29.0), (21.0, sy, top + 0.2), 0.6, 0.6, TEAL_D)
            beam(p, (42.8, my, 29.0), (59.0, sy, top + 0.2), 0.6, 0.6, TEAL_D)
        for z0, z1, inset, rgb in ((top - 3.4, top - 2.2, 0.0, PALE_D), (top - 2.2, top - 1.1, 0.3, DARK), (top - 1.1, top, 0.0, PALE_D)):
            blk(p, 63 + inset, 12.0 + inset, 70 - inset, 16.0 - inset, z0, z1, rgb)
        text(p, "DRIP ROCK", (31.0, 11.8, top + 0.12), 0.25, "S", PALE, depth=0.08)
        # Trolley, cables, hook block, slings and the parcel waiting to land on the cart.
        blk(p, 18.6, 12.9, 22.0, 15.1, top - 4.2, top - 2.6, DARK)
        for yy in (13.55, 14.45):
            beam(p, (20.3, yy, top - 4.1), (20.3, yy, 10.0), 0.12, 0.12, STEEL)
        blk(p, 19.7, 13.4, 20.9, 14.6, 8.6, 10.0, DARK)
        cx0, cx1, cy0, cy1, cz0, cz1 = 17.9, 22.5, 12.9, 15.1, 3.2, 5.6
        for x, y in ((cx0 + 0.1, cy0 + 0.1), (cx1 - 0.1, cy0 + 0.1), (cx0 + 0.1, cy1 - 0.1), (cx1 - 0.1, cy1 - 0.1)):
            beam(p, (20.3, 14.0, 8.7), (x, y, cz1), 0.1, 0.1, STEEL)
        blk(p, cx0, cy0, cx1, cy1, cz0, cz1, PALE)
        for xa, xb in ((cx0 - 0.05, cx0 + 0.25), (cx1 - 0.25, cx1 + 0.05)):
            blk(p, xa, cy0 - 0.05, xb, cy1 + 0.05, cz0 - 0.05, cz1 + 0.05, TEAL_D)
        blk(p, cx0 + 1.2, cy0 - 0.03, cx0 + 3.4, cy0 + 0.02, cz0 + 0.4, cz1 - 0.4, BLUE)
        # Work lights under the arm and on the mast platforms, a strobe on top.
        for x in (26, 33, 50, 57, 64):
            blk(p, x - 0.4, 13.6, x + 0.4, 14.4, top - 2.85, top - 2.6, WARM, "glow")
        for z in (13.75, 27.75):
            for x, y in ((36.5, 10.5), (43.5, 10.5), (36.5, 17.5), (43.5, 17.5)):
                blk(p, x - 0.3, y - 0.3, x + 0.3, y + 0.3, z, z + 0.25, WARM, "glow")
        blk(p, 40.0, 13.8, 40.3, 14.1, top + 2.2, top + 4.8, DARK)
        blk(p, 39.8, 13.6, 40.5, 14.3, top + 4.6, top + 5.3, WARM, "glow")
    return p


# ------------------------------------------------------------------ workshops

def mk_workshops():
    p = Part("port_workshops", "yard")
    with p.placed(local("workshops")):
        # W1: three floors, the middle one wide, the top one set back.
        blk(p, 31.5, -14, 44, -1, 0, 4.2, PALE_D, solid=True)
        blk(p, 30, -14, 44, -1, 4.2, 8.7, PALE)
        blk(p, 31, -13.5, 43, -1.5, 8.7, 12.4, PALE)
        blk(p, 29.9, -14.1, 44.1, -0.9, 8.55, 8.85, TEAL)       # band between the floors
        blk(p, 30.8, -13.7, 43.2, -1.3, 12.4, 12.75, TEAL)
        for yc in (-11.5, -7.5, -3.5):                   # roller doors under the canopy
            p.box((31.3, yc - 1.2, 0.0), (31.55, yc + 1.2, 3.1), DARK)
            p.box((31.25, yc - 1.4, 3.1), (31.55, yc + 1.4, 3.35), WARM, "glow")
        wins(p, "W", 30.0, -13.4, -1.6, 4.9, 8.4, 5, 1, seed=1, w_frac=0.7, h_frac=0.7)
        wins(p, "W", 31.0, -13.0, -2.0, 9.3, 12.0, 4, 1, seed=2, w_frac=0.65, h_frac=0.65)
        wins(p, "S", -14.0, 30.6, 33.0, 4.9, 8.4, 1, 1, seed=0)
        wins(p, "S", -14.0, 36.2, 43.4, 4.9, 8.4, 3, 1, seed=1)
        ac_unit(p, 34.0, -9.0, 12.75)
        ac_unit(p, 36.8, -9.0, 12.75, 1.2, 1.2, 1.2)
        tank(p, 40.0, -4.5, 12.75, 1.5, 2.2, TAN)
        blk(p, 33.0, -5.0, 36.0, -2.4, 12.75, 14.6, PALE_D)   # stair hut
        # W3: two floors with a sawtooth roof, west face under the canopy.
        blk(p, 31.5, 1, 42, 10, 0, 4.2, PALE_D, solid=True)
        blk(p, 30, 1, 42, 10, 4.2, 8.2, PALE)
        blk(p, 29.9, 0.9, 42.1, 10.1, 8.05, 8.35, TEAL)
        for yc in (3.5, 6.0, 8.5):
            p.box((31.3, yc - 1.0, 0.0), (31.55, yc + 1.0, 2.8), DARK)
        p.box((31.25, 2.4, 3.1), (31.55, 9.6, 3.35), WARM, "glow")
        wins(p, "W", 30.0, 1.4, 9.6, 4.9, 7.8, 4, 1, seed=3, w_frac=0.7, h_frac=0.7)
        teeth = [(1.0, 8.35), (10.0, 8.35), (10.0, 9.9), (7.0, 8.7), (7.0, 9.9), (4.0, 8.7), (4.0, 9.9), (1.0, 8.7)]
        p.prism(teeth, 30.4, 41.6, TEAL, plane="YZ")
        for yf in (4.0, 7.0, 10.0):
            p.box((30.9, yf - 0.02, 8.9), (41.1, yf + 0.05, 9.7), WARM, "glow")
        # W2: the tall block; upper loading hatches face the hoist, a split arch frames the main door.
        blk(p, 44, -10, 58, 5, 0, 16.2, PALE, solid=True)
        blk(p, 43.8, -10.2, 58.2, 5.2, 16.2, 16.55, TEAL)
        for zb in (4.6, 8.4, 12.2):
            blk(p, 43.9, -10.1, 58.1, 5.1, zb, zb + 0.25, TEAL)
        blk(p, 47, -6, 55, 2, 16.55, 19.0, PALE_D)
        blk(p, 46.8, -6.2, 55.2, 2.2, 19.0, 19.3, TEAL)
        blk(p, 44, 5, 58, 19, 0, 22.0, PALE, solid=True)          # north half rises under the arm
        blk(p, 43.8, 4.8, 58.2, 19.2, 22.0, 22.35, TEAL)
        for zb in (6.4, 10.4, 14.4, 18.4):
            blk(p, 43.9, 5.1, 58.1, 19.1, zb, zb + 0.25, TEAL)
        blk(p, 46, 7, 56, 17, 22.35, 24.2, PALE_D)
        blk(p, 45.8, 6.8, 56.2, 17.2, 24.2, 24.5, TEAL)
        wins(p, "E", 58.0, 5.4, 18.6, 3.0, 21.2, 4, 5, seed=2)
        wins(p, "W", 44.0, 5.4, 18.6, 12.0, 21.2, 4, 3, seed=1)
        wins(p, "E", 58.0, -9.2, 4.2, 4.9, 15.4, 4, 3, seed=1)
        wins(p, "S", -10.0, 45.0, 57.0, 12.8, 15.6, 5, 1, seed=2)
        for zc, xs in ((8.4, (47.0, 52.0)), (12.2, (49.0,)), (16.4, (46.5, 52.5))):   # hatches onto the gantry platforms
            for x in xs:
                p.box((x, 19.0, zc), (x + 2.6, 19.12, zc + 2.6), WARM, "glow")
                p.box((x - 0.15, 19.0, zc - 0.1), (x + 2.75, 19.2, zc), DARK)
        for zp, xa, xb in ((8.2, 46.5, 55.5), (12.0, 47.5, 54.5), (16.2, 45.5, 56.5)):
            blk(p, xa, 19.0, xb, 21.2, zp, zp + 0.22, TEAL)
            railing(p, xa, 21.2, xb, 21.2, zp + 0.22)
            for x in (xa + 0.3, xb - 0.3):
                beam(p, (x, 19.1, zp - 2.4), (x, 21.0, zp), 0.22, 0.22, TEAL_D)
        split_arch(p, 51.0, -10.5, 0.0, 7.2, 5.6, 0.7, 0.7, "X", TEAL_L, gap=0.5, step=0.4)
        p.box((47.8, -10.02, 0.0), (54.2, -10.2, 4.6), DARK)    # roller door in the arch
        p.box((47.8, -10.2, 4.1), (54.2, -10.26, 4.5), WARM, "glow")
        ac_unit(p, 49.5, -3.0, 19.3)
        tank(p, 53.5, -1.0, 19.3, 1.1, 1.8, PALE_D)
        p.cylinder((50.5, 0.5, 16.55), 0.35, 2.6, STEEL, segments=8)
        # Covered street: canopy along the west faces of W1 and W3, posts outside the shed's reach.
        blk(p, 26.0, -14.0, 31.5, 11.0, 3.9, 4.15, PALE_D)
        blk(p, 25.9, -14.1, 26.2, 11.1, 3.8, 4.25, TEAL)
        for xs in (27.2, 29.0):
            for y0, y1 in ((-13.4, -4.4), (-3.4, 6.4), (7.4, 10.4)):
                p.box((xs - 0.2, y0, 3.82), (xs + 0.2, y1, 3.9), WARM, "glow")
        for y in (-12.5, -9.0, -5.5, 8.5, 10.5):
            blk(p, 26.05, y - 0.15, 26.35, y + 0.15, 0.0, 3.8, TEAL, solid=True)
        # W4: the closed canteen, a pale drum under a teal dome, shutter down.
        p.rounded_box((30, -23, 0), (38, -15.5, 3.6), 1.6, PALE)
        p.dome((34, -19.25, 3.6), 3.5, TEAL, squash=0.55, segments=20)
        blk(p, 29.85, -22.2, 30.0, -16.3, 0.0, 2.7, PALE_D)
        for k in range(9):
            p.box((29.82, -22.3, 0.15 + k * 0.3), (29.88, -16.2, 0.28 + k * 0.3), STEEL)
        blk(p, 29.6, -22.6, 29.85, -15.9, 2.7, 3.05, TEAL)
        text(p, "CANTEEN", (29.85, -19.25, 2.75), 0.06, "W", DARK, depth=0.03)
        text(p, "CLOSED", (29.85, -19.25, 1.0), 0.08, "W", WHITE, depth=0.02)
        # Return chute on W1's south face with the oversized parcel wedged in it.
        blk(p, 33.2, -14.12, 35.8, -14.0, 5.6, 7.9, DARK)
        floor_poly = [(-14.0, 6.0), (-17.5, 1.0), (-17.5, 1.25), (-14.0, 6.25)]
        p.prism(floor_poly, 33.4, 35.6, TEAL_D, plane="YZ")
        for xa in (33.4, 35.35):
            p.prism([(-14.0, 6.0), (-17.5, 1.0), (-17.5, 2.1), (-14.0, 7.2)], xa, xa + 0.25, TEAL, plane="YZ")
        blk(p, 32.8, -19.4, 36.2, -17.5, 0, 1.5, TEAL_D, solid=True)
        phi = math.atan2(5.0, 3.5)
        rot = Matrix.Rotation(phi, 4, "X")
        c = Vector((34.5, -15.0, 4.5)) + Vector((0, -math.sin(phi), math.cos(phi))) * 1.25
        box_m(p, c, (3.6, 3.0, 2.4), rot, TAN)
        for off in (-0.7, 0.8):
            box_m(p, c + rot @ Vector((0, off, 0)), (3.66, 0.35, 2.46), rot, BLUE)
        box_m(p, c + rot @ Vector((0.5, 0.2, 1.22)), (1.2, 0.9, 0.06), rot, WHITE)
    return p


# ------------------------------------------------------------------ counter

def mk_counter():
    p = Part("port_counter", "yard")
    with p.placed(local("counter")):
        blk(p, 17.9, -13.6, 26.1, -6.4, 0, 0.06, CONCRETE)
        blk(p, 19.5, -12.1, 24.5, -10.7, 0.06, 0.1, WARM)  # not a floor lamp: a warm standing mat
        # Back wall with the order board, short east wall, counter slab.
        blk(p, 18, -13.5, 26, -13.2, 0.06, 3.4, PALE, solid=True)
        blk(p, 17.95, -13.52, 26.05, -13.18, 0.06, 0.8, TEAL_D)
        blk(p, 25.7, -13.2, 25.95, -9.8, 0.06, 3.4, PALE, solid=True)
        blk(p, 19.2, -13.2, 24.8, -12.2, 0.06, 1.1, PALE_D, solid=True)
        blk(p, 19.1, -13.3, 24.9, -12.1, 1.1, 1.22, TEAL)
        # Order board mount: 1.6 x 1.0 m flat rectangle centred at (22, -13.2), z 1.9, facing north.
        p.box((21.1, -13.2, 1.3), (22.9, -13.15, 2.5), TEAL_D)
        p.box((21.2, -13.15, 1.4), (22.8, -13.12, 2.4), DARK)
        p.anchor("desk", (22.0, -11.4, 0.1), kind="desk")
        p.anchor("screen_mount", (22.0, -13.12, 1.9), kind="screen_mount", size=[1.6, 1.0])
        # Pigeonholes and a warm lamp on the east wall, a stool at the desk.
        for k in range(4):
            blk(p, 25.35, -12.9 + k * 0.7, 25.7, -12.4 + k * 0.7, 1.4, 1.9, TEAL_D)
            p.box((25.3, -12.85 + k * 0.7, 1.45), (25.4, -12.45 + k * 0.7, 1.85), WARM if k % 2 == 0 else BLUE, "glow")
        p.cylinder((19.7, -11.6, 0.06), 0.28, 0.55, STEEL, segments=10)
        # Awning: sloped roof, teal posts, warm strip under it, split arch frame and the sign.
        p.prism([(-13.9, 3.2), (-6.1, 3.7), (-6.1, 3.9), (-13.9, 3.4)], 17.7, 26.3, PALE, plane="YZ")
        blk(p, 17.6, -14.0, 26.4, -13.85, 3.4, 3.62, TEAL)
        blk(p, 17.6, -6.2, 26.4, -6.0, 3.7, 3.92, TEAL)
        for x, y in ((17.9, -6.5), (17.9, -13.5), (26.0, -6.5)):
            blk(p, x - 0.15, y - 0.15, x + 0.15, y + 0.15, 0.06, 3.7, TEAL, solid=True)
        for xs in (19.5, 22.0, 24.5):
            p.box((xs - 0.2, -12.9, 3.15), (xs + 0.2, -7.1, 3.2), WARM, "glow")
        split_arch(p, 22.0, -6.3, 0.06, 7.0, 3.5, 0.45, 0.45, "X", TEAL_L, gap=0.45, step=0.3)
        blk(p, 18.2, -6.4, 25.8, -6.15, 3.85, 5.5, TEAL)
        blk(p, 18.1, -6.45, 25.9, -6.35, 3.95, 4.1, PALE)
        text(p, "DISPATCH", (22.0, -6.45, 4.35), 0.14, "S", WARM, "glow", depth=0.05)
        # Things on the counter: stamp, ledger, a parcel scale.
        blk(p, 20.0, -12.9, 20.6, -12.4, 1.22, 1.5, DARK)
        blk(p, 22.8, -12.9, 23.8, -12.4, 1.22, 1.3, PALE)
        blk(p, 24.0, -12.9, 24.6, -12.4, 1.22, 1.45, STEEL)
    return p


# ------------------------------------------------------------------ shed

def mk_shed():
    p = Part("port_shed", "yard")
    with p.placed(local("shed")):
        blk(p, 18, -4, 26, 7, 0, 0.06, CONCRETE)
        # Back (east) wall, north and south walls, open towards the pad.
        blk(p, 25.5, -3.7, 25.8, 6.7, 0.06, 4.0, PALE, solid=True)
        p.box((25.8, 0.0, 0.06), (25.85, 2.2, 2.6), DARK)    # side door onto the street
        blk(p, 18, 6.7, 25.8, 7, 0.06, 4.6, PALE_D, solid=True)
        blk(p, 18, -4, 21, -3.7, 0.06, 4.6, PALE_D, solid=True)   # south wall with a window gap
        blk(p, 24, -4, 25.8, -3.7, 0.06, 4.6, PALE_D, solid=True)
        p.box((21, -3.9, 1.2), (24, -3.8, 3.2), WARM, "glow")
        blk(p, 21, -4, 24, -3.7, 0.06, 1.2, PALE_D, solid=True)
        blk(p, 21, -4, 24, -3.7, 3.2, 4.6, PALE_D)
        # Roof: slopes down to the street, deep eave over the pad side.
        p.prism([(-4.0, 4.9), (7.0, 4.9), (7.0, 5.1), (-4.0, 5.1)], 17.2, 26.2, TEAL, plane="YZ")
        blk(p, 17.2, -4.2, 26.2, 7.2, 4.6, 4.9, TEAL_D)
        blk(p, 17.1, -4.3, 17.4, 7.3, 4.9, 5.4, PALE)
        # Entrance on the west face: split arch frame, LOADING sign.
        for y in (-3.7, 6.7):
            blk(p, 17.7, y - 0.15, 18.0, y + 0.15, 0.06, 4.6, TEAL, solid=True)
        split_arch(p, 17.85, 1.5, 0.06, 9.6, 4.5, 0.7, 0.5, "Y", TEAL_L, gap=0.5, step=0.4)
        blk(p, 17.4, -1.6, 17.7, 4.6, 5.0, 6.4, TEAL)
        text(p, "LOADING", (17.4, 1.5, 5.3), 0.15, "W", WARM, "glow", depth=0.05)
        # Racks along the north and east walls with stacked cases, pallets in the middle.
        for k in range(4):
            y = -2.8 + k * 2.2
            for x, ysz in ((25.0, 0.0),):
                blk(p, x - 0.3, y - 0.05, x + 0.4, y + 0.05, 0.06, 2.9, TEAL_D, solid=(k == 1))
            for z in (0.4, 1.4, 2.4):
                blk(p, 24.2, y - 0.02, 25.45, y + 2.0, z, z + 0.08, TEAL)
        for yc, zc, rgb in ((-2.0, 0.48, TAN), (-1.9, 1.48, RUST), (0.2, 0.48, PALE), (0.4, 1.48, TAN), (2.2, 2.48, PALE),
                            (2.3, 0.48, RUST), (4.5, 1.48, TAN), (4.4, 0.48, PALE_D)):
            crate(p, 24.8, yc, zc, 0.9, 1.1, 0.8, rgb, band=TEAL_D)
        blk(p, 19.0, 5.2, 24.0, 5.5, 0.06, 2.4, TEAL_D, solid=True)  # north rack
        for k in range(5):
            crate(p, 19.7 + k * 1.0, 5.55, 0.06 + (0.65 if k % 2 else 0), 0.8, 0.5, 0.6, (TAN, PALE, RUST, PALE_D, TAN)[k], band=TEAL_D)
        blk(p, 20.0, -2.0, 22.4, -0.6, 0.06, 0.24, DARK)   # pallets
        crate(p, 21.2, -1.3, 0.24, 1.5, 1.0, 1.2, TAN, yaw=8, band=BLUE)
        blk(p, 20.5, 2.4, 22.5, 3.8, 0.06, 0.24, DARK)
        crate(p, 21.5, 3.1, 0.24, 1.4, 1.0, 0.9, RUST, yaw=-6, band=TEAL_D)
        # Warm work lights under the roof and a ledger post.
        for y in (-2.0, 1.5, 5.0):
            blk(p, 20.0, y - 0.25, 23.0, y + 0.25, 4.5, 4.6, WARM, "glow")
        p.box((18.6, 6.4, 1.0), (19.4, 6.7, 2.0), WARM, "glow")
    return p


# ------------------------------------------------------------------ apron

def mk_apron():
    p = Part("port_apron", "yard")
    with p.placed(local("apron")):
        blk(p, 12, 12, 60, 42, 0, 0.06, CONCRETE)
        blk(p, 12, 22, 80, 28, 0.06, 0.09, ASPHALT)
        for y in (22.0, 27.9):
            blk(p, 12, y, 80, y + 0.1, 0.09, 0.11, WHITE)
        # Lane chevrons pointing east, the way out.
        for x in range(16, 60, 7):
            p.prism([(x, 24.2), (x + 1.2, 24.2), (x + 2.2, 25.0), (x + 1.2, 25.8), (x, 25.8), (x + 1.0, 25.0)], 0.09, 0.115, WARM)
        text(p, "SERVICE", (30.0, 31.2, 0.06), 0.4, "U", WHITE, depth=0.04)
        # Bays along the north edge of the lane, pale outlines.
        for x0 in (14.0, 22.0, 30.0, 38.0):
            blk(p, x0, 35.0, x0 + 6.0, 35.1, 0.06, 0.08, WHITE)
            blk(p, x0, 35.1, x0 + 0.1, 40.0, 0.06, 0.08, WHITE)
        blk(p, 44.0, 35.1, 44.1, 40.0, 0.06, 0.08, WHITE)
        # Hoist tracks: two rails under the arm from the mast towards the hook, with sleepers.
        for yy in (13.2, 14.8):
            blk(p, 14, yy - 0.07, 35, yy + 0.07, 0.06, 0.17, STEEL)
        for x in [14.5 + 1.5 * k for k in range(13)]:
            blk(p, x, 12.7, x + 0.3, 15.3, 0.06, 0.12, DARK)
        blk(p, 18.9, 12.9, 21.7, 15.1, 0.17, 0.5, TEAL_D, solid=True)    # rail cart
        blk(p, 19.0, 13.0, 21.6, 15.0, 0.5, 0.58, DARK)
        # Barrier between the pedestrian street and the service area; gate gap at the west end.
        for x0, x1 in ((17.0, 23.0), (24.0, 31.0)):
            blk(p, x0, 11.9, x1, 12.1, 0.55, 0.75, TEAL, solid=False)
            for x in [x0 + 0.5 + 1.8 * k for k in range(int((x1 - x0) / 1.8) + 1)]:
                if x < x1:
                    blk(p, x - 0.08, 11.85, x + 0.08, 12.15, 0.0, 1.0, TEAL_D)
            COLL.append({"centre": [round((x0 + x1) / 2, 3), 12.0, 0.5], "half": [round((x1 - x0) / 2, 3), 0.15, 0.5], "turn_deg": 0.0})
            for k in range(int((x1 - x0) / 1.0)):
                blk(p, x0 + 0.2 + k * 1.0, 11.88, x0 + 0.6 + k * 1.0, 12.12, 0.56, 0.74, WHITE)
        # Freight stacks: containers two high, one turned.
        stacks = [(49.0, 36.0, 0.0, 0), (49.0, 36.0, 2.6, 1), (55.0, 36.0, 0.0, 2), (49.0, 40.0, 0.0, 3), (55.2, 40.0, 0.0, 1),
                  (55.2, 40.0, 2.6, 0), (52.0, 32.2, 0.0, 2)]
        cols = (TEAL, PALE, RUST, TEAL_L)
        for x, y, z, k in stacks:
            yaw = 14.0 if (x, y, z) == (52.0, 32.2, 0.0) else 0.0
            box_yaw(p, (x, y, z + 1.3), (5.8, 2.4, 2.6), yaw, cols[k])
            ex, ey = x + 2.9 * math.cos(math.radians(yaw)), y + 2.9 * math.sin(math.radians(yaw))
            box_yaw(p, (ex, ey, z + 1.2), (0.1, 2.0, 2.2), yaw, DARK)
        for x, y, hz in ((49.0, 36.0, 2.7), (55.0, 36.0, 1.3), (49.0, 40.0, 1.3), (55.2, 40.0, 2.7)):
            COLL.append({"centre": [x, y, hz], "half": [2.9, 1.2, hz], "turn_deg": 0.0})
        COLL.append({"centre": [52.0, 32.2, 1.3], "half": [2.9, 1.2, 1.3], "turn_deg": 14.0})
        # Crates and pallets near the rails; barrels and gas bottles beside the bays.
        for i, (x, y, w, d, h, rgb, yaw) in enumerate([(26.5, 17.5, 1.3, 1.1, 0.9, TAN, 5), (28.0, 17.7, 1.1, 1.1, 1.2, PALE, -8),
                                                         (26.7, 19.0, 1.0, 1.0, 0.7, RUST, 12), (33.0, 17.0, 1.4, 1.2, 1.0, TAN, 0)]):
            blk(p, x - w / 2 - 0.05, y - d / 2 - 0.05, x + w / 2 + 0.05, y + d / 2 + 0.05, 0.06, 0.2, DARK)
            crate(p, x, y, 0.2, w, d, h, rgb, yaw=yaw, band=TEAL_D)
        COLL.append({"centre": [27.2, 18.2, 0.7], "half": [1.8, 1.4, 0.7], "turn_deg": 0.0})
        COLL.append({"centre": [33.0, 17.0, 0.6], "half": [0.8, 0.7, 0.6], "turn_deg": 0.0})
        for i in range(6):
            yk.barrel(p, 40.0 + (i % 3) * 0.9, 20.3 + (i // 3) * 0.9, 0.06, 0.32, 0.95, (TEAL_D, RUST, PALE_D)[i % 3])
        COLL.append({"centre": [40.9, 20.75, 0.5], "half": [1.0, 0.8, 0.5], "turn_deg": 0.0})
        # Service tug with a flatbed trailer parked on the apron beside the lane.
        blk(p, 26.5, 29.6, 29.5, 31.4, 0.2, 1.3, TEAL)
        blk(p, 27.0, 29.8, 28.6, 31.2, 1.3, 2.3, PALE)
        p.box((26.95, 29.9, 1.5), (27.05, 31.1, 2.1), GLASS_DARK, "glass")
        blk(p, 27.1, 30.0, 28.5, 31.0, 2.3, 2.45, WARM, "glow")
        blk(p, 29.5, 29.8, 34.5, 31.2, 0.5, 0.75, DARK)
        for x in (27.2, 28.9, 31.6, 33.6):
            blk(p, x - 0.4, 29.55, x + 0.4, 29.7, 0.0, 0.8, DARK)
            blk(p, x - 0.4, 31.3, x + 0.4, 31.45, 0.0, 0.8, DARK)
        crate(p, 32.0, 30.5, 0.75, 1.8, 1.2, 1.1, PALE, band=BLUE)
        COLL.append({"centre": [30.5, 30.5, 0.7], "half": [4.1, 1.0, 0.7], "turn_deg": 0.0})
        # Lamp posts and a floodlight mast.
        for x, y, hd in ((14.0, 19.5, (1, 0)), (30.0, 20.5, (0, -1)), (33.0, 21.0, (0, -1)), (60.0, 30.0, (-1, 0)), (58.0, 44.0, (0, -1))):
            yk.lamp_post(p, x, y, 8.0, hd)
            COLL.append({"centre": [x, y, 1.0], "half": [0.2, 0.2, 1.0], "turn_deg": 0.0})
        blk(p, 62.4, 42.4, 63.6, 43.6, 0.0, 14.0, TEAL_D)
        COLL.append({"centre": [63.0, 43.0, 2.0], "half": [0.6, 0.6, 2.0], "turn_deg": 0.0})
        blk(p, 61.4, 42.2, 64.6, 43.8, 13.2, 13.5, TEAL)
        for dx in (-1.1, 0.0, 1.1):
            blk(p, 63.0 + dx - 0.4, 41.9, 63.0 + dx + 0.4, 42.4, 13.5, 14.2, WARM, "glow")
        # The service lane's gate to the east: a split arch over the lane, one post as a console.
        split_arch(p, 72.0, 25.0, 0.09, 8.4, 6.6, 0.8, 0.8, "Y", TEAL_L, gap=0.6, step=0.5)
        for y in (20.4, 29.6):
            COLL.append({"centre": [72.0, y, 1.5], "half": [0.4, 0.4, 1.5], "turn_deg": 0.0})
    return p


# ------------------------------------------------------------------ beacon

def mk_beacon():
    p = Part("port_beacon", "yard")
    with p.placed(local("beacon")):
        blk(p, 0.5, -41.5, 15.5, -34.5, 0, 0.8, CONCRETE, solid=True)
        split_arch(p, 8.0, -38.0, 0.8, 11.0, 21.0, 1.8, 2.2, "X", TEAL, gap=1.5, step=1.0, blade=6.0)
        for xc in (8 - 4.6, 8 + 4.6):
            for z in (2.5, 5.5, 8.5):
                blk(p, xc - 1.1, -38 - 1.3, xc + 1.1, -38 + 1.3, z, z + 0.45, PALE)
            COLL.append({"centre": [xc, -38.0, 5.0], "half": [1.0, 1.2, 5.0], "turn_deg": 0.0})
        p.sphere((8.0, -38.0, 21.8 + 1.0 + 0.4), 0.8, WARM, "glow", segments=10)
        text(p, "DRIP ROCK", (8.0, -41.5, 0.05), 0.11, "S", TEAL_D, depth=0.03)
    return p


MODELS = {
    "port_pad": (mk_pad, footprint("pad")),
    "port_hoist": (mk_hoist, footprint("hoist")),
    "port_workshops": (mk_workshops, footprint("workshops")),
    "port_counter": (mk_counter, footprint("counter")),
    "port_shed": (mk_shed, footprint("shed")),
    "port_apron": (mk_apron, footprint("apron")),
    "port_beacon": (mk_beacon, footprint("beacon")),
}
PIECE_OF = {"port_pad": "pad", "port_hoist": "hoist", "port_workshops": "workshops", "port_counter": "counter",
            "port_shed": "shed", "port_apron": "apron", "port_beacon": "beacon"}

# Anchors, place frame. heading_deg: the plan's turn (0 faces south, + counter-clockwise from above:
# 90 east, 180 north, -90 west); for the ship it is the nose direction.
PLAYER = (22.0, -11.4)
ANCHORS = {
    "ship_park": {"at": [0.0, 0.0, 0.0], "heading_deg": -90.0},
    "player_start": {"at": [PLAYER[0], PLAYER[1], 0.1], "heading_deg": round(math.degrees(math.atan2(-PLAYER[0], PLAYER[1])), 1)},
    "desk": {"at": [22.0, -11.4, 0.1], "heading_deg": 0.0},
    "desk_screen": {"at": [22.0, -13.12, 1.9], "heading_deg": 180.0, "size_m": [1.6, 1.0]},
    "pickups": [{"at": [15.6, 4.5, 0.0], "heading_deg": 0.0}, {"at": [14.0, -9.0, 0.0], "heading_deg": 0.0}],
    "beacon": {"at": [8.0, -38.0, 0.0], "heading_deg": 0.0},
    # Old city placements inside this yard (metres east, north of the pad) are dropped in the trial.
    "town_exclude": {"east": [-20.0, 80.0], "north": [-45.0, 40.0]},
}


def problems():
    """Clear zones the ticket names: pad, ramp exit, sightline, pickups and their walks."""
    out = []

    def seg_hits(a, b, c, margin):
        cx, cy = c["centre"][0], c["centre"][1]
        hx, hy = c["half"][0] + margin, c["half"][1] + margin
        if c["turn_deg"]:
            return False
        for i in range(101):
            t = i / 100
            x, y = a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t
            if abs(x - cx) < hx and abs(y - cy) < hy and c["centre"][2] - c["half"][2] < 1.8:
                return True
        return False

    ps = ANCHORS["player_start"]["at"]
    pk = [q["at"] for q in ANCHORS["pickups"]]
    for c in COLL:
        cx, cy, hx, hy = c["centre"][0], c["centre"][1], c["half"][0], c["half"][1]
        # nearest point of the box (ignoring turn, only the beacon and the turned container have one) to the pad centre
        dx, dy = max(abs(cx) - hx, 0), max(abs(cy) - hy, 0)
        if math.hypot(dx, dy) < 15.0:
            out.append(f"collider {c} intrudes the pad (r 15)")
    for name, a, b in (("sightline", ps[:2], (0.0, 0.0)), ("ramp walk", (6.6, 0.0), (16.0, 0.0)),
                       ("pickup A to ramp", pk[0][:2], (6.6, 0.0)), ("pickup B to ramp", pk[1][:2], (6.6, 0.0)),
                       ("desk to the shed front", (ps[0], ps[1]), (16.2, -8.0)), ("shed front to pickup A", (16.2, -8.0), pk[0][:2]), ("desk to pickup B", (ps[0], ps[1]), pk[1][:2])):
        for c in COLL:
            if seg_hits(a[:2], b[:2], c, 0.4):
                out.append(f"collider {c['centre']} blocks the {name}")
    for q in pk:
        d = math.hypot(q[0] - 6.6, q[1])
        if not 8.0 <= d <= 15.0:
            out.append(f"pickup {q} is {d:.1f} m from the ramp end")
    return out


def layout(out):
    pieces = [{"model": mid, "folder": "home_run/port", "at": [ORIGINS[PIECE_OF[mid]][0], ORIGINS[PIECE_OF[mid]][1], 0.0], "turn_deg": 0.0}
              for mid in MODELS]
    doc = {"_comment": "Generated by art/home_run/port.py; do not edit by hand. Place frame of drip_rock: metres east, north, up from the centre of pad main; turn 0 faces south, positive turns counter-clockwise from above.",
           "place": "drip_rock", "pieces": pieces, "colliders": COLL, "anchors": ANCHORS}
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "layout.json"), "w") as f:
        json.dump(doc, f, indent=1)
        f.write("\n")


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--out") + 1] if "--out" in argv else "content/home_run/port"
    whole = "--only" not in argv
    COLL.clear()
    if os.environ.get("PORT_DEBUG"):
        _check = yk.ck.check

        def verbose(obj, part, fp):
            for f in yk.ck.coplanar_overlaps(obj.data):
                print("  FIGHT", obj.name, [round(c + o, 2) for c, o in zip(f[2], (*ORIGINS[PIECE_OF[obj.name]], 0))])
            return _check(obj, part, fp)
        yk.ck.check = verbose
    yk.ck.run(MODELS, out)
    if bpy.app.background and whole:
        for pr in problems():
            print(f"  PROBLEM layout: {pr}")
        layout(out)
        print(f"LAYOUT {len(COLL)} colliders -> {out}/layout.json")
