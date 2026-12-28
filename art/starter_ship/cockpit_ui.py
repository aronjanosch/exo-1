"""Moving cockpit parts of the starter ship (#399): the light picture of the landing, its projector, the desk.

  nice blender -b -t 3 --python-exit-code 1 -P cockpit_ui.py -- --out <dir> [--repo <repo>]

Writes <out>/cockpit_ui.glb. Blender axes: bow +X, port +Y, up +Z. Every node has an identity transform;
its mesh origin is the pivot the game drives it by:
  holo_hull (lines), holo_fill (faces), holo_engine_p/_s, holo_legs: centre of the four foot soles, sole plane
  ship_model_flame_p/_s: the nozzle; ship_model_dent_1..4: centre of the mark on the ship (bow port, bow
    starboard, stern port, stern starboard, as `hit_corner`)
  projector: centre of the light field, on its plate
  desk: seat space: the two light panes' emitters, the START plate, the rocker panel, arms and column
  start_cap, start_ring, rocker_1..3, rocker_lamp_1..3: centre of the control (out of the plate +Z, up +Y)
The game paints the holo_* nodes itself (`terrain_table.rs`); their materials here only name them.
"""
import argparse
import math
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Matrix, Vector

PROBLEMS = []
NODES = ('holo_hull', 'holo_fill', 'holo_engine_p', 'holo_engine_s', 'holo_legs', 'ship_model_flame_p', 'ship_model_flame_s',
         'projector', 'desk', 'start_cap', 'start_ring', 'rocker_1', 'rocker_2', 'rocker_3', 'rocker_lamp_1', 'rocker_lamp_2', 'rocker_lamp_3',
         'ship_model_dent_1', 'ship_model_dent_2', 'ship_model_dent_3', 'ship_model_dent_4')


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
    'slate': ((0.19, 0.26, 0.29), 0.6, 0.0),
    'gasket': ((0.06, 0.12, 0.15), 0.6, 0.0),
    'shell': ((0.90, 0.87, 0.77), 0.55, 0.0),
    'glass': ((0.01, 0.035, 0.045), 0.95, 0.0),
    'ice': ((0.92, 0.97, 0.94), 0.5, 0.9),
    'amber': ((1.0, 0.70, 0.28), 0.5, 0.9),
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

    def put(self, matrix, build):
        """Parts built in a frame of their own (`build` gets a node), placed by `matrix`."""
        part = Node('part')
        part.slots = self.slots
        build(part)
        bmesh.ops.transform(part.bm, matrix=matrix, verts=part.bm.verts)
        me = bpy.data.meshes.new('tmp')
        part.bm.to_mesh(me)
        part.bm.free()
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

    def lathe_at(self, mat, at, profile, segs):
        self.put(Matrix.Translation(Vector(at)), lambda p: p.lathe(mat, profile, segs))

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


# ------------------------------------------------------------------ the ship as light (mm in the calls)

ENGINE_Y, ENGINE_Z = 93.0, 63.0
PADS = [(x, s * 85) for x in (75, -90) for s in (1, -1)]
LINE_R = 0.0017


def octagon(x, y, z, r):
    return pts([(x, y + r * math.cos(math.pi * (i + 0.5) / 4), z + r * math.sin(math.pi * (i + 0.5) / 4)) for i in range(8)])


def solids():
    """The hull in few masses, each two rings: spine, glazed nose, wings, stern block."""
    def along_x(sec, x0, x1):
        return [pts([(x, y, z) for y, z in sec]) for x in (x0, x1)]

    def up(plan, z0, z1):
        return [pts([(x, y, z) for x, y in plan]) for z in (z0, z1)]
    out = [along_x([(-38, 36), (38, 36), (40, 70), (30, 78), (-30, 78), (-40, 70)], -108, 62),
           up([(62, 37), (96, 37), (122, 21), (122, -21), (96, -37), (62, -37)], 42, 72),
           along_x([(-42, 78), (42, 78), (34, 88), (-34, 88)], -112, -58)]
    for s in (1, -1):
        out.append(up([(x, s * y) for x, y in ((54, 40), (47, 63), (-45, 63), (-61, 47), (-61, 40))], 44, 73))
    return out


def engine(s):
    return [octagon(-108, s * ENGINE_Y, ENGINE_Z, 21), octagon(-55, s * ENGINE_Y, ENGINE_Z, 21), octagon(-46, s * ENGINE_Y, ENGINE_Z, 14)]


