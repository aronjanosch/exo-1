"""The coffee machine's performing parts (#400) and the timeline that moves them.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/coffee_machine.py -- --out content/ship/starter_trial

Writes <out>/coffee_machine.glb and <out>/coffee_machine.json. The glb shares interior.glb's frame
and mount (the ship body frame through `turn 90, offset (0, 4.10, 0)`); the static machine stays in
interior.glb (interior_layout.coffee_machine). Every node's origin is its pivot. Run interior.py
first: the checks sweep the moving parts against interior.glb and hull.glb.
"""
import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Euler, Matrix, Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import interior_layout as L  # noqa: E402
import interior  # noqa: E402
import palette  # noqa: E402
import mesh_kit as K  # noqa: E402

Mesh = K.Mesh
PROBLEMS = []
MAIN = H.MAIN
FACE = H.MESS_X + 1.05 + 0.03        # the metal face plate, x (ship)
DURATION = 6.0
FLAP_AJAR = 12.0                     # deg: its rest, never shut
NEEDLE_REST = -120.0                 # deg clockwise from up


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def ship(x, up, z):
    """Ship frame with the height over the main deck -> Blender."""
    return Vector(H.g2b((x, MAIN + up, z)))


class Node:
    """One moving node: geometry given in the ship frame, stored about its pivot."""

    def __init__(self, coll, name, pivot, parent=None, rest=None):
        self.coll, self.name, self.parent = coll, name, parent
        self.pivot = ship(*pivot)
        self.rest = rest or Matrix.Identity(4)
        self.mesh = Mesh()

    def solid(self, mat, pts, faces):
        K.solid(self.mesh, mat, [ship(*p) - self.pivot for p in pts], faces)

    def box(self, mat, lo, hi):
        pts = [(x, y, z) for x in (lo[0], hi[0]) for y in (lo[1], hi[1]) for z in (lo[2], hi[2])]
        self.solid(mat, pts, [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)])

    def turned(self, mat, profile, centre, axis, n=16):
        """(radius, offset along the axis) rings; axis 'x' (out of the face) or 'up'."""
        def P(r, o, i):
            a = 2 * math.pi * i / n
            c, s = r * math.cos(a), r * math.sin(a)
            return (centre[0] + o, centre[1] + c, centre[2] + s) if axis == 'x' else (centre[0] + c, centre[1] + o, centre[2] + s)
        pts = [P(r, o, i) for r, o in profile for i in range(n)]
        faces = [(k * n + i, k * n + (i + 1) % n, (k + 1) * n + (i + 1) % n, (k + 1) * n + i) for k in range(len(profile) - 1) for i in range(n)]
        faces += [tuple(range(n)), tuple(range((len(profile) - 1) * n, len(profile) * n))]
        self.solid(mat, pts, faces)

    def finish(self):
        parent = self.coll.objects[self.parent] if self.parent else None
        base = parent.matrix_world.translation if parent else Vector()
        o = self.mesh.finish(self.name, self.coll, Matrix.Translation(self.pivot - base) @ self.rest, parent=parent)
        if parent:
            o.matrix_parent_inverse = Matrix.Identity(4)
        bpy.context.view_layer.update()
        return o


def m(key):
    return 'starter_int_' + key


def steam_material():
    name = 'starter_coffee_steam'
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    p = mat.node_tree.nodes['Principled BSDF']
    c = (0.85, 0.88, 0.92, 1.0)
    p.inputs['Base Color'].default_value = c
    p.inputs['Alpha'].default_value = 0.16           # two shells a puff: a soft edge, a denser middle
    p.inputs['Roughness'].default_value = 1.0
    p.inputs['Emission Color'].default_value = c
    p.inputs['Emission Strength'].default_value = 0.16      # no bounce light in the game: it must stay white
    mat.surface_render_method = 'BLENDED'
    mat.diffuse_color = c
    return name


