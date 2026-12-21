"""Ridge Relay: an exposed receiving station on a ridge. Three models and the layout that places them.

    relay          low shelter braced into rock, lit canopy over a drop bay, a lit intake, twin aerial
                   masts, a wind sock, signs. Origin: on the ground below the centre of the intake mouth.
    pad_broad      the forgiving landing pad (radius 14 m): eight pylons on the rim, a ring of dashes.
    pad_clearing   the near clearing (marker radius 9 m): low cones, one gate post (nose end), boulder flanks that
                   leave the ship's long axis open (north-south) but make a turned ship tight.

Frame: Blender x east, y north, z up (the town frame, see relay_kit.py). Everything faces -Y (south) at
turn 0. The terrain pose is not known yet, so this is a synthetic flat frame; the landing pieces are
separate files placed by layout.json so the app can move them (PROVISIONAL offsets there).

Run headless: blender -b -P art/home_run/relay.py -- --out content/home_run/relay [--renders DIR]
"""

import json
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relay_kit as rk  # noqa: E402
from relay_kit import (DARK, METAL, ORANGE, PALE, ROCK, ROCK_DARK, TEAL, WARM, WHITE, Part, rotbox,  # noqa: E402
                       strut, text)

COLLIDERS = []   # {"piece", "centre", "half", "turn_deg"} in the piece's own frame, filled while building
PIECE = [""]


def solid(p, lo, hi, rgb, mat="paint", collide=True):
    """A box that is drawn and (by default) also a headless collider with the same extents."""
    p.box(lo, hi, rgb, mat)
    if collide:
        centre = [(a + b) / 2 for a, b in zip(lo, hi)]
        half = [(b - a) / 2 for a, b in zip(lo, hi)]
        COLLIDERS.append({"piece": PIECE[0], "centre": centre, "half": half, "turn_deg": 0.0})


def rock(p, centre, half, turn, rgb):
    rotbox(p, centre, half, turn, rgb)
    COLLIDERS.append({"piece": PIECE[0], "centre": list(centre), "half": list(half), "turn_deg": float(turn)})


def v(*a):
    return Vector(a)


# The relay is built facing south and placed turned by RELAY_TURN_DEG (counter-clockwise from above). The pads lie
# east and west and the approach comes from the east-north-east, so no single wall faces all of them: the intake
# faces south (edge-on to both pads) and two all-round cues carry the read: a double-faced lit blade sign on the
# canopy post and the name board lettered on both sides.
RELAY_TURN_DEG = 0.0


def rot(x, y, deg):
    c, s_ = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    return (x * c - y * s_, x * s_ + y * c)


def to_model(pe, pn):
    """Place-frame east/north -> the relay model's own frame."""
    return rot(pe, pn, -RELAY_TURN_DEG)


# ---------------------------------------------------------------- the relay

