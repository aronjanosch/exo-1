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
import reactor as K  # noqa: E402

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
    p.inputs['Alpha'].default_value = 0.72
    p.inputs['Roughness'].default_value = 1.0
    p.inputs['Emission Color'].default_value = c
    p.inputs['Emission Strength'].default_value = 0.22      # no bounce light in the game: it must stay white
    mat.surface_render_method = 'BLENDED'
    mat.diffuse_color = c
    return name


BUTTON = (FACE + 0.048, L.COFFEE_BUTTON[0], L.COFFEE_BUTTON[1])
GAUGE = (FACE + 0.024, L.COFFEE_GAUGE[0], L.COFFEE_GAUGE[1])
HINGE = (FACE + 0.032, L.COFFEE_FLAP[0], L.COFFEE_FLAP[1])
SPOUT = (-5.18, 0.948, -3.0)
HOPPER = (-5.85, 1.802, -3.0)
LID = (-5.775, 2.36, -3.035)
MOUTH = (FACE + 0.075, 1.18, L.COFFEE_FLAP[1])
# The brewed mug: on the drip tray, a little crooked; yaw turns the print to the room.
MUG_DROP = (-5.19, 0.6115, -3.0)
MUG_YAW, MUG_TILT = 107.0, 7.0


def build(coll):
    interior.make_materials()
    b = Node(coll, 'button', BUTTON)
    b.turned(m('alarm'), [(0.078, 0.0), (0.078, 0.036), (0.062, 0.056), (0.030, 0.068)], BUTTON, 'x', n=16)
    b.turned(m('sign_ink'), [(0.028, 0.0685), (0.018, 0.0715)], BUTTON, 'x', n=10)
    b.finish()

    h = Node(coll, 'hopper', HOPPER)
    lo, hi = (-6.14, -5.56, -3.24, -2.76), (-6.30, -5.25, -3.47, -2.60)     # x0, x1, z0, z1 at foot and mouth
    pts = [(x, y, z) for (x0, x1, z0, z1), y in ((lo, 1.802), (hi, 2.32)) for x, z in ((x0, z0), (x1, z0), (x1, z1), (x0, z1))]
    h.solid(m('metal'), pts, [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    h.box(m('accent'), (hi[0] - 0.012, 2.30, hi[2] - 0.012), (hi[1] + 0.012, 2.36, hi[3] + 0.012))
    # A bean window on the front: the beans are what jumps about, the eye reads the shake off the frame.
    fx = lambda up: lo[1] + (hi[1] - lo[1]) * (up - 1.802) / 0.518
    def plate(mat, y0, y1, z0, z1, off):
        h.solid(mat, [(fx(y) + o, y, z) for o in (off - 0.012, off) for y, z in ((y0, z0), (y0, z1), (y1, z1), (y1, z0))],
                [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    plate(m('dark'), 1.92, 2.22, -3.18, -2.82, 0.014)
    plate(m('sign_ink'), 1.945, 2.195, -3.155, -2.845, 0.020)
    for i, (y, z) in enumerate(((1.975, -3.12), (1.98, -3.05), (1.97, -2.97), (1.985, -2.89), (2.02, -3.085), (2.025, -3.0), (2.015, -2.925), (2.06, -3.04), (2.14, -2.93))):
        h.turned(m('strap') if i % 3 == 0 else m('crate'), [(0.030, 0.0), (0.032, 0.008), (0.018, 0.016)], (fx(y) + 0.02 + 0.0007 * i, y, z), 'x', n=8)
    h.finish()

    lid = Node(coll, 'hopper_lid', LID, parent='hopper')
    lid.box(m('dark'), (hi[0] + 0.02, 2.362, hi[2] + 0.02), (hi[1] - 0.02, 2.43, hi[3] - 0.02))
    lid.turned(m('alarm'), [(0.05, 0.068), (0.04, 0.09), (0.075, 0.10), (0.075, 0.13), (0.04, 0.15)], LID, 'up', n=12)
    lid.finish()

    n = Node(coll, 'gauge_needle', GAUGE, rest=None)
    a = math.radians(NEEDLE_REST)
    u, v = math.sin(a), math.cos(a)          # reader's right is ship -z
    def N(r, s, o):
        return (GAUGE[0] + o, GAUGE[1] + v * r - u * s, GAUGE[2] - u * r - v * s)
    pts = [N(r, s, o) for o in (0.0, 0.006) for r, s in ((-0.022, -0.012), (0.080, -0.002), (0.080, 0.002), (-0.022, 0.012))]
    n.solid(m('alarm'), pts, [(0, 1, 2, 3), (4, 7, 6, 5), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    n.turned(m('dark'), [(0.018, -0.004), (0.018, 0.012), (0.008, 0.018)], GAUGE, 'x', n=10)
    n.finish()

    # The flap hangs from its hinge and rests ajar: rotation about glTF X (= Blender X), negative opens.
    f = Node(coll, 'flap', HINGE, rest=Matrix.Rotation(math.radians(-FLAP_AJAR), 4, 'X'))
    x, y, z = HINGE
    f.box(m('repair'), (x - 0.006, y - 0.232, z - 0.11), (x + 0.006, y - 0.004, z + 0.11))
    for k in range(3):
        f.box(m('dark'), (x + 0.006, y - 0.082 - 0.045 * k, z - 0.075), (x + 0.010, y - 0.064 - 0.045 * k, z + 0.075))
    f.turned(m('accent'), [(0.022, 0.006), (0.024, 0.024), (0.012, 0.034)], (x, y - 0.205, z), 'x', n=10)
    f.turned(m('dark'), [(0.014, -0.012), (0.014, 0.012)], (x, y - 0.005, z), 'x', n=8)
    f.finish()

    d = Node(coll, 'drip', SPOUT)
    d.turned('starter_coffee_drop', [(0.001, 0.0), (0.015, -0.022), (0.026, -0.038), (0.021, -0.053), (0.001, -0.060)], SPOUT, 'up', n=10)
    d.finish()

    steam = steam_material()
    for i, seed in enumerate((0.0, 1.9, 4.1)):
        s = Node(coll, f'steam_{i + 1}', MOUTH)
        for j, (dx, dy, dz, r) in enumerate(((0.0, 0.0, 0.0, 0.050), (0.012, 0.030, 0.040, 0.036), (0.006, 0.026, -0.038, 0.032))):
            c = (MOUTH[0] + dx, MOUTH[1] + dy, MOUTH[2] + dz * math.cos(seed))
            s.turned(steam, [(r * math.sin(math.pi * k / 6) + 0.001, -r * math.cos(math.pi * k / 6)) for k in range(7)], c, 'up', n=10)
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

    # Button: a little bulge (anticipation), in with a squash, held, springs out past rest.
    track('button', 'translation', [(0, 0, 0, 0), (0.10, 0, 0, 0.014), (0.20, 0, 0, -0.046), (0.55, 0, 0, -0.046), (0.68, 0, 0, 0.018), (0.80, 0, 0, -0.008), (0.90, 0, 0, 0)])
    track('button', 'scale', [(0, 1, 1, 1), (0.20, 1.06, 1.06, 0.9), (0.55, 1.06, 1.06, 0.9), (0.68, 0.96, 0.96, 1.08), (0.90, 1, 1, 1)])
    # Hopper: crouches, shakes while it grinds, winds down, gives one last shudder with the hiss.
    pos, rot, scl = [(0, 0, 0, 0), (0.35, 0, 0, 0)], [(0, 0, 0, 0), (0.35, 0, 0, 0)], [(0, 1, 1, 1), (0.30, 1, 1, 1), (0.45, 1.05, 0.93, 1.05), (0.60, 0.98, 1.04, 0.98), (0.75, 1, 1, 1)]
    k, now = 0, 0.55
    while now < 2.75:
        amp = min(1.0, (now - 0.35) / 0.6) * (1.0 if now < 2.3 else (2.8 - now) / 0.5)
        s = 1 if k % 2 else -1
        pos.append((now, 0.012 * s * amp, (0.022 + 0.008 * (k % 2)) * amp, 0.006 * (1 if k % 4 < 2 else -1) * amp))
        rot.append((now, 1.4 * amp * (1 if k % 3 else -1), 0, -3.0 * s * amp))
        k, now = k + 1, now + 0.09
    for when, a in ((2.85, 0.0), (3.95, 0.0), (4.05, 1.0), (4.15, -0.7), (4.25, 0.35), (4.4, 0.0), (DURATION, 0.0)):
        pos.append((when, 0.008 * a, 0.02 * abs(a), 0))
        rot.append((when, 0, 0, -2.0 * a))
    track('hopper', 'translation', pos)
    track('hopper', 'rotation', rot)
    track('hopper', 'scale', scl + [(DURATION, 1, 1, 1)])
    # Lid: three hops, each higher; the last one lands askew and rattles back.
    lift, tip = [(0, 0, 0, 0)], [(0, 0, 0, 0)]
    for land, high, roll in ((1.15, 0.055, 4.0), (1.80, 0.085, -7.0), (2.55, 0.125, 13.0)):
        lift += [(land - 0.28, 0, 0, 0), (land - 0.14, 0, high, 0), (land, 0, 0, 0), (land + 0.07, 0, high * 0.18, 0), (land + 0.13, 0, 0, 0)]
        tip += [(land - 0.28, 0, 0, 0), (land - 0.14, 0, 0, roll), (land, 0, 0, -roll * 0.3), (land + 0.13, 0, 0, 0)]
    lift.append((DURATION, 0, 0, 0))
    tip.append((DURATION, 0, 0, 0))
    track('hopper_lid', 'translation', lift)
    track('hopper_lid', 'rotation', tip)
    # Needle: clockwise is negative about +z. Climbs, hesitates, pegs in the red and shivers, drops, bounces.
    keys = [(0, 0), (0.9, 0), (1.0, 6), (1.8, -80), (2.1, -68), (2.5, -75), (3.2, -165), (3.4, -155), (3.7, -215)]
    keys += [(3.7 + 0.06 * i, -228 if i % 2 else -240) for i in range(1, 8)]
    keys += [(4.6, 8), (4.75, -28), (4.9, 4), (5.0, -8), (5.1, 0), (DURATION, 0)]
    track('gauge_needle', 'rotation', [(a, 0, 0, b) for a, b in keys])
    # Flap: rattles harder, bursts open with the steam, slams, bounces and settles ajar as before.
    flap = [(0, 0), (1.9, 0), (2.0, -3), (2.1, 3), (2.2, 0)]
    for i in range(12):
        flap.append((2.6 + 0.105 * i, (-1.4 * i - 3) if i % 2 == 0 else min(9.0, 2 + i)))
    flap += [(3.86, 9), (3.98, -62), (4.10, -44), (4.22, -54), (4.45, -42), (4.66, 9), (4.78, -16), (4.90, 9), (5.02, -5), (5.12, 4), (5.25, 0), (DURATION, 0)]
    track('flap', 'rotation', [(a, b, 0, 0) for a, b in flap])
    # Drip: three fat drops swell, fall to the tray and splat.
    fall = -(SPOUT[1] - 0.601)
    pos, scl = [(0, 0, 0, 0)], [(0, 0, 0, 0)]
    for start in (2.75, 3.35, 3.95):
        pos += [(start, 0, 0, 0), (start + 0.28, 0, 0, 0), (start + 0.46, 0, fall + 0.078, 0), (start + 0.50, 0, fall + 0.018, 0), (start + 0.58, 0, fall + 0.012, 0), (start + 0.59, 0, 0, 0)]
        scl += [(start, 0, 0, 0), (start + 0.22, 1, 1, 1), (start + 0.28, 0.9, 1.3, 0.9), (start + 0.46, 0.9, 1.2, 0.9), (start + 0.50, 2.0, 0.25, 2.0), (start + 0.58, 2.3, 0.15, 2.3), (start + 0.59, 0, 0, 0)]
    pos.append((DURATION, 0, 0, 0))
    scl.append((DURATION, 0, 0, 0))
    track('drip', 'translation', pos)
    track('drip', 'scale', scl)
    for i, (start, side) in enumerate(((3.96, 0.10), (4.18, -0.09), (4.42, 0.03))):
        p = [(0, 0, 0, 0), (start, 0, 0, 0), (start + 0.25, side * 1.2, 0.08, 0.27), (start + 0.95, side * 2.4, 0.48, 0.42), (DURATION, 0, 0, 0)]
        s = [(0, 0, 0, 0), (start, 0.0, 0.0, 0.0), (start + 0.06, 0.9, 0.9, 0.9), (start + 0.40, 2.5, 2.5, 2.5), (start + 0.70, 3.0, 3.0, 3.0), (start + 0.95, 0, 0, 0), (DURATION, 0, 0, 0)]
        track(f'steam_{i + 1}', 'translation', p)
        track(f'steam_{i + 1}', 'scale', s)
    # The mug (the game's own mug.glb, shown from `mug_shown_at`): falls out, squashes, rocks, stays crooked.
    track('mug_drop', 'translation', [(0, 0, 0.14, 0), (4.90, 0, 0.14, 0), (5.08, 0, 0, 0), (5.20, 0, 0.040, 0), (5.34, 0, 0.012, 0), (5.48, 0, 0.008, 0), (5.62, 0, 0.003, 0), (5.76, 0, 0, 0), (DURATION, 0, 0, 0)])
    track('mug_drop', 'rotation', [(0, 0, 0, 0), (4.90, 0, 0, 0), (5.08, 0, 0, 0), (5.20, 0, 0, 5), (5.34, 0, 0, -8), (5.48, 0, 0, 5), (5.62, 0, 0, -2), (5.76, 0, 0, 0), (DURATION, 0, 0, 0)])
    track('mug_drop', 'scale', [(0, 1, 1, 1), (4.90, 0.9, 1.15, 0.9), (5.08, 1.14, 0.84, 1.14), (5.20, 0.96, 1.05, 0.96), (5.34, 1, 1, 1), (DURATION, 1, 1, 1)])
    cues = [(0.18, 'button_clunk'), (0.55, 'button_release'), (0.45, 'grinder_start'), (1.15, 'lid_clink'), (1.80, 'lid_clink'),
            (2.55, 'lid_clank_big'), (2.60, 'flap_rattle'), (2.75, 'grinder_stop'), (2.90, 'pressure_rise'), (3.25, 'drip'), (3.85, 'drip'),
            (3.96, 'flap_bang_open'), (3.96, 'steam_hiss'), (4.45, 'drip'), (4.66, 'flap_slam'), (5.08, 'mug_clunk'), (5.20, 'mug_wobble'), (5.65, 'done_ding')]
    return dict(version=1, model='ship/starter_trial/coffee_machine.glb', duration=DURATION,
                units='offsets from the rest pose, node glTF axes: translation m (added), rotation deg (rest * EulerRot::XYZ), scale (multiplies); linear between keys',
                hidden_at_rest=['drip', 'steam_1', 'steam_2', 'steam_3'], mug_shown_at=4.90,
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
    centre = ship(-5.8, 1.5, -3.0)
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
    if prims > 9:
        problem(f'{prims} primitives (budget 9)')
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


if __name__ == '__main__':
    main()