def wire(n, rings, mat='ice'):
    k = len(rings[0])
    for r in rings:
        for i in range(k):
            n.cyl(mat, r[i], r[(i + 1) % k], LINE_R, segs=3)
    for a, b in zip(rings, rings[1:]):
        for i in range(k):
            n.cyl(mat, a[i], b[i], LINE_R, segs=3)


def holo_ship():
    hull, fill, legs = Node('holo_hull'), Node('holo_fill'), Node('holo_legs')
    for r in solids():
        wire(hull, r)
        fill.loft('ice', r)
    out = []
    for s, side in ((1, 'p'), (-1, 's')):
        e = Node('holo_engine_' + side)
        wire(e, engine(s), 'amber')
        fill.loft('ice', engine(s))
        for x in (-90, -64):
            hull.cyl('ice', mm(x, s * 63, 60), mm(x, s * 72, 62), LINE_R, segs=3)
        out.append(e.finish())
    for px, py in PADS:
        s = 1 if py > 0 else -1
        legs.cyl('ice', mm(55 if px > 0 else -72, s * 38, 44), mm(px, py, 3), 0.0020, segs=4)
        legs.lathe_at('ice', mm(px, py, 0), [(0.009, 0.0), (0.012, 0.0), (0.012, 0.003), (0.009, 0.003)], 12)
    return [hull.finish(), fill.finish(), legs.finish(), *out]


# Where hard landings leave their dents (mm): on the wing roofs in front, on the nacelles' outer shoulders aft.
DENTS = {1: (36, 50, 74.6), 2: (36, -50, 74.6), 3: (-80, 93 + 14.6, 63 + 14.6), 4: (-80, -93 - 14.6, 63 + 14.6)}


def ship_model_dent(k):
    """A crushed panel: dark hollow, bare metal where the paint tore, one corner curled up."""
    n = Node(f'ship_model_dent_{k}')
    s = 1 if k in (1, 3) else -1
    wide = 1.0 if k <= 2 else 0.72
    ring = [(-14, -6), (-9, -11), (2, -9), (12, -11), (15, -2), (10, 9), (1, 7), (-7, 11), (-13, 5)]
    torn = [(x * 1.16, y * 1.18) for x, y in ring]
    n.prism('amber', [mm(x, s * y * wide) for x, y in torn], 'z', -0.0012, 0.0007)
    n.prism('dark', [mm(x, s * y * wide) for x, y in ring], 'z', -0.0012, 0.0013)
    for x, y, l, a in ((-4, -3, 15, 0.5), (4, 3, 12, 0.25), (-6, 5, 8, 0.9)):
        n.box('amber', mm(x, s * y * wide, 1.4), mm(l, 1.5, 0.8), 0.0, Matrix.Rotation(s * a, 4, 'Z'))
    n.box('amber', mm(12, s * 7 * wide, 4.2), mm(10, 8 * wide, 1.0), 0.0, Matrix.Rotation(-0.75, 4, 'Y') @ Matrix.Rotation(s * 0.3, 4, 'Z'))
    o = n.finish()
    if k > 2:
        o.data.transform(Matrix.Rotation(-s * math.radians(45), 4, 'X'))
    return o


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


def hexbolt(n, at, axis, r, h, mat='metal'):
    at, axis = Vector(at), Vector(axis).normalized()
    n.cyl(mat, at, at + axis * h, r, segs=6)


# ------------------------------------------------------------------ projector and desk

PLATE_R = 0.215          # the light field is 0.195 (`terrain_table.rs`, HOLO)


def projector():
    n = Node('projector')
    n.lathe('glass', [(0.0001, -0.004), (PLATE_R - 0.012, -0.004), (PLATE_R - 0.012, -0.016), (0.0001, -0.016)], 48)
    n.lathe('slate', [(PLATE_R - 0.012, 0.000), (PLATE_R, -0.003), (PLATE_R, -0.024), (PLATE_R - 0.03, -0.030), (PLATE_R - 0.03, -0.014), (PLATE_R - 0.012, -0.014)], 48)
    n.lathe('ice', [(PLATE_R - 0.0165, -0.0035), (PLATE_R - 0.0135, -0.0035), (PLATE_R - 0.0135, -0.0015), (PLATE_R - 0.0165, -0.0015)], 48)
    n.dome('teal', (0, 0, -0.004), 0.011, 0.005, segs=12)
    n.cyl('metal', (0, 0, -0.014), (0, 0, -0.075), 0.05, 0.034, segs=16)
    return n.finish()