def mast(p, base, height, kind):
    """A tapered tube in alternating teal and pale bands, a platform, cross elements and a lit tip.
    Slender on purpose: the vertical pair is what tells the ridge apart from the port's long hoist arm."""
    x, y, z0 = base
    r0, r1 = 0.50, 0.14
    bands = 8
    for i in range(bands):
        a, b = i / bands, (i + 1) / bands
        strut(p, (x, y, z0 + height * a), (x, y, z0 + height * b), r0 + (r1 - r0) * a, TEAL if i % 2 == 0 else PALE,
              r2=r0 + (r1 - r0) * b, segments=8)
    p.cylinder((x, y, z0 - 0.0), 0.85, 0.5, DARK, segments=8)               # footing collar
    # lattice foot: four raked legs round the tube with ring braces, for readable mass at the base
    lat = height * 0.36
    for sx, sy in ((1, 1), (1, -1), (-1, 1), (-1, -1)):
        strut(p, (x + sx * 1.1, y + sy * 1.1, z0 + 0.4), (x + sx * 0.28, y + sy * 0.28, z0 + lat), 0.09, TEAL, segments=5)
    for f, w in ((0.35, 0.8), (0.6, 0.58)):
        zz = z0 + 0.4 + (lat - 0.4) * f
        w = 1.1 - (1.1 - 0.28) * f
        for (ax, ay), (bx, by) in (((1, 1), (1, -1)), ((1, -1), (-1, -1)), ((-1, -1), (-1, 1)), ((-1, 1), (1, 1))):
            strut(p, (x + ax * w, y + ay * w, zz), (x + bx * w, y + by * w, zz), 0.05, PALE, segments=4)
    top = z0 + height
    p.cylinder((x, y, z0 + height * 0.55), 0.9, 0.1, METAL, segments=10)   # service platform
    p.cylinder((x, y, z0 + height * 0.55 + 0.1), 0.8, 0.06, DARK, segments=10)
    if kind == "tree":
        # a tree of cross elements, shorter towards the tip
        for k, (f, w) in enumerate(((0.62, 1.6), (0.74, 1.3), (0.86, 1.0))):
            zz = z0 + height * f
            strut(p, (x - w, y, zz), (x + w, y, zz), 0.06, METAL, segments=4)
            strut(p, (x, y - w * 0.8, zz + 0.25), (x, y + w * 0.8, zz + 0.25), 0.05, METAL, segments=4)
    else:
        # a loop of four arms around the upper third, like a lantern frame
        zz = z0 + height * 0.82
        for sx, sy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            strut(p, (x, y, zz), (x + sx * 1.1, y + sy * 1.1, zz - 0.5), 0.035, METAL, segments=4)
        strut(p, (x - 1.1, y, zz - 0.5), (x + 1.1, y, zz - 0.5), 0.03, METAL, segments=4)
    strut(p, (x, y, top), (x, y, top + 2.2), 0.05, METAL, r2=0.02, segments=4)   # whip
    p.sphere((x, y, top + 0.1), 0.4, WARM, "glow", segments=10)                   # beacon
    p.sphere((x, y, z0 + height * 0.55 + 0.4), 0.28, WARM, "glow", segments=8)    # platform lamp
    COLLIDERS.append({"piece": PIECE[0], "centre": [x, y, z0 + height / 2], "half": [0.6, 0.6, height / 2],
                      "turn_deg": 0.0})


def guys(p, x, y, z, anchors):
    for ax, ay in anchors:
        p.box((ax - 0.35, ay - 0.35, 0), (ax + 0.35, ay + 0.35, 0.5), DARK)       # concrete anchor block
        strut(p, (ax, ay, 0.5), (x, y, z), 0.03, DARK, segments=4)


