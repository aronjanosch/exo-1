"""Moving cockpit parts of the starter ship (#399): ship model, terrain-table frame, height dial.

  nice blender -b -t 3 --python-exit-code 1 -P cockpit_ui.py -- --out <dir> [--renders <dir>] [--repo <repo>]

Writes <out>/cockpit_ui.glb. Blender axes: bow +X, port +Y, up +Z. Every node has an identity transform;
its mesh origin is the pivot the game drives it by:
  ship_model_body, ship_model_legs, ship_model_engine_p/_s, ship_model_windows, ship_model_alarm: centre of the four foot soles, sole plane
  ship_model_arm: the model end of the rod (the game puts it in the nose, 0.045 above the soles)
  table_frame, table_brackets: centre of the pin field, on the plane the pins stand on
  speed_body, speed_lamps, hand_speed, hand_cap: the same for the speed dial
  ship_model_dent_1..4: centre of the dent on the ship model (bow port, bow starboard, stern port, stern
    starboard, as `hit_corner`)
  speed_foot: seat space, standing on the port console
  dial_body, hand_height, hand_sink: centre of the dial face (face +Z, 12 o'clock +Y, viewer's right +X)
  dial_clamp: centre of the rail (rail along Y)
Red is reserved for danger: only cui_danger on ship_model_alarm.
"""
import argparse
import math
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

PROBLEMS = []
NODES = ('ship_model_body', 'ship_model_legs', 'ship_model_engine_p', 'ship_model_engine_s', 'ship_model_windows', 'ship_model_alarm', 'ship_model_arm', 'ship_model_flame_p', 'ship_model_flame_s',
         'table_frame', 'table_brackets', 'dial_body', 'dial_clamp', 'hand_height', 'hand_sink',
         'speed_body', 'speed_lamps', 'speed_foot', 'hand_speed', 'hand_cap',
         'ship_model_dent_1', 'ship_model_dent_2', 'ship_model_dent_3', 'ship_model_dent_4')