def seat_frame(x, y, z, yaw, lean):
    """A plate in seat space facing the pilot: local x to the viewer's right, y up, z out of the plate.
    `x` ahead, `y` to starboard, `z` over the deck; `yaw` turns it to port, `lean` tips it back (deg)."""
    return (Matrix.Translation((x, -y, z)) @ Matrix.Rotation(math.radians(-90), 4, 'Z')
            @ Matrix.Rotation(math.radians(yaw), 4, 'Z') @ Matrix.Rotation(math.radians(90 - lean), 4, 'X'))


# The game has the same numbers (`desk.rs`). Side: -1 port (speed), 1 starboard (height).
PANE_W, PANE_H = 0.56, 0.308
PANES = {k: seat_frame(1.12, k * 0.575, 0.925, -20 * k, 20) for k in (-1, 1)}
START = seat_frame(0.56, -0.43, 0.950, 38, 41)
START_CAP = Vector((0.0, -0.008, 0.013))
ROCKERS = seat_frame(0.524, 0.534, 0.994, -38, 38)
ROCKER_PITCH = 0.045
ROCKER_NAMES = ('ASSIST', 'GEAR', 'HOVER')
PRINT_GAP = 0.002         # least clearance between two printed things
PRINTS = []               # (label, x0, x1, y0, y1) of every printed glyph run


def rocker_at(i):
    return Vector(((i - 1) * ROCKER_PITCH, -0.006, 0.008))


def printed(label, verts):
    xs, ys = [v.co.x for v in verts], [v.co.y for v in verts]
    PRINTS.append((label, min(xs), max(xs), min(ys), max(ys)))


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
        v.co = Vector((v.co.x * squeeze + at[0], v.co.y + at[1], at[2]))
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


def emitter(p):
    """A replaceable display cassette with two enamel clamps and a lower light strip."""
    p.box('teal', (0, 0, -0.043), (PANE_W + 0.062, PANE_H + 0.058, 0.065), 0.012)
    p.box('ink', (0, 0, -0.013), (PANE_W + 0.032, PANE_H + 0.032, 0.022), 0.006)
    for side in (-1, 1):
        x = side * (PANE_W / 2 + 0.024)
        p.box('pale', (x, 0, -0.019), (0.021, PANE_H + 0.026, 0.048), 0.005)
        for end in (-1, 1):
            p.box('gasket', (x, end * 0.142, 0.006), (0.010, 0.010, 0.004))
    y = -PANE_H / 2 - 0.012
    p.box('gasket', (0, y, -0.006), (PANE_W * 0.92, 0.018, 0.030), 0.004)
    p.box('ice', (0, y + 0.0095, 0.0), (PANE_W * 0.80, 0.0016, 0.004))