def relay():
    PIECE[0] = "relay"
    COLLIDERS[:] = [c for c in COLLIDERS if c["piece"] != "relay"]
    p = Part("relay", "site")

    # --- rock behind and around the shelter: turned slabs, so the visible rock is exactly the collider
    rock(p, (0, 6.0, 1.1), (9.0, 3.8, 1.1), 0, ROCK_DARK)
    rock(p, (-1.0, 6.6, 2.9), (6.6, 2.6, 0.7), 8, ROCK)
    rock(p, (-3.2, 7.0, 4.1), (3.8, 2.0, 0.5), -12, ROCK_DARK)
    rock(p, (6.2, 6.0, 3.3), (3.0, 2.0, 0.4), 20, ROCK)
    rock(p, (9.4, 2.4, 0.9), (1.4, 1.8, 0.9), -25, ROCK)
    rock(p, (-6.8, 0.2, 0.4), (1.0, 0.8, 0.4), 15, ROCK_DARK)

    # --- floor of the bay and the receiving cell: top at 0.12 m, the case rests here
    solid(p, (-2.4, -2.4, 0.0), (2.4, 3.0, 0.12), DARK)
    # --- shelter: walls around the cell (void x +-1.1, y 1.0..3.0, z 0.12..1.6)
    solid(p, (-4.0, 1.0, 0.0), (-1.1, 6.0, 3.0), PALE)
    solid(p, (1.1, 1.0, 0.0), (4.0, 6.0, 3.0), PALE)
    solid(p, (-1.1, 3.0, 0.0), (1.1, 6.0, 3.0), PALE)
    solid(p, (-1.1, 1.0, 1.6), (1.1, 3.0, 3.0), PALE)                       # over the cell
    solid(p, (-1.1, 1.0, 0.12), (-0.9, 1.3, 1.6), TEAL)                     # jambs that narrow the mouth to +-0.9
    solid(p, (0.9, 1.0, 0.12), (1.1, 1.3, 1.6), TEAL)
    solid(p, (-1.0, 0.94, 1.5), (1.0, 1.0, 1.64), TEAL, collide=False)      # lintel trim
    # warm lining inside the cell so the opening glows even with the screen off
    p.box((-1.12, 1.3, 0.12), (-1.08, 2.98, 1.58), WARM, "glow")
    p.box((1.08, 1.3, 0.12), (1.12, 2.98, 1.58), WARM, "glow")
    p.box((-1.08, 2.96, 0.12), (1.08, 3.02, 1.58), WARM, "glow")
    p.box((-0.9, 1.3, 1.52), (0.9, 2.96, 1.6), WARM, "glow")
    # case shelf: a pale tray in the cell floor with a recessed pad outline
    p.box((-0.7, 1.4, 0.12), (0.7, 2.8, 0.14), PALE)
    # cladding ribs on the front wall: pale panels with teal seams
    for xs in (-3.6, -2.6, -1.7, 1.9, 2.9, 3.6):
        p.box((xs - 0.04, 0.96, 0.15), (xs + 0.04, 1.0, 2.9), TEAL)
    p.box((-4.0, 0.95, 0.0), (-1.1, 1.0, 0.25), DARK)
    p.box((1.1, 0.95, 0.0), (4.0, 1.0, 0.25), DARK)

    # --- roof with a raised name board; braced into the rock by tension rods
    solid(p, (-4.3, 0.7, 3.0), (4.3, 6.3, 3.25), PALE)
    p.box((-4.3, 0.7, 3.25), (4.3, 0.78, 3.35), WARM, "glow")                  # lit roof lip
    p.box((-3.2, 0.72, 3.35), (3.2, 0.9, 4.25), TEAL)                        # name board
    text(p, "RIDGE RELAY", (0, 0.72, 3.8), (1, 0, 0), (0, 0, 1), 0.52, PALE, depth=0.04)
    text(p, "RIDGE RELAY", (0, 0.9, 3.8), (-1, 0, 0), (0, 0, 1), 0.52, PALE, depth=0.04)    # readable from behind
    # blade sign on the west canopy post, lit, lettered on both faces: the read from the pads and the approach
    p.box((-2.52, -2.9, 2.95), (-2.28, -1.5, 3.75), TEAL)
    p.box((-2.52, -2.9, 2.72), (-2.28, -2.86, 2.95), METAL)
    for sx_, nx in ((-2.52, -1), (-2.28, 1)):
        text(p, "RECEIVING", (sx_, -2.2, 3.4), (0, nx, 0), (0, 0, 1), 0.17, PALE, depth=0.03)
    p.box((-2.52, -2.9, 3.75), (-2.28, -1.5, 3.82), WARM, "glow")
    for sx in (-1, 1):
        strut(p, (sx * 3.9, 5.6, 3.25), ((-4.6, 6.6, 3.5) if sx < 0 else (5.0, 5.8, 3.4)), 0.05, METAL, segments=5)
        p.box((sx * 3.9 - 0.2, 5.4, 3.25), (sx * 3.9 + 0.2, 5.8, 3.4), DARK)
    # roof gear: a small dish stub and a vent
    p.cylinder((-2.2, 4.0, 3.25), 0.5, 0.5, PALE, segments=10)
    p.cylinder((2.0, 4.5, 3.25), 0.3, 0.9, METAL, segments=8)

    # --- lit canopy over the bay, on two posts; warm lamps under it
    solid(p, (-2.6, -2.6, 2.55), (2.6, 1.0, 2.72), TEAL)
    p.box((-2.2, -2.3, 2.49), (2.2, 0.7, 2.55), WARM, "glow")                # lit underside
    for sx in (-1, 1):
        solid(p, (sx * 2.4 - 0.08, -2.5, 0.12), (sx * 2.4 + 0.08, -2.34, 2.55), PALE)
        p.sphere((sx * 2.4, -2.42, 2.82), 0.17, WARM, "glow", segments=8)
        strut(p, (sx * 2.4, -2.42, 2.72), (sx * 2.4, -2.42, 2.82), 0.04, DARK, segments=5)
        strut(p, (sx * 2.5, -2.5, 2.72), (sx * 2.1, 0.9, 3.2), 0.025, METAL, segments=4)   # tie rod to the roof

    # --- the intake: a down-arrow sign over a clear mouth, signs, bay floor marks
    p.box((-1.35, 0.9, 1.72), (1.35, 1.0, 2.42), TEAL)
    text(p, "RECEIVING", (0, 0.9, 2.15), (1, 0, 0), (0, 0, 1), 0.27, PALE, depth=0.04)
    p.prism([(-0.22, 1.98), (0.22, 1.98), (0.0, 1.78)], 0.88, 0.92, WARM, "glow", plane="XZ")   # arrow under the word
    # drop mat in front of the mouth: a warm-edged square where the case goes
    p.box((-0.8, -0.3, 0.12), (0.8, 0.85, 0.135), PALE)
    p.box((-0.8, -0.3, 0.135), (0.8, -0.22, 0.15), WARM, "glow")
    p.box((-0.8, 0.77, 0.135), (0.8, 0.85, 0.15), WARM, "glow")
    p.box((-0.8, -0.22, 0.135), (-0.72, 0.77, 0.15), WARM, "glow")
    p.box((0.72, -0.22, 0.135), (0.8, 0.77, 0.15), WARM, "glow")

    # --- screen mount beside the mouth: dark glass in a bezel, flat on the wall (#357 owns the content)
    sx0, sz0 = 1.7, 1.45
    p.box((sx0 - 0.5, 0.95, sz0 - 0.35), (sx0 + 0.5, 1.0, sz0 + 0.35), TEAL)
    p.box((sx0 - 0.45, 0.945, sz0 - 0.30), (sx0 + 0.45, 0.99, sz0 + 0.30), DARK)

    # --- ladder and tank, scale cues
    for yy in (4.2, 4.7):
        p.box((-4.1, yy - 0.03, 0.0), (-4.0, yy + 0.03, 3.25), METAL)
    for k in range(10):
        p.box((-4.1, 4.2, 0.3 + k * 0.3), (-4.0, 4.7, 0.34 + k * 0.3), METAL)
    p.cylinder((-5.3, 3.2, 0), 0.9, 1.9, PALE, segments=12)
    p.cylinder((-5.3, 3.2, 1.9), 0.9, 0.12, TEAL, segments=12)
    COLLIDERS.append({"piece": "relay", "centre": [-5.3, 3.2, 0.95], "half": [0.9, 0.9, 0.95], "turn_deg": 0.0})
    strut(p, (-4.4, 3.2, 0.6), (-4.0, 3.2, 0.6), 0.07, DARK, segments=6)
    # crates by the bay: honest scale for the cases
    solid(p, (3.0, -1.6, 0.0), (3.8, -0.9, 0.7), TEAL)
    solid(p, (3.2, -1.5, 0.7), (3.7, -1.0, 1.1), PALE)

    # --- wind sock on a tall pole at the east edge (a landmark seen from the approach)
    px, py = 6.2, 0.6
    strut(p, (px, py, 0), (px, py, 6.5), 0.09, METAL, r2=0.06, segments=6)
    COLLIDERS.append({"piece": "relay", "centre": [px, py, 3.25], "half": [0.2, 0.2, 3.25], "turn_deg": 0.0})
    p.cylinder((px, py, 0), 0.4, 0.3, DARK, segments=8)
    ax = v(px, py, 6.35)
    d = v(math.cos(0.17), 0, -math.sin(0.17))   # blowing east, slack end drooping
    seg = 0.65
    radii = (0.42, 0.34, 0.26, 0.18)
    cols = (ORANGE, WHITE, ORANGE, WHITE)
    strut(p, (px, py, 6.35), (px + 0.4, py, 6.3), 0.03, METAL, segments=4)
    for i in range(4):
        a = ax + v(0.4, 0, 0) + d * (seg * i)
        b = ax + v(0.4, 0, 0) + d * (seg * (i + 1))
        strut(p, a, b, radii[i], cols[i], r2=radii[i] - 0.08 if i < 3 else 0.12, segments=8)
    for k, rr in enumerate((6.5,)):
        p.sphere((px, py, rr), 0.1, WARM, "glow", segments=6)

    # --- twin masts stand freely on the plateau at place (0, +-12), guyed to anchors inside it
    for sgn, height, kind in ((1, 22.0, "tree"), (-1, 19.0, "frame")):
        mx, my = to_model(0.0, sgn * 12.0)
        mast(p, (mx, my, 0.0), height, kind)
        anchors = [to_model(*q) for q in ((-9.0, sgn * 19.0), (9.0, sgn * 19.0), (0.0, sgn * 24.0))]
        guys(p, mx, my, height * 0.7, anchors)
    return p