SHIP_MODEL = NODES[:6]


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def srgb(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


# name: (sRGB colour, roughness, emission strength)
MATS = {
    'orange': ((0.95, 0.50, 0.15), 0.5, 0.0),
    'dark': ((0.10, 0.11, 0.12), 0.6, 0.0),
    'pale': ((0.86, 0.85, 0.78), 0.6, 0.0),
    'yellow': ((0.98, 0.78, 0.10), 0.45, 0.0),
    'metal': ((0.55, 0.56, 0.58), 0.35, 0.0),
    'cream': ((0.95, 0.93, 0.83), 0.55, 0.0),
    'teal': ((0.35, 0.55, 0.52), 0.6, 0.0),
    'ink': ((0.07, 0.07, 0.08), 0.5, 0.0),
    'window': ((1.0, 0.90, 0.58), 0.25, 1.1),
    'glow': ((1.0, 0.38, 0.0), 0.45, 0.22),
    'flame': ((1.0, 0.50, 0.0), 0.5, 1.0),
    'danger': ((0.46, 0.04, 0.03), 0.35, 0.0),   # unlit: the game lights it on an alarm
}
M = {}


def make_materials():
    for key, (col, rough, emit) in MATS.items():
        m = bpy.data.materials.new('cui_' + key)
        lin = srgb(col)
        m.use_nodes = True
        p = m.node_tree.nodes.get('Principled BSDF')
        p.inputs['Base Color'].default_value = (*lin, 1)
        p.inputs['Roughness'].default_value = rough
        p.inputs['Metallic'].default_value = 0.0
        if emit:
            p.inputs['Emission Color'].default_value = (*lin, 1)
            p.inputs['Emission Strength'].default_value = emit
        m.diffuse_color = (*lin, 1)
        M[key] = m


class Node:
    """Primitives (each bevelled on its own) gathered into one mesh object."""

    def __init__(self, name):
        self.name = name
        self.bm = bmesh.new()
        self.slots = []

    def slot(self, mat):
        if mat not in self.slots:
            self.slots.append(mat)
        return self.slots.index(mat)

    def add(self, part, mat, bevel=0.0, closed=True):
        if closed:
            bmesh.ops.remove_doubles(part, verts=part.verts, dist=1e-6)
            bmesh.ops.recalc_face_normals(part, faces=part.faces)
        if bevel:
            size = [max(v.co[i] for v in part.verts) - min(v.co[i] for v in part.verts) for i in range(3)]
            if min(size) < 0.0045:      # a bevel on a sliver is invisible and costs 30 triangles
                bevel = 0.0
        if bevel:
            part.normal_update()
            edges = [e for e in part.edges if len(e.link_faces) == 2 and e.calc_face_angle(0) > math.radians(30)]
            bmesh.ops.bevel(part, geom=edges, offset=bevel, segments=1, profile=0.5, affect='EDGES', clamp_overlap=True)
        idx = self.slot(mat)
        for f in part.faces:
            f.material_index = idx
        me = bpy.data.meshes.new('tmp')
        part.to_mesh(me)
        part.free()
        self.bm.from_mesh(me)
        bpy.data.meshes.remove(me)

    # ---- primitives
    def box(self, mat, centre, size, bevel=0.0, rot=None):
        p = bmesh.new()
        bmesh.ops.create_cube(p, size=1.0)
        bmesh.ops.transform(p, matrix=Matrix.Translation(Vector(centre)) @ (rot or Matrix.Identity(4)) @ Matrix.Diagonal((*size, 1.0)), verts=p.verts)
        self.add(p, mat, bevel)

    def loft(self, mat, rings, bevel=0.0):
        """Closed solid through equal-length rings of 3D points, capped at both ends."""
        p = bmesh.new()
        vs = [[p.verts.new(v) for v in ring] for ring in rings]
        n = len(rings[0])
        for a, b in zip(vs, vs[1:]):
            for i in range(n):
                p.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
        p.faces.new(list(reversed(vs[0])))
        p.faces.new(vs[-1])
        self.add(p, mat, bevel)

    def prism(self, mat, poly, axis, a0, a1, bevel=0.0):
        """2D polygon (the two other axes in x,y,z order) extruded along `axis`."""
        def P(u, v, a):
            return {'x': (a, u, v), 'y': (u, a, v), 'z': (u, v, a)}[axis]
        self.loft(mat, [[P(u, v, a0) for u, v in poly], [P(u, v, a1) for u, v in poly]], bevel)

    def cyl(self, mat, a, b, r1, r2=None, segs=16, bevel=0.0, phase=0.0):
        a, b = Vector(a), Vector(b)
        d = b - a
        q = d.to_track_quat('Z', 'Y').to_matrix()
        r2 = r1 if r2 is None else r2
        rings = []
        for c, r in ((a, r1), (b, r2)):
            rings.append([c + q @ Vector((r * math.cos(phase + 2 * math.pi * i / segs), r * math.sin(phase + 2 * math.pi * i / segs), 0)) for i in range(segs)])
        self.loft(mat, rings, bevel)

    def lathe(self, mat, profile, segs=48):
        """Closed profile of (r, z) points revolved about Z (a ring when no r is 0)."""
        p = bmesh.new()
        vs = [[p.verts.new((r * math.cos(2 * math.pi * i / segs), r * math.sin(2 * math.pi * i / segs), z)) for i in range(segs)] for r, z in profile]
        for k in range(len(vs)):
            a, b = vs[k], vs[(k + 1) % len(vs)]
            for i in range(segs):
                p.faces.new((a[i], a[(i + 1) % segs], b[(i + 1) % segs], b[i]))
        self.add(p, mat)

    def dome(self, mat, centre, r, h, segs=10):
        rings = [[(centre[0] + r * k * math.cos(2 * math.pi * i / segs), centre[1] + r * k * math.sin(2 * math.pi * i / segs), centre[2] + z) for i in range(segs)]
                 for k, z in ((1.0, 0.0), (0.92, h * 0.55), (0.55, h))]
        self.loft(mat, rings)

    def finish(self):
        bm = self.bm
        bm.normal_update()
        for e in bm.edges:
            e.smooth = len(e.link_faces) == 2 and e.calc_face_angle(0) <= math.radians(38)
        for f in bm.faces:
            f.smooth = True
        me = bpy.data.meshes.new(self.name)
        bm.to_mesh(me)
        bm.free()
        for m in self.slots:
            me.materials.append(M[m])
        o = bpy.data.objects.new(self.name, me)
        bpy.context.scene.collection.objects.link(o)
        return o


def mm(*v):
    return tuple(a / 1000 for a in v)


def pts(seq):
    return [mm(*p) for p in seq]


# ------------------------------------------------------------------ the ship model (mm in the calls)

# Low glazed nose in plan (x, |y|): sill and lid share the outline, the glass core sits inside it.
NOSE_OUT = [(60, 37), (96, 37), (122, 21), (122, -21), (96, -37), (60, -37)]
NOSE_CORE = [(60, 34), (95, 34), (118.5, 19.5), (118.5, -19.5), (95, -34), (60, -34)]
GLASS_Z = (49.0, 65.0)


def ship_model_body():
    n = Node('ship_model_body')

    # Dark belly keel: daylight under it, the legs do the standing.
    def keel_ring(x, hw, z0, z1):
        return pts([(x, hw, z1), (x, hw, z0 + 6), (x, hw - 8, z0), (x, -hw + 8, z0), (x, -hw, z0 + 6), (x, -hw, z1)])
    n.loft('dark', [keel_ring(-104, 31, 33, 46), keel_ring(-80, 36, 30, 46), keel_ring(48, 36, 30, 46),
                    keel_ring(86, 30, 34, 46), keel_ring(108, 19, 39, 46)])
    # Spine hull.
    n.prism('orange', [mm(-40, 44), mm(40, 44), mm(40, 70), mm(33, 76), mm(-33, 76), mm(-40, 70)], 'x', -0.108, 0.064, 0.0025)
    # Low glazed nose: chin sill, yellow glazing frame, lid.
    n.prism('orange', [mm(x, y) for x, y in NOSE_OUT], 'z', 0.040, GLASS_Z[0] / 1000, 0.0022)
    n.prism('yellow', [mm(x, y) for x, y in NOSE_CORE], 'z', (GLASS_Z[0] - 1) / 1000, (GLASS_Z[1] + 1) / 1000, 0.001)
    n.prism('orange', [mm(x, y) for x, y in NOSE_OUT], 'z', GLASS_Z[1] / 1000, 0.072, 0.0025)
    n.prism('yellow', [mm(73, 23), mm(101, 23), mm(113, 14), mm(113, -14), mm(101, -23), mm(73, -23)], 'z', 0.0715, 0.0736, 0.0008)
    # Broad wing masses with layered roofs, yellow knee stripe and two dark ribs.
    for s in (1, -1):
        def plan(poly):
            return [mm(x, s * y) for x, y in poly]
        n.prism('orange', plan([(52, 36), (52, 54), (46, 60), (-44, 60), (-58, 46), (-58, 36)]), 'z', 0.042, 0.069, 0.0025)
        n.prism('orange', plan([(54, 38), (54, 56), (47, 63), (-45, 63), (-61, 47), (-61, 38)]), 'z', 0.068, 0.074, 0.0018)
        n.box('yellow', mm(1, s * 58.5, 74.2), mm(84, 5.5, 1.8))
        n.box('yellow', mm(0, s * 60.3, 47.5), mm(86, 1.6, 4.5), 0.0004)
        for x in (32, -36):
            n.box('dark', mm(x, s * 60.8, 56), mm(5, 3, 27), 0.0008)
        # Yellow frames behind the side windows.
        for x in (17, -2, -21):
            n.box('yellow', mm(x, s * 60.2, 59), mm(15, 1.4, 14))
    # Teal repair plate on the port wing roof.
    n.box('teal', mm(-24, 49, 74.4), mm(20, 13, 1.6), 0.0005, Matrix.Rotation(0.07, 4, 'Z'))
    # Spine hump with the hatch field, and the turret drum.
    n.prism('orange', [mm(-27, 75), mm(27, 75), mm(27, 78), mm(21, 82), mm(-21, 82), mm(-27, 78)], 'x', -0.064, 0.046, 0.0018)
    for x, y, mat in ((33, 9, 'teal'), (33, -9, 'dark'), (16, 9, 'dark'), (16, -9, 'teal')):
        n.box(mat, mm(x, y, 82.3), mm(14, 14, 2))
    n.cyl('orange', mm(-18, 0, 80), mm(-18, 0, 86), 0.0165, segs=8, bevel=0.0012, phase=math.pi / 8)
    n.cyl('dark', mm(-18, 0, 86), mm(-18, 0, 89), 0.012, segs=8, bevel=0.0008, phase=math.pi / 8)
    for y in (4.5, -4.5):
        n.box('dark', mm(-2, y, 85), mm(20, 3, 3), 0.0005)
    # Stepped stern: the engine block is the highest step, with radiator fins.
    n.prism('orange', [mm(-44, 74), mm(44, 74), mm(44, 81), mm(36, 87), mm(-36, 87), mm(-44, 81)], 'x', -0.113, -0.058, 0.0022)
    n.box('dark', mm(-85.5, 0, 78), mm(56.5, 89, 2.6), 0.0004)
    for x in (-69, -81, -93):
        n.box('dark', mm(x, 0, 88), mm(5, 56, 4.5))
    n.box('teal', mm(-105, -20, 87.2), mm(11, 18, 1.6), 0.0005)
    # Crooked comms mast with a little dish.
    n.cyl('metal', mm(-104, 24, 86), mm(-108, 27, 107), 0.0018, segs=6)
    n.cyl('cream', mm(-107.2, 26.6, 107), mm(-105, 26.6, 108.2), 0.0085, segs=10, bevel=0.0006)
    # Stern face: cargo door, yellow frame, black ribs, lamps, yellow/black sill.
    n.box('yellow', mm(-108.6, 0, 54.5), mm(3, 40, 33), 0.0009)
    n.box('dark', mm(-110.3, 0, 53), mm(1.6, 30, 27), 0.0004)
    n.box('metal', mm(-111.3, 0, 53), mm(1.0, 1.8, 27), 0.0002)
    for i in range(7):
        n.box('yellow' if i % 2 == 0 else 'dark', mm(-109.6, -21 + 7 * i, 40), mm(5.5, 7, 6))
    for s in (1, -1):
        n.box('dark', mm(-108.8, s * 27, 57), mm(3.2, 5, 36), 0.0009)
        n.box('yellow', mm(-109.5, s * 34.5, 68), mm(3, 5, 4), 0.0006)
    n.box('teal', mm(-108.4, 34.5, 55), mm(1.4, 8, 12), 0.0003)
    n.box('yellow', mm(-113.2, 0, 81.5), mm(1.2, 62, 6))
    return n.finish()


def panes(node, poly, edge, count, z0, z1, margin, proud):
    """Window plates standing proud of one edge of a plan polygon (counter-clockwise or not)."""
    a, b = Vector((*poly[edge], 0)), Vector((*poly[edge + 1], 0))
    d = (b - a).normalized()
    centre = sum((Vector((*p, 0)) for p in poly), Vector()) / len(poly)
    nrm = Vector((-d.y, d.x, 0))
    if nrm.dot((a + b) / 2 - centre) < 0:
        nrm = -nrm
    w = ((b - a).length - margin * (count + 1)) / count
    for i in range(count):
        s = margin + i * (w + margin)
        p, q = a + d * s, a + d * (s + w)
        base = [p - nrm * 0.5, q - nrm * 0.5, q + nrm * proud, p + nrm * proud]
        node.loft('window', [[mm(v.x, v.y, z0) for v in base], [mm(v.x, v.y, z1) for v in base]])


def ship_model_windows():
    n = Node('ship_model_windows')
    for edge, count in ((0, 1), (1, 1), (2, 2), (3, 1), (4, 1)):
        panes(n, NOSE_CORE, edge, count, GLASS_Z[0] + 1.6, GLASS_Z[1] - 1.6, 3.0, 1.8)
    for y in (10.0, -10.0):   # skylight panes on the nose lid
        n.prism('window', [mm(77, y - 8.5), mm(101, y - 8.5), mm(108, y - 6), mm(108, y + 6), mm(101, y + 8.5), mm(77, y + 8.5)], 'z', 0.0726, 0.0750)
    for s in (1, -1):
        for x in (17, -2, -21):
            n.box('window', mm(x, s * 61.2, 59), mm(10.5, 2, 9.5))
    return n.finish()


PADS = [(x, s * 85) for x in (75, -90) for s in (1, -1)]


def ship_model_legs():
    n = Node('ship_model_legs')
    for px, py in PADS:
        s = 1 if py > 0 else -1
        top = Vector((55 if px > 0 else -72, s * 34, 43))
        foot = Vector((px, py, 7))
        knee = top.lerp(foot, 0.55)
        n.cyl('orange', mm(*top), mm(*knee), 0.0100, 0.0090, segs=8)
        n.cyl('pale', mm(*knee.lerp(top, 0.1)), mm(*foot), 0.0064, segs=6)
        n.cyl('dark', mm(*knee.lerp(top, 0.08)), mm(*knee.lerp(foot, 0.12)), 0.0095, segs=8)
        # Pad: yellow rim, cream centre.
        n.cyl('yellow', mm(px, py, 0), mm(px, py, 6), 0.012, segs=12, bevel=0.0016)
        n.cyl('cream', mm(px, py, 4), mm(px, py, 8.2), 0.0085, 0.0070, segs=10)
    return n.finish()


ENGINE_Y, ENGINE_Z = 93.0, 63.0


def ship_model_engine(s):
    n = Node('ship_model_engine_p' if s > 0 else 'ship_model_engine_s')
    y, z = s * ENGINE_Y, ENGINE_Z

    def oct_(mat, x0, x1, r0, r1=None, bevel=0.0):
        n.cyl(mat, mm(x0, y, z), mm(x1, y, z), r0 / 1000, (r1 or r0) / 1000, segs=8, bevel=bevel, phase=math.pi / 8)

    oct_('orange', -108, -55, 22, bevel=0.0022)
    oct_('dark', -105, -97, 23.6)
    oct_('dark', -63, -55, 23.6)
    oct_('orange', -55.5, -48, 21, 15.5)          # intake shoulder
    oct_('yellow', -49, -46, 15.5)
    oct_('dark', -47, -45.2, 11)
    oct_('dark', -116, -107, 14.5, 18)  # nozzle
    oct_('yellow', -117, -115.5, 10.5)
    for x in (-72, -80, -88):
        n.box('dark', mm(x, y, z + 20.6), mm(4.5, 17, 2.6), 0.0006)
    n.box('yellow', mm(-80, y + s * 20.6, z + 2), mm(33, 1.6, 4), 0.0004)
    n.box('teal', mm(-74 if s > 0 else -87, y + s * 20.4, z - 5), mm(14, 1.6, 7), 0.0004)
    # Pylons to the hull, two dark slabs as on the ship.
    for dz, h in ((6.5, 7), (-8, 6)):
        n.box('dark', mm(-77, s * 58, z + dz), mm(30 + dz, 36, h))
    if s < 0:   # the lashed-on spare tank
        n.cyl('teal', mm(-92, y - 17, z - 19), mm(-64, y - 17, z - 19), 0.0058, segs=8, bevel=0.0008)
        for x in (-86, -70):
            n.box('dark', mm(x, y - 15, z - 17), mm(3.5, 12, 11), 0.0006)
    return n.finish()


# Where hard landings leave their dents (mm): on the wing roofs in front, on the nacelles' outer shoulders aft.
DENTS = {1: (36, 50, 74.6), 2: (36, -50, 74.6), 3: (-80, 93 + 14.6, 63 + 14.6), 4: (-80, -93 - 14.6, 63 + 14.6)}


def ship_model_dent(k):
    """A crushed panel: dark hollow, bare metal where the paint tore, one corner curled up."""
    n = Node(f'ship_model_dent_{k}')
    s = 1 if k in (1, 3) else -1
    wide = 1.0 if k <= 2 else 0.72
    ring = [(-14, -6), (-9, -11), (2, -9), (12, -11), (15, -2), (10, 9), (1, 7), (-7, 11), (-13, 5)]
    torn = [(x * 1.16, y * 1.18) for x, y in ring]
    n.prism('metal', [mm(x, s * y * wide) for x, y in torn], 'z', -0.0012, 0.0007)
    n.prism('dark', [mm(x, s * y * wide) for x, y in ring], 'z', -0.0012, 0.0013)
    for x, y, l, a in ((-4, -3, 15, 0.5), (4, 3, 12, 0.25), (-6, 5, 8, 0.9)):
        n.box('metal', mm(x, s * y * wide, 1.4), mm(l, 1.5, 0.8), 0.0, Matrix.Rotation(s * a, 4, 'Z'))
    n.box('metal', mm(12, s * 7 * wide, 4.2), mm(10, 8 * wide, 1.0), 0.0, Matrix.Rotation(-0.75, 4, 'Y') @ Matrix.Rotation(s * 0.3, 4, 'Z'))
    o = n.finish()
    if k > 2:
        o.data.transform(Matrix.Rotation(-s * math.radians(45), 4, 'X'))
    return o


def ship_model_alarm():
    n = Node('ship_model_alarm')
    n.cyl('danger', mm(-18, 0, 89), mm(-18, 0, 90.6), 0.0068, segs=10)
    n.dome('danger', mm(-18, 0, 90.6), 0.0056, 0.0064)
    return n.finish()


# Where a flame starts: just inside each nozzle mouth (mm). A flame from the nacelle's middle would stay
# inside it when it points back.
FLAME_ROOT = {'p': (-113.0, ENGINE_Y, ENGINE_Z), 's': (-113.0, -ENGINE_Y, ENGINE_Z)}
NACELLE_CENTRE = {'p': (-81.5, ENGINE_Y, ENGINE_Z), 's': (-81.5, -ENGINE_Y, ENGINE_Z)}


def ship_model_flame(side):
    """Faceted teardrop: wide end at the origin, tip 0.035 down -Z."""
    n = Node('ship_model_flame_' + side)
    n.loft('flame', [[(r * math.cos(math.pi * i / 3), r * math.sin(math.pi * i / 3), z) for i in range(6)]
                     for z, r in ((0.0, 0.0068), (-0.008, 0.009), (-0.022, 0.0052), (-0.035, 0.0003))])
    return n.finish()


def ship_model_arm():
    n = Node('ship_model_arm')
    n.cyl('metal', (0, 0, 0), (0.30, 0, 0), 0.0045, segs=8)
    n.cyl('dark', (0, 0, 0), (0.016, 0, 0), 0.0075, segs=10, bevel=0.0012)
    for x in (0.10, 0.20):
        n.cyl('yellow', (x, 0, 0), (x + 0.006, 0, 0), 0.0062, segs=8, bevel=0.0008)
    n.cyl('dark', (0.285, 0, 0), (0.30, 0, 0), 0.008, segs=10, bevel=0.0012)
    return n.finish()


# ------------------------------------------------------------------ terrain table

FIELD = 0.3255            # half width of the pin field (m)
RIM_PROFILE = [(0.0, -0.004), (0.0, 0.0075), (0.0045, 0.012), (0.024, 0.012), (0.032, 0.0085), (0.035, 0.002),
               (0.035, -0.018), (0.030, -0.024), (0.004, -0.024)]


def rim_path(o, corner_steps=5):
    """Loop round the field at outward offset o: inner corners sharp, outer ones round."""
    out = []
    for k, (sx, sy) in enumerate(((1, 1), (-1, 1), (-1, -1), (1, -1))):
        for i in range(corner_steps + 1):
            a = math.pi / 2 * (k + i / corner_steps)
            out.append((sx * FIELD + o * math.cos(a), sy * FIELD + o * math.sin(a)))
    return out


def hexbolt(n, at, axis, r, h, mat='metal'):
    at, axis = Vector(at), Vector(axis).normalized()
    n.cyl(mat, at, at + axis * h, r, segs=6)


def table_frame():
    n = Node('table_frame')
    # Rim: the profile swept round the loop.
    p = bmesh.new()
    loops = [[p.verts.new((x, y, z)) for x, y in rim_path(o)] for o, z in RIM_PROFILE]
    m = len(loops[0])
    for k in range(len(loops)):
        a, b = loops[k], loops[(k + 1) % len(loops)]
        for i in range(m):
            p.faces.new((a[i], a[(i + 1) % m], b[(i + 1) % m], b[i]))
    n.add(p, 'yellow')

    def square(h, c, z):
        return [(h, h - c, z), (h - c, h, z), (-h + c, h, z), (-h, h - c, z), (-h, -h + c, z), (-h + c, -h, z), (h - c, -h, z), (h, -h + c, z)]
    # Dark tray underneath, chamfered belly; the floor top is the plane the pins stand on.
    n.loft('dark', [square(0.315, 0.05, -0.09), square(0.352, 0.035, -0.062), square(0.352, 0.035, -0.022)], 0.003)
    n.box('dark', (0, 0, -0.012), (2 * FIELD + 0.008, 2 * FIELD + 0.008, 0.024))
    for sx in (1, -1):
        for sy in (1, -1):
            d = 0.0155 * 0.707
            hexbolt(n, (sx * (FIELD + d), sy * (FIELD + d), 0.0115), (0, 0, 1), 0.0095, 0.0055)
    # Plates and lamps on the near face, so the tray is a thing from below the rim too.
    for y in (-0.2, 0.2):
        n.box('metal', (-0.353, y, -0.043), (0.006, 0.09, 0.026), 0.002)
    n.box('teal', (-0.353, 0.03, -0.043), (0.006, 0.13, 0.03), 0.0015)
    # The mismatched repair corner (far, port): a teal piece strapped over the rim.
    sx = sy = 1
    arc = []
    for o, z in RIM_PROFILE:
        oo = o + (0.0016 if o > 0.003 else -0.0005)
        zz = z + (0.0014 if z > 0 else -0.001)
        line = [(FIELD + oo, FIELD - 0.085)] + [(FIELD + oo * math.cos(math.pi / 2 * i / 5), FIELD + oo * math.sin(math.pi / 2 * i / 5)) for i in range(6)] + [(FIELD - 0.13, FIELD + oo)]
        arc.append([(x, y, zz) for x, y in line])
    n.loft('teal', [[arc[k][i] for k in range(len(arc))] for i in range(len(arc[0]))], 0.0008)
    for x, y in ((FIELD + 0.018, FIELD - 0.064), (FIELD - 0.105, FIELD + 0.018)):
        hexbolt(n, (x, y, 0.0128), (0, 0, 1), 0.007, 0.004, 'dark')
    return n.finish()


# The pose the game gives table_frame and table_brackets (seat space), and helm.py's grab rails.
TRAY_POSE = Matrix.Translation((1.13, 0, 0.53)) @ Matrix.Rotation(math.radians(-24), 4, 'Y')
RAIL_X, RAIL_Z, RAIL_R = 1.17, 0.705, 0.03
RAIL_IN, RAIL_OUT = 0.50, 0.95      # |y| of the rail's ends (gap + 0.05, 0.95)
STAIN_X = 1.27                      # a coffee stain is on the console beyond this
CLAMPS = {}                         # side -> the clamp block's corners, table frame


def table_brackets():
    n = Node('table_brackets')
    to_table = TRAY_POSE.inverted()
    level = to_table.to_3x3().to_4x4()      # upright in the seat after the pose

    for s in (1, -1):
        c = Vector((RAIL_X, s * 0.518, RAIL_Z))

        def at(dx, dy, dz):
            """Offset from the clamp centre in seat axes (dy outboard) -> table frame."""
            return to_table @ (c + Vector((dx, s * dy, dz)))

        # The clamp, as dial_clamp: dark block, teal tape, fat bolts, yellow cheeks.
        size = (0.088, 0.064, 0.096)
        CLAMPS[s] = [at(i * size[0] / 2, j * size[1] / 2, k * size[2] / 2) for i in (-1, 1) for j in (-1, 1) for k in (-1, 1)]
        n.box('dark', at(0, 0, 0), size, 0.008, level)
        n.box('teal', at(0, 0.008, 0), (0.094, 0.022, 0.102), 0.004, level)
        for dy in (-0.017, 0.025):
            hexbolt(n, at(-0.043, dy, -0.006), level.to_3x3() @ Vector((-1, 0, 0)), 0.0125, 0.014)
        for dy in (-0.035, 0.035):
            n.box('yellow', at(0, dy, 0), (0.060, 0.008, 0.066), 0.0, level)
        # Plate on the tray's side, under the rim.
        n.box('metal', (0.035, s * 0.359, -0.046), (0.15, 0.016, 0.044), 0.004)
        for x in (-0.022, 0.092):
            hexbolt(n, (x, s * 0.366, -0.046), (0, s, 0), 0.010, 0.007, 'dark')
        # The arm: a fat ribbed tube from under the clamp down to the plate, and a brace beside it.
        top, foot = at(0, -0.012, -0.040), Vector((0.072, s * 0.366, -0.044))
        n.cyl('metal', top, foot, 0.019, segs=8)
        d = (foot - top).normalized()
        for t in (0.45,):
            m = top.lerp(foot, t)
            n.cyl('dark', m - d * 0.007, m + d * 0.007, 0.0245, segs=8)
        n.cyl('dark', foot - d * 0.024, foot - d * 0.006, 0.027, segs=8)
        n.cyl('metal', (-0.015, s * 0.364, -0.046), top.lerp(foot, 0.45), 0.0095, segs=6)
    return n.finish()


def check_brackets(objs):
    for s, corners in CLAMPS.items():
        w = [TRAY_POSE @ v for v in corners]
        lo = Vector([min(v[i] for v in w) for i in range(3)])
        hi = Vector([max(v[i] for v in w) for i in range(3)])
        side = 'port' if s > 0 else 'starboard'
        off = math.hypot((lo.x + hi.x) / 2 - RAIL_X, (lo.z + hi.z) / 2 - RAIL_Z)
        along = min(max(s * lo.y, s * hi.y), RAIL_OUT) - max(min(s * lo.y, s * hi.y), RAIL_IN)
        wrap = min(RAIL_X - lo.x, hi.x - RAIL_X, RAIL_Z - lo.z, hi.z - RAIL_Z)
        print(f'bracket {side}: clamp {off * 1000:.2f} mm off the rail axis, {along * 1000:.1f} mm along the rail, {wrap * 1000:.1f} mm of clamp round the axis')
        if off > 0.005 or along < 0.03 or wrap < RAIL_R:
            problem(f'{side} clamp does not hold the rail')
    far = max((TRAY_POSE @ v.co).x for v in objs['table_brackets'].data.vertices)
    print(f'bracket: furthest towards the bow x = {far:.4f} (limit {STAIN_X})')
    if far > STAIN_X:
        problem('brackets reach the coffee stain')

    def posed(name, m):
        o = objs[name]
        o.data.calc_loop_triangles()
        return BVHTree.FromPolygons([m @ v.co for v in o.data.vertices], [tuple(t.vertices) for t in o.data.loop_triangles])
    br = posed('table_brackets', TRAY_POSE)
    for y in (-0.70, -0.736):
        m = Matrix.Translation((RAIL_X, y, RAIL_Z))
        nearest = min((TRAY_POSE @ v.co).y - (y + 0.051) for v in objs['table_brackets'].data.vertices if (TRAY_POSE @ v.co).y < 0)
        hits = len(br.overlap(posed('dial_clamp', m)))
        print(f'bracket: dial_clamp at y {y}: {hits} intersecting triangles, {nearest * 1000:.0f} mm clear along the rail')
        if hits or nearest <= 0:
            problem('bracket touches dial_clamp')


# ------------------------------------------------------------------ dial

FACE_R = 0.20
RIM_R = 0.2135
PROUD = 0.0008
MARKS = (0, 2, 5, 10, 20, 50, 100, 200)
NUMERAL_R, NUMERAL_H = 0.112, 0.030
SPEED_MARKS = (0, 5, 20, 50, 150, 400, 800)
SPEED_SIZE = 0.85         # the speed dial is built like the height dial, then shrunk
SPEED_AT = Vector((1.40, 0.64, 0.985))                       # its centre, seat space
SPEED_EYE = Vector((0.05, 0.0, 1.35))
CONSOLE_TOP = 0.765
PRINT_GAP = 0.008         # least clearance between two printed things
PRINTS = []               # (label, x0, x1, y0, y1) of every printed glyph run and tick


def printed(label, verts):
    xs, ys = [v.co.x for v in verts], [v.co.y for v in verts]
    PRINTS.append((label, min(xs), max(xs), min(ys), max(ys)))


def angle(h):
    """Degrees clockwise from 12 o'clock for height h (m)."""
    return -130 + 260 * math.log(1 + h / 2) / math.log(101)


def speed_angle(v):
    """The same for the speed dial, v in m/s."""
    return -130 + 260 * math.log(1 + v / 5) / math.log(161)


def polar(a, r):
    t = math.radians(a)
    return Vector((r * math.sin(t), r * math.cos(t), 0))


def text_mesh(font, body, height):
    """Flat glyph triangles, centred, scaled so the capitals are `height` tall."""
    cu = bpy.data.curves.new('t', 'FONT')
    cu.body = body
    cu.font = font
    cu.size = 1.0
    cu.resolution_u = 2
    o = bpy.data.objects.new('t', cu)
    bpy.context.scene.collection.objects.link(o)
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    bpy.data.curves.remove(cu)
    xs, ys = [v.co.x for v in me.vertices], [v.co.y for v in me.vertices]
    k = height / (max(ys) - min(ys))
    c = Vector(((max(xs) + min(xs)) / 2, (max(ys) + min(ys)) / 2, 0))
    for v in me.vertices:
        v.co = (v.co - c) * k
    return me


def raised_text(node, font, body, height, at, mat='ink', squeeze=1.0):
    me = text_mesh(font, body, height)
    p = bmesh.new()
    p.from_mesh(me)
    bpy.data.meshes.remove(me)
    bmesh.ops.remove_doubles(p, verts=p.verts, dist=1e-6)
    bmesh.ops.dissolve_limit(p, angle_limit=math.radians(1), verts=p.verts, edges=p.edges)
    for v in p.verts:
        v.co = Vector((v.co.x * squeeze + at[0], v.co.y + at[1], PROUD))
    p.normal_update()
    for f in p.faces:
        if f.normal.z < 0:
            f.normal_flip()
    seen = set()
    for start in p.verts:
        if start in seen:
            continue
        island, todo = [], [start]
        seen.add(start)
        while todo:
            v = todo.pop()
            island.append(v)
            for e in v.link_edges:
                o = e.other_vert(v)
                if o not in seen:
                    seen.add(o)
                    todo.append(o)
        printed(body, island)
    node.add(p, mat, closed=False)


def shrink(o):
    o.data.transform(Matrix.Scale(SPEED_SIZE, 4))
    return o


def dial_body(font):
    n = Node('dial_body')
    dial_case(n)
    # Two bolts in the rim at the bottom, where the scale leaves room.
    for a in (158, 202):
        c = polar(a, RIM_R)
        hexbolt(n, (c.x, c.y, 0.018), (0, 0, 1), 0.0085, 0.005)
    for h in MARKS:
        tick(n, h, angle(h))
        c = polar(angle(h), NUMERAL_R)
        raised_text(n, font, str(h), NUMERAL_H, (c.x, c.y))
    raised_text(n, font, 'HEIGHT', 0.024, (0, -0.110))
    raised_text(n, font, 'METRES', 0.016, (0, -0.140))
    return n.finish()


LAMP_ANGLES = (154, 171, 189, 206)


def speed_body(font):
    n = Node('speed_body')
    dial_case(n)
    for v in SPEED_MARKS:
        tick(n, v, speed_angle(v))
        c = polar(speed_angle(v), {50: 0.122}.get(v, 0.100 if v >= 100 else 0.110))
        raised_text(n, font, str(v), 0.038, (c.x, c.y), squeeze=0.85 if v >= 100 else 1.0)
    raised_text(n, font, 'SPEED', 0.024, (0, -0.112))
    raised_text(n, font, 'M/S', 0.018, (0, -0.146))
    # Sockets for the four reactor lamps.
    for a in LAMP_ANGLES:
        c = polar(a, RIM_R)
        n.cyl('dark', (c.x, c.y, 0.006), (c.x, c.y, 0.0245), 0.0255, segs=14, bevel=0.002)
    return shrink(n.finish())


def speed_lamps():
    n = Node('speed_lamps')
    for a in LAMP_ANGLES:
        c = polar(a, RIM_R)
        n.dome('glow', (c.x, c.y, 0.0245), 0.0195, 0.014, segs=10)
    return shrink(n.finish())


def speed_foot():
    n = Node('speed_foot')
    back = SPEED_AT - (SPEED_EYE - SPEED_AT).normalized() * 0.062
    x, y = back.x + 0.03, back.y
    n.box('dark', (x, y, CONSOLE_TOP + 0.008), (0.13, 0.13, 0.018), 0.004)
    for dx in (-0.045, 0.045):
        for dy in (-0.045, 0.045):
            hexbolt(n, (x + dx, y + dy, CONSOLE_TOP + 0.016), (0, 0, 1), 0.010, 0.007)
    a = Vector((x, y, CONSOLE_TOP + 0.012))
    n.cyl('metal', a, back, 0.020, segs=10, bevel=0.002)
    for t in (0.18, 0.5):
        c, d = a.lerp(back, t), (back - a).normalized()
        n.cyl('teal' if t > 0.4 else 'dark', c - d * 0.009, c + d * 0.009, 0.026, segs=10, bevel=0.002)
    return n.finish()


def dial_case(n):
    # Cream face.
    p = bmesh.new()
    p.faces.new([p.verts.new((FACE_R * math.cos(2 * math.pi * i / 56), FACE_R * math.sin(2 * math.pi * i / 56), 0)) for i in range(56)])
    n.add(p, 'cream', closed=False)
    # Yellow rim tube and the dark drum behind.
    R, r = RIM_R, 0.017
    n.lathe('yellow', [(R + r * math.cos(2 * math.pi * i / 10), 0.003 + r * math.sin(2 * math.pi * i / 10)) for i in range(10)], segs=48)
    seg = 36
    ring = lambda rr, z: [(rr * math.cos(2 * math.pi * i / seg), rr * math.sin(2 * math.pi * i / seg), z) for i in range(seg)]
    n.loft('dark', [ring(0.15, -0.07), ring(0.19, -0.066), ring(0.216, -0.046), ring(0.216, -0.0012)])
    for a in (45, 135, 225, 315):
        c = polar(a, 0.13)
        hexbolt(n, (c.x, c.y, -0.0695), (0, 0, -1), 0.012, 0.006)


def tick(n, label, a):
    d, side = polar(a, 1.0), polar(a + 90, 1.0)
    w = 0.0042
    q = [d * 0.155 - side * w * 0.8, d * 0.190 - side * w, d * 0.190 + side * w, d * 0.155 + side * w * 0.8]
    p = bmesh.new()
    lo = [p.verts.new((v.x, v.y, 0)) for v in q]
    hi = [p.verts.new((v.x, v.y, PROUD)) for v in q]
    p.faces.new(hi)
    for i in range(4):
        p.faces.new((lo[i], lo[(i + 1) % 4], hi[(i + 1) % 4], hi[i]))
    bmesh.ops.recalc_face_normals(p, faces=p.faces)
    if sum(f.normal.z for f in p.faces) < 0:
        bmesh.ops.reverse_faces(p, faces=p.faces)
    printed(f'tick {label}', p.verts)
    n.add(p, 'ink', closed=False)


def dial_clamp():
    n = Node('dial_clamp')
    # A clamp bitten onto the rail like the mug holder's: dark block, tape (teal here), two fat bolts.
    n.box('dark', (0, 0, 0.004), (0.088, 0.088, 0.096), 0.008)
    n.box('teal', (0, 0.012, 0.004), (0.094, 0.028, 0.102), 0.004)
    for y in (-0.028, 0.034):
        hexbolt(n, (-0.043, y, -0.006), (-1, 0, 0), 0.0135, 0.014)
    n.box('yellow', (0, -0.047, 0.004), (0.06, 0.008, 0.066), 0.002)
    n.box('yellow', (0, 0.047, 0.004), (0.06, 0.008, 0.066), 0.002)
    a, b = Vector((-0.012, 0, 0.04)), Vector((-0.10, 0, 0.09))
    n.cyl('metal', a, b, 0.018, segs=10, bevel=0.002)
    for t in (0.22, 0.48, 0.74):
        c, d = a.lerp(b, t), (b - a).normalized()
        n.cyl('dark', c - d * 0.007, c + d * 0.007, 0.0235, segs=10, bevel=0.002)
    return n.finish()


def hand(name, mat, length, width, tail, tail_w, hub, z0, z1, hub_mat):
    n = Node(name)
    w = width / 2
    body = [(-w * 0.8, -tail), (w * 0.8 * tail_w, -tail), (w, 0.0), (w * 0.5, length * 0.78), (0.0, length), (-w * 0.5, length * 0.78), (-w, 0.0)]
    body[0] = (-w * 0.8 * tail_w, -tail)
    zt = z0 + (z1 - z0) * 0.72
    n.prism(mat, body, 'z', z0, zt, 0.0008)
    n.cyl(hub_mat, (0, 0, z0), (0, 0, z1), hub, segs=20, bevel=0.0012)
    if hub_mat == mat == 'ink':
        n.cyl('metal', (0, 0, z1 - 0.0012), (0, 0, z1), hub * 0.36, segs=8)
    return n.finish()


def build(repo):
    font = bpy.data.fonts.load(str(repo / 'content/fonts/chakra_petch/ChakraPetch-Bold.ttf'))
    objs = [ship_model_body(), ship_model_legs(), ship_model_engine(1), ship_model_engine(-1), ship_model_windows(), ship_model_alarm(), ship_model_arm(),
            ship_model_flame('p'), ship_model_flame('s'),
            table_frame(), table_brackets(), dial_body(font), dial_clamp(),
            hand('hand_height', 'ink', 0.160, 0.024, 0.034, 1.0, 0.019, 0.016, 0.024, 'ink'),
            hand('hand_sink', 'glow', 0.115, 0.042, 0.028, 0.8, 0.028, 0.006, 0.013, 'glow')]
    check_print()
    PRINTS.clear()
    # The orange hand rests on 150 most of the time: short enough to leave the number readable.
    objs += [ship_model_dent(k) for k in DENTS]
    objs += [speed_body(font), speed_lamps(), speed_foot(),
             shrink(hand('hand_speed', 'ink', 0.160, 0.024, 0.034, 1.0, 0.019, 0.016, 0.024, 'ink')),
             shrink(hand('hand_cap', 'glow', 0.080, 0.042, 0.028, 0.8, 0.028, 0.006, 0.013, 'glow'))]
    check_print()
    return {o.name: o for o in objs}


# ------------------------------------------------------------------ checks and export

def tris(o):
    o.data.calc_loop_triangles()
    return len(o.data.loop_triangles)


def tree(o):
    o.data.calc_loop_triangles()
    return BVHTree.FromPolygons([v.co.copy() for v in o.data.vertices], [tuple(t.vertices) for t in o.data.loop_triangles])


def checks(objs):
    lo = min(v.co.z for v in objs['ship_model_legs'].data.vertices)
    print(f'soles: lowest point of ship_model_legs at z = {lo:.5f}')
    if abs(lo) > 0.0005:
        problem(f'soles not on z = 0 ({lo:.5f})')
    low_other = min(v.co.z for n in SHIP_MODEL if n != 'ship_model_legs' for v in objs[n].data.vertices)
    print(f'belly: lowest point of the ship model above the legs at z = {low_other:.4f}')
    bad = [n for n in NODES if n not in objs or objs[n].parent or objs[n].matrix_basis != Matrix.Identity(4)]
    print(f'nodes: {len(objs)} of {len(NODES)}, identity transform and no parent: {not bad}')
    if bad or len(objs) != len(NODES):
        problem(f'nodes missing or transformed: {bad}')
    total = 0
    for name in NODES:
        o = objs[name]
        t = tris(o)
        total += t
        lo_ = [min(v.co[i] for v in o.data.vertices) for i in range(3)]
        hi_ = [max(v.co[i] for v in o.data.vertices) for i in range(3)]
        print(f'tris: {name:15s} {t:5d}  x {lo_[0]:+.3f}..{hi_[0]:+.3f}  y {lo_[1]:+.3f}..{hi_[1]:+.3f}  z {lo_[2]:+.3f}..{hi_[2]:+.3f}')
    print(f'tris: total {total}')
    if total >= 13000:
        problem(f'{total} triangles (budget 13000)')
    if tris(objs['dial_body']) >= 4000:
        problem('dial_body over 4000 triangles')
    mats = sorted({m.name for o in objs.values() for m in o.data.materials})
    print(f'materials: {len(mats)} {mats}')
    red = [n for n, o in objs.items() if n != 'ship_model_alarm' and any(m.name == 'cui_danger' for m in o.data.materials)]
    if red:
        problem(f'cui_danger outside ship_model_alarm: {red}')
    # Each pad's outer half, seen from 35 degrees up and behind (and straight down the pilot's side rays).
    d = Vector((-math.cos(math.radians(35)), 0.0, math.sin(math.radians(35))))
    for blockers in (('ship_model_body',), ('ship_model_engine_p', 'ship_model_engine_s', 'ship_model_alarm', 'ship_model_windows')):
        trees = [tree(objs[n]) for n in blockers]
        for px, py in PADS:
            s = 1 if py > 0 else -1
            samples = [Vector(mm(px + dx, py + s * dy, 8.4)) for dx in (-8, -4, 0, 4, 8) for dy in (0, 4, 8, 11)
                       if math.hypot(dx, dy) <= 11.5]
            hit = sum(any(t.ray_cast(p, d, 1.0)[0] is not None for t in trees) for p in samples)
            print(f'pad ({px:+d},{py:+d}) mm: {hit}/{len(samples)} rays blocked by {"+".join(blockers)}')
            if hit:
                problem(f'pad ({px},{py}) covered by {blockers}')


def anchors(objs):
    for side, (x, y, z) in FLAME_ROOT.items():
        print(f'FLAME_ROOT {side} {x / 1000:.4f} {y / 1000:.4f} {z / 1000:.4f}')
    for side, (x, y, z) in NACELLE_CENTRE.items():
        print(f'NACELLE_CENTRE {side} {x / 1000:.4f} {y / 1000:.4f} {z / 1000:.4f}')
    for x, y in PADS:
        print(f'FOOT {x / 1000:.3f} {y / 1000:.3f}')
    # Flames pointing down or back must not hide a pad from behind either.
    d = Vector((-math.cos(math.radians(35)), 0.0, math.sin(math.radians(35))))
    for pose, rot in (('down', Matrix.Identity(4)), ('back', Matrix.Rotation(math.radians(90), 4, 'Y'))):
        trees = []
        for side, root in FLAME_ROOT.items():
            o = objs['ship_model_flame_' + side]
            m = Matrix.Translation(Vector(mm(*root))) @ rot
            o.data.calc_loop_triangles()
            trees.append(BVHTree.FromPolygons([m @ v.co for v in o.data.vertices], [tuple(t.vertices) for t in o.data.loop_triangles]))
        hit = 0
        for px, py in PADS:
            s = 1 if py > 0 else -1
            for dx in (-6, 0, 6):
                for dy in (0, 5, 9):
                    hit += any(t.ray_cast(Vector(mm(px + dx, py + s * dy, 8.4)), d, 1.0)[0] is not None for t in trees)
        print(f'flames pointing {pose}: {hit}/36 pad rays blocked')
        if hit:
            problem(f'flames pointing {pose} cover a pad')


def check_print():
    """Bounding boxes of all glyphs and ticks: none closer than PRINT_GAP to one of another word or tick.
    Glyphs of one word or number (same label) only must not overlap."""
    worst, bad = 1.0, 0
    for i, a in enumerate(PRINTS):
        for b in PRINTS[i + 1:]:
            gap = math.hypot(max(a[1] - b[2], b[1] - a[2], 0.0), max(a[3] - b[4], b[3] - a[4], 0.0))
            same = a[0] == b[0]
            if not same:
                worst = min(worst, gap)
            if gap <= 0.0 or (not same and gap < PRINT_GAP):
                bad += 1
                problem(f'print: {a[0]} and {b[0]} are {gap * 1000:.1f} mm apart')
    print(f'print: {len(PRINTS)} boxes, {bad} overlapping or too close, least gap between two words/numbers/ticks {worst * 1000:.1f} mm')


def export(objs, out):
    bpy.ops.object.select_all(action='DESELECT')
    for o in objs.values():
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs['ship_model_body']
    path = out / 'cockpit_ui.glb'
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False)
    print('wrote', path)