def desk(font):
    n = Node('desk')
    for k in (-1, 1):
        n.put(PANES[k], emitter)
        a = PANES[k] @ Vector((0, -PANE_H / 2 - 0.014, -0.015))
        n.cyl('slate', a, (1.33, -k * 0.56, 0.655), 0.013, segs=10)
    # The projector's column.
    n.cyl('slate', (1.235, 0, 0.50), (1.32, 0, 0.03), 0.036, 0.05, segs=14)
    n.cyl('gasket', (1.32, 0, 0.0), (1.32, 0, 0.03), 0.11, segs=20, bevel=0.006)

    def rod(a, b, r, mat, segs=12):
        n.cyl(mat, a, b, r, segs=segs)
        n.dome(mat, b, r, r * 0.6, segs=segs)
    # START: its arm out of the port arm rest, the guarded plate.
    rod((0.20, 0.33, 0.72), (0.466, 0.385, 0.758), 0.022, 'metal')
    rod((0.466, 0.385, 0.758), (0.58, 0.432, 0.914), 0.024, 'slate')

    def start(p):
        p.box('gasket', (0, 0, -0.021), (0.112, 0.106, 0.043), 0.010)
        p.box('yellow', (0, 0, 0.002), (0.104, 0.098, 0.009), 0.003)
        p.box('slate', (0, 0, 0.006), (0.088, 0.086, 0.008), 0.002)
        for x in (-0.043, 0.043):
            p.box('yellow', (x, -0.004, 0.020), (0.010, 0.070, 0.030), 0.004)
            for i in range(4):
                p.box('gasket', (x, -0.026 + i * 0.013, 0.0355), (0.008, 0.003, 0.002))
        p.cyl('gasket', (0, -0.008, 0.008), (0, -0.008, 0.0145), 0.032, segs=28)
        raised_text(p, font, 'DRIVE', 0.0085, (0, 0.034, 0.0102), 'ice')
    n.put(START, start)
    # The rocker panel: its arm out of the starboard arm rest.
    rod((0.185, -0.33, 0.71), (0.437, -0.493, 0.792), 0.022, 'gasket')
    rod((0.437, -0.493, 0.792), (0.545, -0.545, 0.955), 0.020, 'metal')

    def rockers(p):
        p.box('slate', (0, 0, -0.020), (0.160, 0.073, 0.040), 0.008)
        p.box('gasket', (0, 0, 0.001), (0.150, 0.063, 0.006), 0.002)
        for i, name in enumerate(ROCKER_NAMES):
            c = rocker_at(i)
            p.box('metal', (c.x, c.y, 0.005), (0.035, 0.033, 0.005), 0.001)
            raised_text(p, font, name, 0.0068, (c.x, 0.021, 0.0042), 'ice')
        for x in (-0.0725, 0.0725):
            hexbolt(p, (x, 0.0, 0.003), (0, 0, 1), 0.0035, 0.003)
    n.put(ROCKERS, rockers)
    return n.finish()


def controls(font):
    cap = Node('start_cap')
    cap.cyl('yellow', (0, 0, 0), (0, 0, 0.0095), 0.0245, segs=28, bevel=0.002)
    raised_text(cap, font, 'START', 0.0088, (0, 0, 0.0098), 'ink')
    ring = Node('start_ring')
    ring.lathe('amber', [(0.0262, 0.0015), (0.0300, 0.0015), (0.0300, 0.0045), (0.0262, 0.0045)], segs=28)
    out = [cap.finish(), ring.finish()]
    for i in range(3):
        r = Node(f'rocker_{i + 1}')
        r.box('gasket', (0, 0, 0.004), (0.029, 0.027, 0.014), 0.0025)
        r.box('slate', (0, -0.006, 0.0112), (0.019, 0.0045, 0.0014))
        lamp = Node(f'rocker_lamp_{i + 1}')
        lamp.box('amber', (0, -0.006, 0.0124), (0.019, 0.0045, 0.0018))
        out += [r.finish(), lamp.finish()]
    return out


def build(repo):
    font = bpy.data.fonts.load(str(repo / 'content/fonts/chakra_petch/ChakraPetch-Bold.ttf'))
    objs = [*holo_ship(), ship_model_flame('p'), ship_model_flame('s'), projector(), desk(font), *controls(font)]
    check_print()
    objs += [ship_model_dent(k) for k in DENTS]
    return {o.name: o for o in objs}


# ------------------------------------------------------------------ checks and export

def tris(o):
    o.data.calc_loop_triangles()
    return len(o.data.loop_triangles)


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
    bpy.context.view_layer.objects.active = objs['desk']
    path = out / 'cockpit_ui.glb'
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False)
    print('wrote', path)


def checks(objs):
    lo = min(v.co.z for v in objs['holo_legs'].data.vertices)
    if abs(lo) > 0.0021:
        problem(f'soles not on z = 0 ({lo:.5f})')
    bad = [n for n in NODES if n not in objs or objs[n].parent or objs[n].matrix_basis != Matrix.Identity(4)]
    if bad or len(objs) != len(NODES):
        problem(f'nodes missing or transformed: {bad}')
    total = 0
    for name in NODES:
        t = tris(objs[name])
        total += t
        print(f'tris: {name:20s} {t:5d}')
    print(f'tris: total {total}')
    if total >= 9000:
        problem(f'{total} triangles (budget 9000)')


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    ap.add_argument('--repo', default=str(Path(__file__).resolve().parents[2]))
    a = ap.parse_args(sys.argv[sys.argv.index('--') + 1:])
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    make_materials()
    objs = build(Path(a.repo))
    checks(objs)
    export(objs, out)
    print(f'{len(PROBLEMS)} problem(s)')
    if PROBLEMS:
        sys.exit(1)


main()