# ---------------------------------------------------------------- landing pieces

def pad_broad():
    """Radius-14 pad: pylons with inward chevrons and warm tops, dashed rim, centre cross, a short
    string of approach lights on the south side. Flat on flat ground."""
    PIECE[0] = "pad_broad"
    COLLIDERS[:] = [c for c in COLLIDERS if c["piece"] != "pad_broad"]
    p = Part("pad_broad", "site")
    R = 13.2
    for i in range(8):
        a = math.radians(22.5 + 45 * i)
        x, y = R * math.cos(a), R * math.sin(a)
        p.cylinder((x, y, 0), 0.7, 0.35, DARK, segments=8)
        strut(p, (x, y, 0.35), (x, y, 3.4), 0.5, TEAL, r2=0.38, segments=8)
        p.cylinder((x, y, 1.2), 0.52, 0.55, PALE, radius_top=0.48, segments=8)
        p.sphere((x, y, 3.65), 0.32, WARM, "glow", segments=8)
        # chevron on the inward face, pointing down at the pad
        with p.placed(Matrix.Translation((x, y, 0)) @ Matrix.Rotation(a - math.pi / 2, 4, "Z")):
            p.prism([(-0.3, 2.6), (0.3, 2.6), (0.0, 2.05)], -0.5, -0.43, WARM, "glow", plane="XZ")
        COLLIDERS.append({"piece": "pad_broad", "centre": [x, y, 1.8], "half": [0.5, 0.5, 1.8], "turn_deg": 0.0})
    # rim dashes, 24 around: flat plates with a warm line
    for i in range(24):
        a0 = math.radians(i * 15 + 2)
        a1 = math.radians(i * 15 + 11)
        pts = []
        for rr in (13.6, 14.1):
            pts.append((rr * math.cos(a0), rr * math.sin(a0)))
        for rr in (14.1, 13.6):
            pts.append((rr * math.cos(a1), rr * math.sin(a1)))
        p.prism(pts, 0.0, 0.04, PALE)
    # centre: a ring and a cross
    p.ring_wall((0, 0), 4.2, 4.7, 0.0, 0.04, PALE, segments=32)
    p.box((-0.25, -4.2, 0.0), (0.25, 4.2, 0.04), PALE)
    p.box((0.25, -0.25, 0.0), (4.2, 0.25, 0.04), PALE)
    p.box((-4.2, -0.25, 0.0), (-0.25, 0.25, 0.04), PALE)
    # approach lights: five low posts leading in from the south
    for k in range(5):
        y = -18.0 - 4.0 * k
        p.cylinder((0, y, 0), 0.18, 0.7, DARK, segments=6)
        p.sphere((0, y, 0.78), 0.14, WARM, "glow", segments=6)
    return p