# ------------------------------------------------------------------ renders

def setup_render():
    sc = bpy.context.scene
    r = sc.render
    r.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = 24
    sc.cycles.use_denoising = True
    r.threads_mode = 'FIXED'
    r.threads = 3
    r.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'AgX'
    w = bpy.data.worlds.new('sky')
    w.use_nodes = True
    w.node_tree.nodes['Background'].inputs[0].default_value = (0.55, 0.65, 0.80, 1)
    w.node_tree.nodes['Background'].inputs[1].default_value = 0.8
    sc.world = w


class Shot:
    """Temporary copies of nodes, lights and props; all removed after the picture."""

    def __init__(self, objs):
        self.objs = objs
        self.temp = []

    def put(self, name, m=None, at=None):
        c = self.objs[name].copy()
        self.link(c)
        c.matrix_world = m if m is not None else Matrix.Translation(Vector(at or (0, 0, 0)))
        c.hide_render = False
        return c

    def link(self, o):
        bpy.context.scene.collection.objects.link(o)
        self.temp.append(o)
        return o

    def ship_model(self, at):
        for n in SHIP_MODEL:
            self.put(n, at=at)

    def sun(self, energy, rot, angle_deg=8):
        l = bpy.data.lights.new('sun', 'SUN')
        l.energy = energy
        l.angle = math.radians(angle_deg)
        o = self.link(bpy.data.objects.new('sun', l))
        o.rotation_euler = tuple(math.radians(a) for a in rot)

    def point(self, energy, at, colour=(1, 1, 1), size=0.2):
        l = bpy.data.lights.new('p', 'POINT')
        l.energy = energy
        l.color = colour
        l.shadow_soft_size = size
        o = self.link(bpy.data.objects.new('p', l))
        o.location = at

    def mesh(self, name, verts, faces, colour, rough=0.8):
        me = bpy.data.meshes.new(name)
        me.from_pydata(verts, [], faces)
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        p = m.node_tree.nodes.get('Principled BSDF')
        p.inputs['Base Color'].default_value = (*srgb(colour), 1)
        p.inputs['Roughness'].default_value = rough
        me.materials.append(m)
        return self.link(bpy.data.objects.new(name, me))

    def plane(self, z, half=3.0, colour=(0.56, 0.57, 0.58)):
        self.mesh('ground', [(-half, -half, z), (half, -half, z), (half, half, z), (-half, half, z)], [(0, 1, 2, 3)], colour)

    def pins(self, m, n=21):
        verts, faces = [], []
        pitch = 2 * FIELD / n
        h = pitch * 0.43
        for i in range(n):
            for j in range(n):
                x, y = -FIELD + (i + 0.5) * pitch, -FIELD + (j + 0.5) * pitch
                top = 0.008 + 0.0025 * math.sin(i * 0.55) * math.cos(j * 0.4)
                k = len(verts)
                verts += [tuple(m @ Vector((x + sx * h, y + sy * h, z))) for z in (0.0, top) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
                faces += [tuple(k + v for v in f) for f in ((4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7))]
        self.mesh('pins', verts, faces, (0.42, 0.45, 0.45), 0.7)

    def shoot(self, path, eye, target=None, lens=None, vfov=None, res=(960, 540), rot=None):
        sc = bpy.context.scene
        cam = bpy.data.cameras.new('cam')
        o = self.link(bpy.data.objects.new('cam', cam))
        o.location = eye
        o.rotation_euler = rot if rot is not None else (Vector(target) - Vector(eye)).to_track_quat('-Z', 'Y').to_euler()
        if vfov:
            cam.sensor_fit = 'VERTICAL'
            cam.angle_y = math.radians(vfov)
        else:
            cam.lens = lens
        cam.clip_start = 0.02
        sc.camera = o
        sc.render.resolution_x, sc.render.resolution_y = res
        sc.render.filepath = str(path)
        bpy.ops.render.render(write_still=True)
        print('render', path)
        for t in self.temp:
            bpy.data.objects.remove(t)
        self.temp = []


def orbit(target, az, el, dist):
    """Eye at azimuth (deg from +X toward +Y) and elevation round the target."""
    a, e = math.radians(az), math.radians(el)
    return Vector(target) + Vector((math.cos(e) * math.cos(a), math.cos(e) * math.sin(a), math.sin(e))) * dist


def clock(deg):
    return Matrix.Rotation(math.radians(-deg), 4, 'Z')


def renders(objs, rdir, repo, only):
    setup_render()
    rdir.mkdir(parents=True, exist_ok=True)
    for o in objs.values():
        o.hide_render = True
    s = Shot(objs)

    def want(n):
        return not only or n in only

    def studio():
        s.sun(3.0, (38, -22, -30))
        s.point(2.0, (0.25, 0.4, 0.25), size=0.15)

    if want('ship_model_dents'):
        s.sun(3.2, (14, 10, 0), 3)
        s.ship_model((0, 0, 0))
        for k, at in DENTS.items():
            s.put(f'ship_model_dent_{k}', at=mm(*at))
        s.plane(0.0)
        s.shoot(rdir / 'ship_model_dents.png', orbit((0.008, 0, 0.05), 180, 40, 0.86), (0.008, 0, 0.05), lens=62)
    if want('ship_model_three_quarter'):
        studio()
        s.ship_model((0, 0, 0))
        s.plane(0.0)
        s.shoot(rdir / 'ship_model_three_quarter.png', orbit((0.0, 0, 0.045), 38, 27, 0.56), (0.0, 0, 0.045), lens=62)
    for name, z in (('ship_model_from_pilot', 0.08), ('ship_model_touchdown', 0.0)):
        if want(name):
            s.sun(3.2, (14, 10, 0), 3)
            s.point(1.5, (-0.4, -0.3, 0.4), size=0.15)
            s.ship_model((0, 0, z))
            s.put('ship_model_arm', at=(0.105, 0, z + 0.045))
            if name == 'ship_model_from_pilot':
                for side, root in FLAME_ROOT.items():
                    s.put('ship_model_flame_' + side, at=Vector(mm(*root)) + Vector((0, 0, z)))
            s.plane(0.0)
            s.shoot(rdir / f'{name}.png', orbit((0.008, 0, 0.082), 180, 40, 0.86), (0.008, 0, 0.082), lens=62)
    if want('dial_front'):
        s.sun(2.2, (-25, -28, 0), 12)
        s.put('dial_body')
        s.put('hand_height', clock(angle(5)))
        s.put('hand_sink', clock(angle(30)))
        s.plane(-0.12, colour=(0.20, 0.21, 0.23))
        s.shoot(rdir / 'dial_front.png', (0, 0, 1.0), lens=72, rot=(0, 0, 0), res=(960, 960))
    if want('speed_front'):
        s.sun(2.2, (-25, -28, 0), 12)
        s.put('speed_body')
        s.put('speed_lamps')
        s.put('hand_speed', clock(speed_angle(12)))
        s.put('hand_cap', clock(speed_angle(150)))
        s.plane(-0.12, colour=(0.20, 0.21, 0.23))
        s.shoot(rdir / 'speed_front.png', (0, 0, 1.0), lens=72, rot=(0, 0, 0), res=(960, 960))
    if want('dial_clamp'):
        studio()
        s.put('dial_body', Matrix.Translation((-0.17, 0, 0.09)) @ Matrix.Rotation(math.radians(-90), 4, 'Y') @ Matrix.Rotation(math.radians(-90), 4, 'Z'))
        s.put('dial_clamp')
        rail = s.mesh('rail', [(0.03 * math.cos(math.pi * i / 8), y, 0.03 * math.sin(math.pi * i / 8)) for y in (-0.3, 0.3) for i in range(16)],
                      [(i, (i + 1) % 16, (i + 1) % 16 + 16, i + 16) for i in range(16)], (0.98, 0.78, 0.10))
        s.shoot(rdir / 'dial_clamp.png', orbit((-0.07, 0, 0.06), 55, 18, 0.95), (-0.07, 0, 0.06), lens=55)
    if want('bracket_close'):
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(repo / 'content/ship/starter_trial/helm.glb'))
        s.temp += [o for o in bpy.data.objects if o not in before]
        s.put('table_frame', TRAY_POSE)
        s.put('table_brackets', TRAY_POSE)
        s.pins(TRAY_POSE)
        s.sun(3.0, (20, -35, -15))
        s.point(8, (0.6, 0.3, 1.3), size=0.3)
        s.plane(0.0, colour=(0.16, 0.17, 0.18))
        s.shoot(rdir / 'bracket_close.png', (0.66, 0.16, 0.98), (1.15, 0.47, 0.60), lens=42)
    if want('table_three_quarter'):
        s.sun(3.0, (30, -35, -20))
        s.put('table_frame')
        s.put('table_brackets')
        s.pins(Matrix.Identity(4))
        s.plane(-0.2, colour=(0.45, 0.46, 0.48))
        s.shoot(rdir / 'table_three_quarter.png', orbit((0.0, 0, -0.03), 215, 36, 1.55), (0.0, 0, -0.035), lens=55)
    if want('all_in_place'):
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(repo / 'content/ship/starter_trial/helm.glb'))
        helm = [o for o in bpy.data.objects if o not in before]
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(repo / 'content/ship/starter_trial/hull.glb'))
        hull = [o for o in bpy.data.objects if o not in before]
        for o in hull:
            if o.parent is None:
                o.location.x -= 11.8
        s.temp += helm + hull
        eye = Vector((0.05, 0.0, 1.35))
        tray = TRAY_POSE
        s.put('table_frame', tray)
        s.put('table_brackets', tray)
        s.pins(tray)
        model_at = Vector((1.11, 0, 0.655))
        s.ship_model(model_at)
        s.put('ship_model_arm', at=model_at + Vector((0.105, 0, 0.045)))
        c = Vector((1.08, -0.70, 0.80))
        zd = (eye - c).normalized()
        yd = (Vector((0, 0, 1)) - zd * zd.z).normalized()
        xd = yd.cross(zd)
        dm = Matrix((xd, yd, zd)).transposed().to_4x4()
        dm.translation = c
        s.put('dial_body', dm)
        s.put('hand_height', dm @ clock(angle(5)))
        s.put('hand_sink', dm @ clock(angle(30)))
        s.put('dial_clamp', at=(1.17, -0.736, 0.705))
        zd = (eye - SPEED_AT).normalized()
        yd = (Vector((0, 0, 1)) - zd * zd.z).normalized()
        dm = Matrix((yd.cross(zd), yd, zd)).transposed().to_4x4()
        dm.translation = SPEED_AT
        for name in ('speed_body', 'speed_lamps'):
            s.put(name, dm)
        s.put('hand_speed', dm @ clock(speed_angle(12)))
        s.put('hand_cap', dm @ clock(speed_angle(150)))
        s.put('speed_foot')
        s.sun(2.5, (25, -40, -20))
        s.point(34, (0.3, 0.2, 2.3), (1.0, 0.95, 0.85), 0.3)
        s.point(8, (0.1, -0.5, 1.5), (1.0, 0.95, 0.85), 0.3)
        s.point(14, (1.6, 0.0, 1.9), (1.0, 0.95, 0.85), 0.3)
        d = math.radians(6)
        s.shoot(rdir / 'all_in_place.png', eye, eye + Vector((math.cos(d), 0, -math.sin(d))), vfov=75, res=(1280, 720))


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    ap.add_argument('--renders')
    ap.add_argument('--repo', default='/home/agent/projects/exo-1-crew-ui')
    ap.add_argument('--only', nargs='*', help='render only these pictures')
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    make_materials()
    objs = build(Path(a.repo))
    checks(objs)
    anchors(objs)
    check_brackets(objs)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    export(objs, out)
    if a.renders:
        renders(objs, Path(a.renders), Path(a.repo), a.only)
    print(f'{len(PROBLEMS)} problem(s)')
    return 1 if PROBLEMS else 0


sys.exit(main())