SIDE = -3.45                          # the body face toward the mess, z (ship)
BUTTON = (L.COFFEE_BUTTON[0], L.COFFEE_BUTTON[1] + 0.19, L.COFFEE_BUTTON[2])     # the cap's underside at rest
GAUGE = (L.COFFEE_GAUGE[0], L.COFFEE_GAUGE[1], SIDE - 0.035)
HINGE = (L.COFFEE_FLAP[0], L.COFFEE_FLAP[1], SIDE - 0.035)
SPOUT = (L.COFFEE_SPOUT[0], 0.948, L.COFFEE_SPOUT[1])
TRAY = 0.601
HOPPER = (-5.85, 1.802, -3.0)
LID = (-5.77, 2.335, -2.66)           # its hinge: the aft edge of the hopper's mouth
BEANS = (-5.77, 2.23, -3.20)
MOUTH = (L.COFFEE_FLAP[0], L.COFFEE_FLAP[1] - 0.2, SIDE - 0.09)
TOP_MOUTH = (-5.77, 2.42, -3.30)
# The brewed mug: on the drip tray, a little crooked; yaw turns the print to the room.
MUG_DROP = (L.COFFEE_SPOUT[0], 0.6115, L.COFFEE_SPOUT[1])
MUG_YAW, MUG_TILT = 197.0, 7.0              # print to the mess
PUFF = 0.065                           # m, a puff's radius at scale 1


def ball(n, mat, at, r, rings=6, seg=10):
    n.turned(mat, [(r * math.sin(math.pi * k / rings) + 0.001, -r * math.cos(math.pi * k / rings)) for k in range(rings + 1)], at, 'up', n=seg)


def puff(n, mat, at, r, seed, rings=8, seg=12):
    """A lumpy ball, so steam does not read as a bubble."""
    def P(k, i):
        lat, a = math.pi * k / rings - math.pi / 2, 2 * math.pi * i / seg
        q = r * (1.0 + 0.18 * math.sin(3 * a + seed) * math.cos(lat) + 0.12 * math.sin(4 * lat + seed))
        return (at[0] + q * math.cos(lat) * math.cos(a), at[1] + q * math.sin(lat), at[2] + q * math.cos(lat) * math.sin(a))
    pts = [(at[0], at[1] - r, at[2])] + [P(k, i) for k in range(1, rings) for i in range(seg)] + [(at[0], at[1] + r, at[2])]
    top = len(pts) - 1
    faces = [(0, 1 + i, 1 + (i + 1) % seg) for i in range(seg)]
    faces += [(1 + k * seg + i, 1 + (k + 1) * seg + i, 1 + (k + 1) * seg + (i + 1) % seg, 1 + k * seg + (i + 1) % seg)
              for k in range(rings - 2) for i in range(seg)]
    faces += [(top, top - seg + (i + 1) % seg, top - seg + i) for i in range(seg)]
    n.solid(mat, pts, faces)