def pad_clearing():
    """The near clearing: modest ground marker (cones on r 9), a gate post at the nose end of the long
    axis (north-south), and boulder flanks at +-6.1 m that leave 12 m between them: easy along the axis
    for the 4.6 m wide hull, tight crossways. Arrow chevrons on the north end show the ramp side."""
    PIECE[0] = "pad_clearing"
    COLLIDERS[:] = [c for c in COLLIDERS if c["piece"] != "pad_clearing"]
    p = Part("pad_clearing", "site")
    R = 9.0
    for i in range(16):
        a = math.radians(i * 22.5)
        x, y = R * math.cos(a), R * math.sin(a)
        p.cylinder((x, y, 0), 0.4, 0.8, TEAL, radius_top=0.26, segments=8)
        p.sphere((x, y, 0.9), 0.17, WARM, "glow", segments=6)
    # One gate post, at the nose end: the ramp end stays open so a carried case (wider than the walker)
    # has a clear line from the ramp to the intake.
    for sy in (-1,):
        x, y = 0.0, sy * 10.4
        p.cylinder((x, y, 0), 0.6, 0.3, DARK, segments=8)
        strut(p, (x, y, 0.3), (x, y, 2.6), 0.28, PALE, r2=0.24, segments=8)
        p.box((x - 0.3, y - 0.3, 1.2), (x + 0.3, y + 0.3, 1.6), TEAL)
        p.sphere((x, y, 2.8), 0.24, WARM, "glow", segments=8)
        COLLIDERS.append({"piece": "pad_clearing", "centre": [x, y, 1.4], "half": [0.4, 0.4, 1.4], "turn_deg": 0.0})
    # boulder flanks (turned boxes so the collider is the rock)
    for sx in (-1, 1):
        rock(p, (sx * 6.9, -3.2, 1.0), (0.85, 2.0, 1.0), sx * 12, ROCK)
        rock(p, (sx * 7.0, 0.6, 1.2), (0.9, 1.7, 1.2), -sx * 8, ROCK_DARK)
        rock(p, (sx * 6.8, 4.2, 0.9), (0.8, 1.9, 0.9), sx * 15, ROCK)
        rock(p, (sx * 6.9, -3.2, 2.15), (0.5, 1.1, 0.15), sx * 12, ROCK_DARK)
    # ramp-side chevrons on the north end, two flat arrows pointing north
    for k, yy in enumerate((6.4, 7.6)):
        p.prism([(-1.6, yy - 0.5), (0.0, yy + 0.4), (1.6, yy - 0.5), (1.6, yy - 0.15), (0.0, yy + 0.75), (-1.6, yy - 0.15)],
                0.0, 0.04, WARM, "glow")
    # centre mark: a modest ring
    p.ring_wall((0, 0), 8.3, 9.0, 0.0, 0.04, PALE, segments=48)          # painted ring under the cones
    p.ring_wall((0, 0), 1.0, 1.5, 0.0, 0.04, PALE, segments=24)
    return p


MODELS = {
    "relay": (relay, (-30.0, -30.0, 30.0, 30.0)),
    "pad_broad": (pad_broad, (-14.5, -40.0, 14.5, 14.5)),
    "pad_clearing": (pad_clearing, (-11.0, -11.0, 11.0, 11.0)),
}

# Place-local frame from the terrain lane (#350): flat plateau |east| <= 95, |north| <= 26.
BROAD_AT = (75.0, 0.0)
CLEARING_AT = (-20.0, 0.0)
# broad: guide lights run west to the receiver; clearing: long axis east-west, ramp chevrons point east.
PAD_TURN = {"pad_broad": -90.0, "pad_clearing": -90.0}
PLATEAU = (95.0, 26.0)


def r3(x):
    return round(x, 3)


def layout():
    at = {"relay": (0.0, 0.0), "pad_broad": BROAD_AT, "pad_clearing": CLEARING_AT}
    turn = {"relay": RELAY_TURN_DEG, **PAD_TURN}
    cols = []
    for c in COLLIDERS:
        piece = c["piece"]
        ex, ny = rot(c["centre"][0], c["centre"][1], turn[piece])
        cols.append({"piece": piece, "centre": [r3(ex + at[piece][0]), r3(ny + at[piece][1]), r3(c["centre"][2])],
                     "half": [r3(x) for x in c["half"]], "turn_deg": r3(c["turn_deg"] + turn[piece]),
                     "local_centre": [r3(x) for x in c["centre"]]})
    for c in cols:   # reach of a turned box: keep every collider on the plateau
        reach = math.hypot(c["half"][0], c["half"][1])
        assert abs(c["centre"][0]) + reach <= PLATEAU[0] and abs(c["centre"][1]) + reach <= PLATEAU[1], c
    t = RELAY_TURN_DEG

    def pl(x, y):
        e, n = rot(x, y, t)
        return [r3(e), r3(n)]

    return {
        "_comment": "Place-local frame of ridge_relay: x east (along the crest), y north, z up, origin on the ground at "
                    "the centre of the receiver intake mouth (the place origin). Headings (heading_deg, turn_deg) are "
                    "counter-clockwise seen from above, 0 = facing south (-north): heading h faces (sin h, -cos h) in "
                    "(east, north). z is relative to the ground at the piece. 'colliders' are oriented boxes (half = "
                    "half extents before the turn, turn_deg about up) already composed into this frame; 'piece' says "
                    "which piece they belong to, 'local_centre' is the centre in the piece's own frame. Colliders are "
                    "asserted inside the plateau |east| <= 95, |north| <= 26.",
        "pieces": [
            {"model": "relay", "at": [0.0, 0.0, 0.0], "turn_deg": t},
            {"model": "pad_broad", "at": [BROAD_AT[0], BROAD_AT[1], 0.0], "turn_deg": PAD_TURN["pad_broad"]},
            {"model": "pad_clearing", "at": [CLEARING_AT[0], CLEARING_AT[1], 0.0], "turn_deg": PAD_TURN["pad_clearing"]},
        ],
        "colliders": cols,
        "anchors": {
            "receiver": {"centre": pl(0.0, 1.3) + [0.87], "half": [1.0, 1.6, 0.75], "heading_deg": t,
                         "note": "oriented box (half extents across the mouth, along its depth, up; turned by heading_deg): "
                                 "a released case whose centre is inside counts as in the bay: the cell behind the mouth "
                                 "plus the lit mat in front of it. A case rests at z 0.37"},
            "receiver_use": {"at": pl(0.5, -0.55) + [0.12], "heading_deg": r3(180.0 + t),
                             "note": "stand here, facing the mouth, for F; 1.5 m from the mouth plane"},
            "screen": {"at": pl(1.7, 0.99) + [1.45], "heading_deg": t, "size_m": [0.9, 0.6],
                       "note": "flat dark rectangle on the wall beside the mouth, faces out like the mouth"},
            "masts": [[0.0, 12.0, 0.0], [0.0, -12.0, 0.0]],
            "mast_tops": [[0.0, 12.0, 22.0], [0.0, -12.0, 19.0]],
            "wind_sock": {"at": pl(6.2, 0.6) + [6.4]},
            "landings": [
                {"id": "broad", "at": [BROAD_AT[0], BROAD_AT[1], 0.0], "radius_m": 14.0,
                 "approach_from_deg": 209.0, "ship_heading_deg": 90.0,
                 "note": "~75 m walk to receiver_use; any ship orientation works; five low guide lights run from the pad "
                         "west along the walk to the receiver"},
                {"id": "clearing", "at": [CLEARING_AT[0], CLEARING_AT[1], 0.0], "radius_m": 9.0,
                 "approach_from_deg": 209.0, "ship_heading_deg": 90.0, "ramp_heading_deg": 270.0,
                 "note": "~20 m walk. Boulder flanks leave 12 m crossways: land with the ship's long axis east-west, "
                         "nose west, so the ramp faces east towards the receiver (ramp heading 270 faces +east). "
                         "approach_from_deg is the terrain lane's value for the approach from Drip Rock."},
            ],
        },
    }


def main():
    import argparse
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="content/home_run/relay")
    ap.add_argument("--renders")
    args, _ = ap.parse_known_args(argv)
    rk.kit.run(MODELS, "content/home_run/relay")
    if bpy.app.background:
        os.makedirs(args.out, exist_ok=True)
        with open(os.path.join(args.out, "layout.json"), "w") as f:
            json.dump(layout(), f, indent=1)
        print("LAYOUT colliders:", len(COLLIDERS))


main()