def build(coll):
    interior.make_materials()
    # A mushroom plunger as wide as two hands on a fat stem; it goes down into its socket.
    b = Node(coll, 'button', BUTTON)
    b.turned(m('accent'), [(0.135, 0.0), (0.140, 0.028), (0.120, 0.070), (0.075, 0.100), (0.020, 0.112)], BUTTON, 'up', n=18)
    b.turned(m('sign_ink'), [(0.050, 0.1125), (0.030, 0.118)], BUTTON, 'up', n=12)
    b.turned(m('metal'), [(0.055, -0.235), (0.055, 0.002)], BUTTON, 'up', n=12)
    b.finish()

    h = Node(coll, 'hopper', HOPPER)
    lo, hi = (-6.12, -5.58, -3.22, -2.78), (-6.24, -5.31, -3.43, -2.66)     # x0, x1, z0, z1 at foot and mouth
    top = 2.31
    pts = [(x, y, z) for (x0, x1, z0, z1), y in ((lo, HOPPER[1]), (hi, top)) for x, z in ((x0, z0), (x1, z0), (x1, z1), (x0, z1))]
    h.solid(m('metal'), pts, [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    rim = 0.012
    for x0, x1, z0, z1 in ((hi[0] - rim, hi[1] + rim, hi[2] - rim, hi[2] + 0.05), (hi[0] - rim, hi[1] + rim, hi[3] - 0.05, hi[3] + rim),
                           (hi[0] - rim, hi[0] + 0.05, hi[2] + 0.05, hi[3] - 0.05), (hi[1] - 0.05, hi[1] + rim, hi[2] + 0.05, hi[3] - 0.05)):
        h.box(m('accent'), (x0, 2.29, z0), (x1, 2.338, z1))
    # A bean window on the side that faces the mess: the beans jump about behind it.
    fz = lambda up: lo[2] + (hi[2] - lo[2]) * (up - HOPPER[1]) / (top - HOPPER[1])
    def pane(mat, y0, y1, x0, x1, off):
        h.solid(mat, [(x, y, fz(y) - o) for o in (off - 0.014, off) for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))],
                [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    pane(m('dark'), 1.90, 2.24, -6.07, -5.63, 0.014)
    pane(m('sign_ink'), 1.93, 2.21, -6.04, -5.66, 0.020)
    for i, (x, y) in enumerate(((-5.99, 1.97), (-5.90, 1.975), (-5.81, 1.965), (-5.72, 1.98), (-5.945, 2.04), (-5.85, 2.035), (-5.76, 2.05), (-5.90, 2.10), (-5.75, 2.15))):
        ball(h, m('strap') if i % 3 == 0 else m('crate'), (x, y, fz(y) - 0.028 - 0.0005 * i), 0.043, rings=4, seg=8)
    h.finish()

    lid = Node(coll, 'hopper_lid', LID, parent='hopper')
    lid.box(m('dark'), (hi[0] + 0.01, 2.34, hi[2] - 0.01), (hi[1] - 0.01, 2.40, hi[3]))
    lid.box(m('accent'), (hi[0] + 0.01, 2.352, hi[2] - 0.03), (hi[1] - 0.01, 2.39, hi[2] - 0.012))     # its yellow lips
    lid.turned(m('sign_ink'), [(0.05, 0.398), (0.04, 0.42), (0.085, 0.43), (0.085, 0.465), (0.04, 0.485)], (-5.77, 2.0, -3.05), 'up', n=12)
    lid.finish()

    beans = Node(coll, 'beans', BEANS)
    for i in range(14):
        a = i * 2.4
        r = 0.05 + 0.017 * i
        ball(beans, m('crate') if i % 3 else m('strap'), (BEANS[0] + r * math.cos(a), BEANS[1] + 0.035 * ((i * 5) % 4) - 0.05, BEANS[2] + 0.45 * r * math.sin(a)), 0.055, rings=4, seg=8)
    beans.finish()

    n = Node(coll, 'gauge_needle', GAUGE)
    a = math.radians(NEEDLE_REST)
    u, v = math.sin(a), math.cos(a)          # the reader's right is ship -x
    def N(r, s, o):
        return (GAUGE[0] - u * r - v * s, GAUGE[1] + v * r - u * s, GAUGE[2] - o)
    pts = [N(r, s, o) for o in (0.0, 0.014) for r, s in ((-0.07, -0.038), (0.225, -0.007), (0.225, 0.007), (-0.07, 0.038))]
    n.solid(m('dark'), pts, [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    ball(n, m('dark'), (GAUGE[0], GAUGE[1], GAUGE[2] - 0.04), 0.045)
    n.finish()

    # The flap hangs from its hinge and rests ajar: it turns about glTF Z (ship x), positive opens.
    f = Node(coll, 'flap', HINGE, rest=Matrix.Rotation(math.radians(FLAP_AJAR), 4, (0, -1, 0)))
    x, y, z = HINGE
    f.box(m('repair_dark'), (x - 0.155, y - 0.32, z - 0.012), (x + 0.155, y - 0.006, z + 0.012))
    f.box(m('accent'), (x - 0.17, y - 0.34, z - 0.02), (x + 0.17, y - 0.28, z + 0.014))
    for k in range(3):
        f.box(m('dark'), (x - 0.11, y - 0.10 - 0.055 * k, z - 0.018), (x + 0.11, y - 0.07 - 0.055 * k, z - 0.011))
    f.box(m('dark'), (x - 0.155, y - 0.022, z - 0.022), (x + 0.155, y + 0.008, z + 0.022))
    f.finish()

    # The coffee: a stream as thick as a thumb and a half, growing down from the spout.
    d = Node(coll, 'stream', SPOUT)
    drop = SPOUT[1] - TRAY - 0.006
    d.turned('starter_coffee_drop', [(0.036, 0.0), (0.050, -0.06), (0.036, -0.14), (0.052, -0.23), (0.040, -drop + 0.04), (0.056, -drop)], SPOUT, 'up', n=12)
    d.finish()
    s = Node(coll, 'splash', (SPOUT[0], TRAY + 0.004, SPOUT[2]))
    s.turned('starter_coffee_drop', [(0.07, 0.0), (0.05, 0.012), (0.02, 0.016)], (SPOUT[0], TRAY + 0.004, SPOUT[2]), 'up', n=12)
    for i in range(7):
        a = i * 2 * math.pi / 7
        ball(s, 'starter_coffee_drop', (SPOUT[0] + 0.075 * math.cos(a), TRAY + 0.05 + 0.025 * (i % 3), SPOUT[2] + 0.075 * math.sin(a)), 0.022, rings=4, seg=8)
    s.finish()

    steam = steam_material()
    for i, (mouth, seed) in enumerate(((MOUTH, 0.0), (MOUTH, 2.3), (TOP_MOUTH, 4.1))):
        s = Node(coll, f'steam_{i + 1}', mouth)
        puff(s, steam, mouth, PUFF, seed)
        puff(s, steam, mouth, PUFF * 0.66, seed + 1.7)
        s.finish()

    e = bpy.data.objects.new('mug_drop', None)
    e.empty_display_size = 0.1
    e.matrix_basis = (Matrix.Translation(ship(*MUG_DROP)) @ Matrix.Rotation(math.radians(MUG_TILT), 4, 'X')
                      @ Matrix.Rotation(math.radians(MUG_YAW), 4, 'Z'))
    coll.objects.link(e)


# ---------------------------------------------------------------- timeline
# Offsets from each node's rest pose in the node's glTF axes (y up, face normal +z, +x toward the bow).

def timeline():
    t = {}

    def track(node, channel, keys):
        t.setdefault(node, {})[channel] = [[round(k[0], 3), *[round(v, 4) for v in k[1:]]] for k in keys]

    def y(keys):
        return [(a, 0, b, 0) for a, b in keys]

    # Button: rises (anticipation), slams 15 cm down with a squash, STAYS down while the machine works,
    # pops back up past its rest when the coffee is done.
    track('button', 'translation', y([(0, 0), (0.14, 0.085), (0.24, -0.18), (0.32, -0.13), (0.40, -0.175), (5.30, -0.175), (5.42, 0.11), (5.54, -0.03), (5.66, 0.025), (5.76, 0), (DURATION, 0)]))
    track('button', 'scale', [(0, 1, 1, 1), (0.14, 0.9, 1.15, 0.9), (0.24, 1.06, 0.6, 1.06), (0.34, 0.95, 1.08, 0.95), (0.44, 1, 1, 1),
                              (5.30, 1, 1, 1), (5.42, 0.88, 1.22, 0.88), (5.54, 1.05, 0.86, 1.05), (5.70, 1, 1, 1), (DURATION, 1, 1, 1)])
    # Hopper: crouches, springs up in its collar, shakes hard while it grinds, sags with relief.
    pos, rot, scl = [(0, 0), (0.30, 0), (0.55, 0), (0.72, 0.085)], [(0, 0), (0.55, 0)], [(0, 1, 1, 1), (0.30, 1, 1, 1), (0.55, 1.12, 0.80, 1.12), (0.72, 0.92, 1.14, 0.92)]
    k, now = 0, 0.86
    while now < 2.70:
        amp = 1.0 if now < 2.35 else (2.82 - now) / 0.5
        s = 1 if k % 2 else -1
        pos.append((now, 0.07 * amp + 0.02 * (k % 2) * amp))
        rot.append((now, 11.5 * s * amp))
        scl.append((now, 1.0 + 0.05 * s * amp, 1.0 - 0.07 * s * amp, 1.0 + 0.05 * s * amp))
        k, now = k + 1, now + 0.13
    pos += [(2.85, 0), (3.95, 0), (4.05, 0.075), (4.18, 0.02), (4.30, 0.04), (4.45, 0), (5.25, 0), (5.45, 0), (DURATION, 0)]
    rot += [(2.85, 0), (3.95, 0), (4.05, -9), (4.18, 6), (4.30, -3), (4.45, 0), (DURATION, 0)]
    scl += [(2.85, 1, 1, 1), (3.95, 1.08, 0.86, 1.08), (4.08, 0.93, 1.12, 0.93), (4.30, 1, 1, 1), (5.25, 1, 1, 1), (5.45, 1.10, 0.84, 1.10), (5.65, 0.97, 1.05, 0.97), (5.80, 1, 1, 1), (DURATION, 1, 1, 1)]
    track('hopper', 'translation', y(pos))
    track('hopper', 'rotation', [(a, b, 0, 0) for a, b in rot])
    track('hopper', 'scale', scl)
    # Lid: clacks like a mouth, hinged at the back; flies wide with the bang; slams shut at the end.
    lid = [(0, 0), (0.55, 0), (0.72, 0), (0.90, 15), (1.04, 0), (1.12, 3), (1.20, 0), (1.38, 17), (1.54, 0), (1.70, 0), (1.90, 19), (2.08, 2), (2.20, 16), (2.34, 0),
           (2.55, 19), (2.72, 0), (2.80, 4), (2.90, 0), (3.95, 0), (4.10, 22), (4.28, 10), (4.45, 20), (4.62, 0), (4.70, 8), (4.80, 0),
           (5.25, 0), (5.40, 16), (5.52, 0), (5.60, 5), (5.68, 0), (DURATION, 0)]
    track('hopper_lid', 'rotation', [(a, 0, 0, b * 0.72) for a, b in lid])          # the ceiling is close
    # Beans: spit out of the gap, twice while grinding and once with the bang.
    bpos, bscl = [(0, 0, 0, 0)], [(0, 0, 0, 0)]
    for start in (1.24, 1.82, 2.47, 4.02):
        bpos += [(start, 0, 0, 0), (start + 0.17, 0.08, 0.27, 0), (start + 0.34, 0.24, 0.16, 0), (start + 0.46, 0.34, -0.16, 0)]
        bscl += [(start, 0, 0, 0), (start + 0.06, 1, 1, 1), (start + 0.34, 1.1, 1, 1.1), (start + 0.46, 0, 0, 0)]
    track('beans', 'translation', bpos + [(DURATION, 0, 0, 0)])
    track('beans', 'scale', bscl + [(DURATION, 0, 0, 0)])
    # Needle: clockwise is negative about +x. Climbs in jerks, slams into the red and rattles, drops, bounces.
    keys = [(0, 0), (0.45, 0), (0.60, 14), (1.20, -62), (1.40, -42), (2.00, -115), (2.20, -96), (2.80, -175), (3.00, -158), (3.35, -232)]
    keys += [(3.35 + 0.075 * i, -212 if i % 2 else -250) for i in range(1, 9)]
    keys += [(4.05, -255), (4.45, 16), (4.62, -46), (4.80, 8), (4.95, -16), (5.10, 0), (DURATION, 0)]
    track('gauge_needle', 'rotation', [(a, b, 0, 0) for a, b in keys])
    # Flap: taps, rattles wider and wider, bursts open, clacks, slams, and is left ajar as ever.
    flap = [(0, 0), (1.95, 0), (2.02, 14), (2.10, -6), (2.20, 0)]
    for i in range(10):
        flap.append((2.75 + 0.115 * i, 9 + 3 * i if i % 2 == 0 else -8))
    flap += [(3.90, -9), (4.04, 88), (4.18, 34), (4.32, 80), (4.48, 28), (4.62, 66), (4.80, -9), (4.92, 30), (5.04, -9), (5.14, 10), (5.24, 0), (DURATION, 0)]
    track('flap', 'rotation', [(a, 0, 0, b) for a, b in flap])
    # Stream: coughs once, then pours (growing down from the spout) and wobbles; a last spurt.
    st = [(0, 0, 0, 0), (2.55, 0, 0, 0), (2.62, 1.0, 0.35, 1.0), (2.72, 0, 0, 0), (2.85, 1.2, 0.1, 1.2), (3.02, 1.35, 1, 1.35)]
    st += [(3.02 + 0.11 * i, 1.35 if i % 2 == 0 else 0.85, 1, 0.85 if i % 2 == 0 else 1.35) for i in range(1, 9)]
    st += [(4.05, 0.3, 1, 0.3), (4.10, 0, 0, 0), (4.48, 0, 0, 0), (4.56, 1.1, 1, 1.1), (4.68, 0.6, 1, 0.6), (4.72, 0, 0, 0), (DURATION, 0, 0, 0)]
    track('stream', 'scale', st)
    sp = [(0, 0, 0, 0), (2.95, 0, 0, 0)]
    for i in range(6):
        a = 3.02 + 0.18 * i
        sp += [(a, 0.45, 0.5, 0.45), (a + 0.12, 1.15, 1.5, 1.15), (a + 0.17, 1.3, 0.4, 1.3)]
    sp += [(4.12, 0, 0, 0), (4.55, 0, 0, 0), (4.62, 0.9, 1.3, 0.9), (4.74, 0, 0, 0), (DURATION, 0, 0, 0)]
    track('splash', 'scale', sp)
    # Steam: two big puffs leave the hatch fast and drift up past the gauge's right side into the room,
    # a small one off the top when it is done. Each swells and then shrinks away.
    for i, (start, dur, size, path) in enumerate((
            (3.98, 1.10, 2.0, ((0.18, 0.30, 0.10, 0.10), (0.50, 0.48, 0.42, 0.22), (1.0, 0.58, 0.86, 0.34))),
            (4.34, 1.10, 1.7, ((0.18, 0.28, 0.04, 0.0), (0.50, 0.42, 0.30, 0.04), (1.0, 0.48, 0.70, 0.08))),
            (5.38, 0.55, 1.4, ((0.40, 0.05, 0.10, 0.0), (1.0, 0.14, 0.20, 0.0))))):
        p = [(start, 0, 0, 0)] + [(start + dur * f, x, up, z) for f, x, up, z in path]
        s = [(start, 0, 0, 0)] + [(start + dur * f, size * k, size * k, size * k) for f, k in ((0.15, 0.45), (0.40, 0.8), (0.65, 1.0), (0.85, 0.7))] + [(start + dur, 0, 0, 0)]
        track(f'steam_{i + 1}', 'translation', [(0, 0, 0, 0)] + p + [(DURATION, 0, 0, 0)])
        track(f'steam_{i + 1}', 'scale', [(0, 0, 0, 0)] + s + [(DURATION, 0, 0, 0)])
    # The mug (the game's own mug.glb, shown from `mug_shown_at`): falls out, squashes, hops, rocks, stays crooked.
    track('mug_drop', 'translation', y([(0, 0.13), (4.90, 0.13), (5.06, 0), (5.22, 0.11), (5.38, 0.012), (5.52, 0.03), (5.66, 0.006), (5.80, 0), (DURATION, 0)]))
    track('mug_drop', 'rotation', [(a, 0, 0, b) for a, b in ((0, 0), (5.06, 0), (5.22, 9), (5.38, -11), (5.52, 8), (5.66, -4), (5.80, 0), (DURATION, 0))])
    track('mug_drop', 'scale', [(0, 1, 1, 1), (4.90, 0.8, 1.2, 0.8), (5.06, 1.28, 0.68, 1.28), (5.22, 0.9, 1.12, 0.9), (5.38, 1.1, 0.9, 1.1), (5.55, 1, 1, 1), (DURATION, 1, 1, 1)])
    cues = [(0.14, 'button_creak'), (0.24, 'button_slam'), (0.55, 'hopper_inhale'), (0.72, 'grinder_start'), (0.90, 'lid_clack'), (1.38, 'lid_clack'),
            (1.90, 'lid_clack'), (2.02, 'flap_tap'), (2.55, 'spout_cough'), (2.55, 'lid_clack'), (2.75, 'flap_rattle'), (2.82, 'grinder_stop'), (2.85, 'pour_start'),
            (3.35, 'pressure_whine'), (4.04, 'flap_bang_open'), (4.04, 'steam_blast'), (4.10, 'pour_stop'), (4.56, 'last_spurt'), (4.80, 'flap_slam'),
            (5.06, 'mug_clunk'), (5.30, 'button_pop'), (5.38, 'mug_wobble'), (5.40, 'steam_sigh'), (5.55, 'done_ding')]
    return dict(version=1, model='ship/starter_trial/coffee_machine.glb', duration=DURATION,
                units='offsets from the rest pose, node glTF axes: translation m (added), rotation deg (rest * EulerRot::XYZ), scale (multiplies); linear between keys',
                hidden_at_rest=['beans', 'stream', 'splash', 'steam_1', 'steam_2', 'steam_3'], mug_shown_at=4.90,
                tracks=t, cues=[dict(t=a, name=b) for a, b in sorted(cues)])


def sample(keys, when):
    if when <= keys[0][0]:
        return keys[0][1:]
    for a, b in zip(keys, keys[1:]):
        if when <= b[0]:
            u = (when - a[0]) / max(b[0] - a[0], 1e-9)
            return [x + (y - x) * u for x, y in zip(a[1:], b[1:])]
    return keys[-1][1:]


def pose(objs, rest, tl, when):
    """Set every node of `tl` to its pose at `when` (glTF offsets -> Blender)."""
    for name, ch in tl['tracks'].items():
        o = objs[name]
        loc, rot, scale = rest[name]
        tx, ty, tz = sample(ch['translation'], when) if 'translation' in ch else (0, 0, 0)
        rx, ry, rz = sample(ch['rotation'], when) if 'rotation' in ch else (0, 0, 0)
        sx, sy, sz = sample(ch['scale'], when) if 'scale' in ch else (1, 1, 1)
        q = (Matrix.Rotation(math.radians(rx), 4, 'X') @ Matrix.Rotation(math.radians(ry), 4, 'Z')
             @ Matrix.Rotation(math.radians(rz), 4, (0, -1, 0))).to_quaternion()
        o.rotation_mode = 'QUATERNION'
        o.location = loc + Vector((tx, -tz, ty))
        o.rotation_quaternion = rot @ q
        o.scale = Vector((scale.x * sx, scale.y * sz, scale.z * sy))
    bpy.context.view_layer.update()


def tree(o):
    me = o.data
    me.calc_loop_triangles()
    return BVHTree.FromPolygons([o.matrix_world @ v.co for v in me.vertices], [tuple(t.vertices) for t in me.loop_triangles])


def check(coll, tl, out):
    names = {o.name for o in coll.objects}
    for name in list(tl['tracks']) + tl['hidden_at_rest']:
        if name not in names:
            problem(f'timeline names a node the glb does not have: {name}')
    for name, ch in tl['tracks'].items():
        for c, keys in ch.items():
            ts = [k[0] for k in keys]
            if ts != sorted(ts) or ts[0] < 0 or ts[-1] > DURATION:
                problem(f'{name}.{c}: key times out of order or out of range {ts}')
    before, mats = set(bpy.data.objects), set(bpy.data.materials)
    for f in ('interior.glb', 'hull.glb'):
        bpy.ops.import_scene.gltf(filepath=str(out / f))
    bpy.context.view_layer.update()
    static = []
    centre = ship(-5.8, 1.4, -3.4)
    for o in [o for o in bpy.data.objects if o not in before and o.type == 'MESH']:
        me = o.data
        me.calc_loop_triangles()
        vs = [o.matrix_world @ v.co for v in me.vertices]
        tris = [tuple(t.vertices) for t in me.loop_triangles
                if (sum((vs[i] for i in t.vertices), Vector()) / 3 - centre).length < 3.0]
        if tris:
            static.append((o.name, BVHTree.FromPolygons(vs, tris)))
    objs = {o.name: o for o in coll.objects}
    rest = {n: (o.location.copy(), o.matrix_basis.to_quaternion(), o.scale.copy()) for n, o in objs.items()}
    hits = {}
    steps = int(DURATION * 30)
    for i in range(steps + 1):
        when = i / 30
        pose(objs, rest, tl, when)
        for name, o in objs.items():
            if o.type != 'MESH' or min(o.matrix_world.to_scale()) < 0.05:
                continue
            tr = tree(o)
            for sname, st in static:
                if tr.overlap(st):
                    hits.setdefault((name, sname), []).append(round(when, 2))
    for (name, sname), times in hits.items():
        problem(f'{name} passes through {sname} at t = {times[0]} .. {times[-1]} ({len(times)} samples)')
    print(f'swept {steps + 1} poses of {len(objs)} nodes against {[s for s, _ in static]}: {len(hits)} collisions')
    pose(objs, rest, tl, 0.0)
    for n, o in objs.items():                      # leave the nodes as they rest
        o.location, o.rotation_quaternion, o.scale = rest[n]
    for o in [o for o in bpy.data.objects if o not in before]:
        bpy.data.objects.remove(o)
    for mat in [x for x in bpy.data.materials if x not in mats]:
        bpy.data.materials.remove(mat)        # an imported starter_palette would be reused by the export


BREW_AIM = (-5.55, 5.10, -3.60)          # the button cap (ship frame)
BREW_SPOT = (-5.55, MAIN, -4.45)         # where one stands to press it


def check_aim(out):
    """The button is aimed at like the other controls (hull.check_aims): outside every collider, in sight
    from eye height 1.65 on its spot, within 2.2 m; the spot itself is free for a walker."""
    import hull
    geo = json.loads((out / 'geometry.json').read_text())
    solid = hull.boxes_from_manifest(geo) + hull.boxes_from_manifest(json.loads((out / 'interior_colliders.json').read_text()))
    eye = (BREW_SPOT[0], BREW_SPOT[1] + 1.65, BREW_SPOT[2])
    d = [BREW_AIM[i] - eye[i] for i in range(3)]
    dist = math.hypot(*d)
    inside = hull.inside_any(solid, BREW_AIM, pad=0.005)
    _, hit = hull.ray_boxes(solid, eye, [c / dist for c in d], tmax=dist)
    # The walker's cylinder (r 0.35, 1.8 m), sampled.
    body = [(BREW_SPOT[0] + 0.35 * math.cos(a * math.pi / 8), MAIN + h, BREW_SPOT[2] + 0.35 * math.sin(a * math.pi / 8)) for a in range(16) for h in (0.1, 0.5, 0.9, 1.4, 1.8)]
    blocked = next((b for b in (hull.inside_any(solid, p) for p in body) if b), None)
    for what, b in (('aim brew_button is inside collider', inside), ('aim brew_button is hidden by', hit), ('the brew spot is blocked by', blocked)):
        if b:
            problem(f'{what} {b["name"]}')
    if dist > 2.2:
        problem(f'aim brew_button is {dist:.2f} m from its spot')
    if not (inside or hit or blocked):
        print(f'aim brew_button: in sight of {BREW_SPOT}, {dist:.2f} m')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    a = ap.parse_args(argv)
    out = Path(a.out)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = bpy.data.collections.new('coffee')
    bpy.context.scene.collection.children.link(coll)
    K.R.MATERIALS['starter_coffee_drop'] = ('5a2f12', 0.25, 0.0, 0.0, 1.0)
    build(coll)
    tl = timeline()
    check(coll, tl, out)
    check_aim(out)
    objs = list(coll.objects)
    bpy.context.view_layer.update()
    palette.export(objs, out / 'coffee_machine.glb')
    lines = json.dumps(tl, indent=1)
    import re
    lines = re.sub(r'\[\s+(-?[\d.]+(?:,\s+-?[\d.]+)+)\s+\]', lambda mm: '[' + ', '.join(x.strip() for x in mm.group(1).split(',')) + ']', lines)
    (out / 'coffee_machine.json').write_text(lines + '\n')
    prims = sum(len(o.data.materials) for o in objs if o.type == 'MESH')
    tris = 0
    for o in objs:
        if o.type == 'MESH':
            o.data.calc_loop_triangles()
            tris += len(o.data.loop_triangles)
    print(f'coffee_machine.glb: {prims} primitives, {tris} triangles')
    if prims > 14:
        problem(f'{prims} primitives (budget 14)')
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


if __name__ == '__main__':
    main()
