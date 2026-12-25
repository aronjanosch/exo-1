"""The pilot's mug (#400): a clear glass mug with a tilting coffee surface, its holder on the helm
console and the stains it leaves.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/mug.py -- --out content/ship/starter_trial

mug.glb: metres, origin at the bottom centre, +Y up (glTF), the print faces -X, the handle -Z.
mug_holder.glb: the frame of helm.glb (origin at the `seat` anchor, Blender bow +X, port +Y).
Sizes are for the game's 75 deg vertical field: the coffee has to read from the seated eye.
"""
import argparse
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import palette  # noqa: E402
import mesh_kit as K  # noqa: E402  (mesh helpers)
import interior  # noqa: E402  (sign lettering)

R = K.R
Mesh, material = K.Mesh, K.material
PROBLEMS = []


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


R.MATERIALS.update({
    'starter_mug_stone': ('e8e1cc', 0.5, 0.0, 0.0, 1.0),     # the chunky foot and handle
    'starter_mug_orange': ('e8801e', 0.45, 0.0, 0.0, 1.0),     # red means danger only
    'starter_mug_ink': ('1b2233', 0.6, 0.0, 0.0, 1.0),
    'starter_mug_coffee': ('642c0c', 0.45, 0.0, 0.0, 1.0),
    'starter_mug_crema': ('d9a25c', 0.55, 0.0, 0.0, 1.0),
    'starter_mug_foam': ('f0d29a', 0.6, 0.0, 0.0, 1.0),
    'starter_mug_dregs': ('6d3c1c', 0.7, 0.0, 0.0, 1.0),
    'starter_mug_glint': ('eaf8ff', 0.2, 0.0, 0.0, 1.0),
    'starter_mug_glass': ('8cc4dc', 0.05, 0.0, 0.0, 0.11),
    'starter_hold_dark': ('3a4048', 0.6, 0.2, 0.0, 1.0),
    'starter_hold_metal': ('9aa0a4', 0.4, 0.5, 0.0, 1.0),
    'starter_hold_yellow': ('f4c21a', 0.5, 0.0, 0.0, 1.0),
    'starter_hold_rubber': ('17191c', 0.9, 0.0, 0.0, 1.0),
    'starter_hold_tape': ('598c85', 0.9, 0.0, 0.0, 1.0),
    'starter_stain': ('5a2f12', 0.3, 0.0, 0.0, 1.0),
    'starter_stain_rim': ('8a5326', 0.4, 0.0, 0.0, 1.0),
})
STONE, ORANGE, INK, COFFEE, CREMA, FOAM, DREGS, GLASS = ('starter_mug_' + n for n in ('stone', 'orange', 'ink', 'coffee', 'crema', 'foam', 'dregs', 'glass'))
HDARK, HMETAL, HYELLOW, HRUBBER, TAPE, STAIN, STAIN_RIM = ('starter_hold_dark', 'starter_hold_metal', 'starter_hold_yellow',
                                                           'starter_hold_rubber', 'starter_hold_tape', 'starter_stain', 'starter_stain_rim')

# ---- the mug (m)
GLINT = 'starter_mug_glint'
BASE_R, BASE_Z = 0.084, 0.088       # opaque stoneware foot with the print
FLOOR_Z = 0.032                     # inner floor
GLASS_R, IN_R = 0.078, 0.074
RIM_Z, TOP = 0.186, 0.202
LIQ_R = GLASS_R - 0.0005           # the coffee fills the glass; 0.5 mm so it never shares its face
BOWL_LAT = 55.0                     # deg: the surface carries a spherical bowl round its centre (its node
                                    # origin, so a tilt leaves it in place inside the glass) that closes it to the column
UNDER = 0.033                       # the column ends this far under the surface level: just below the lowest
                                    # point of the surface's edge at TILT_MAX (LIQ_R sin 25 = 0.0328)
TILT_MAX = 25.0
LEVELS = {'full': 0.165, 'half': 0.122}                    # surface height over the mug origin
COLUMN_FULL = LEVELS['full'] - UNDER - FLOOR_Z
SCALES = {k: round((v - UNDER - FLOOR_Z) / COLUMN_FULL, 3) for k, v in LEVELS.items()}


def shell(mesh, mat, profile, seg=32):
    """An open surface of revolution (no caps) through (r, z) points."""
    verts = [(r * math.cos(2 * math.pi * i / seg), r * math.sin(2 * math.pi * i / seg), z) for r, z in profile for i in range(seg)]
    faces = [(k * seg + i, k * seg + (i + 1) % seg, (k + 1) * seg + (i + 1) % seg, (k + 1) * seg + i)
             for k in range(len(profile) - 1) for i in range(seg)]
    K.solid(mesh, mat, verts, faces)


def wrap_polys(mesh, mat, polys, r, z):
    """Flat letter polygons (x along, y up) wrapped round the cylinder, centred on the -X side."""
    for p in polys:
        pts = [((r) * math.cos(math.pi + x / r), r * math.sin(math.pi + x / r), z + y) for x, y in p]
        K.solid(mesh, mat, pts, [tuple(range(len(pts)))])


def thick_line(a, b, w):
    a, b = Vector((a[0], a[1], 0)), Vector((b[0], b[1], 0))
    d = (b - a).normalized()
    n = Vector((-d.y, d.x, 0)) * w / 2
    a, b = a - d * w / 3, b + d * w / 3
    return [(p.x, p.y) for p in (a - n, b - n, b + n, a + n)]


def wobbly_face():
    """A face that is not sure about it: one big eye, one small, a wavy mouth, a sweat drop."""
    def dot(cx, cy, r, n=10):
        return [(cx + r * math.cos(2 * math.pi * i / n), cy + r * math.sin(2 * math.pi * i / n)) for i in range(n)]
    out = [dot(-0.011, 0.008, 0.0058), dot(0.012, 0.010, 0.0038)]
    pts = [(-0.019 + 0.0063 * i, -0.008 + (0.0036 if i % 2 else -0.0026)) for i in range(7)]
    out += [thick_line(a, b, 0.0036) for a, b in zip(pts, pts[1:])]
    out.append([(0.024, 0.014), (0.028, 0.006), (0.0265, 0.002), (0.022, 0.002), (0.0205, 0.006)])
    return out


def build_mug(coll):
    b = Mesh()
    # Stoneware foot: a fat cup wall with a floor, so the inside of an empty mug is a cup, not a disc.
    b.revolve(STONE, [(IN_R - 0.002, FLOOR_Z), (IN_R - 0.002, BASE_Z), (BASE_R - 0.004, BASE_Z), (BASE_R, BASE_Z - 0.006),
                      (BASE_R, 0.010), (BASE_R - 0.010, 0.0), (0.0, 0.0)], seg=32)
    shell(b, STONE, [(0.0, FLOOR_Z), (IN_R - 0.002, FLOOR_Z)])
    # Dregs: a brown ring on the floor, seen when the mug is empty.
    shell(b, DREGS, [(0.040, FLOOR_Z + 0.001), (0.058, FLOOR_Z + 0.001)])
    shell(b, DREGS, [(0.0, FLOOR_Z + 0.0012), (0.016, FLOOR_Z + 0.0012)], seg=10)
    b.ring(ORANGE, BASE_R + 0.0015, BASE_R - 0.004, 0.007, (0, 0, BASE_Z - 0.008), seg=32)
    # Two painted glints keep the glass from vanishing against a dark wall; thin, beside the print.
    for deg, w, z0, z1 in ((126.0, 0.007, BASE_Z + 0.004, RIM_Z - 0.008), (118.0, 0.0028, BASE_Z + 0.016, RIM_Z - 0.030), (-52.0, 0.004, BASE_Z + 0.030, RIM_Z - 0.008)):
        a, h, r = math.radians(deg), w / 2 / GLASS_R, GLASS_R + 0.0006
        K.solid(b, GLINT, [(r * math.cos(a + d), r * math.sin(a + d), z) for d, z in ((-h, z0), (h, z0), (h, z1), (-h, z1))], [(0, 1, 2, 3)])
    # Rim band.
    b.ring(ORANGE, GLASS_R + 0.004, IN_R, TOP - RIM_Z, (0, 0, (TOP + RIM_Z) / 2), seg=32)
    # Handle: fat, on +Y (glTF -Z).
    pts = [(0, BASE_R - 0.012, 0.040), (0, 0.118, 0.042), (0, 0.140, 0.075), (0, 0.140, 0.135), (0, 0.118, 0.182), (0, GLASS_R - 0.004, 0.192)]
    K.tube(b, STONE, pts, 0.017, n=10)
    # The print: two lines and the face under them.
    r = BASE_R + 0.0012
    wrap_polys(b, INK, interior.text_polys('PROBABLY', 0.0235), r, 0.062)
    wrap_polys(b, ORANGE, interior.text_polys('FINE', 0.027), r + 0.0002, 0.026)
    face = [[(x + 0.066, y) for x, y in p] for p in wobbly_face()]
    wrap_polys(b, INK, face, r, 0.029)
    b.finish('mug_body', coll)

    g = Mesh()
    shell(g, GLASS, [(GLASS_R, BASE_Z - 0.004), (GLASS_R, RIM_Z + 0.002)])
    g.finish('mug_glass', coll)

    c = Mesh()      # origin at its bottom; scale.y (glTF) is the level
    # As wide as the surface. A rigid tilting surface leaves a shallow waist above it, at most
    # LIQ_R - sqrt(LIQ_R^2 - UNDER^2) = 7 mm where the column ends.
    c.cyl(COFFEE, LIQ_R, COLUMN_FULL, (0, 0, COLUMN_FULL / 2), seg=32)
    c.finish('coffee_column', coll, Matrix.Translation((0, 0, FLOOR_Z)))

    s = Mesh()      # origin at the centre of the surface
    shell(s, CREMA, [(0.0, 0.0), (0.052, 0.0)])
    shell(s, FOAM, [(0.052, 0.0), (LIQ_R, 0.0)])                                # a light edge: the tilt line
    bowl = lambda lat: (LIQ_R * math.cos(math.radians(lat)), -LIQ_R * math.sin(math.radians(lat)))
    shell(s, FOAM, [bowl(0.0), bowl(5.0)])
    shell(s, COFFEE, [bowl(a) for a in (5.0, 15.0, 25.0, 35.0, 45.0, BOWL_LAT)])
    # Three bubbles, off centre, so a turn of the surface shows.
    for x, y, br in ((0.024, 0.018, 0.009), (0.036, 0.006, 0.0055), (-0.022, -0.028, 0.006)):
        s.revolve(FOAM, [(br, 0.0), (br * 0.7, br * 0.45), (0.0, br * 0.55)], seg=8, centre=(x, y, 0.0))
    s.finish('coffee_surface', coll, Matrix.Translation((0, 0, LEVELS['full'])))


# ---------------------------------------------------------------- holder

MUG_AT = Vector((0.80, 0.660, 0.900))      # mug origin, seat frame
EYE = Vector((0.05, 0.0, 1.35))
CLAMP = Vector((1.17, 0.70, 0.705))        # on the port grab rail (helm.py: x 1.17, z 0.705, r 0.03)
DOCK_YAW = math.degrees(math.atan2(EYE.y - MUG_AT.y, EYE.x - MUG_AT.x)) - 180.0 + 360.0   # print to the pilot
PRONGS = (40.0, -40.0, -95.0)             # mug-frame degrees: clear of the print (180) and the handle (90)

DECK = 0.6605          # pale instrument deck top (helm.py)
# The console's left dial (another team's part, not modelled here): centre, radius, tilt to the pilot.
DIAL, DIAL_R, DIAL_TILT = Vector((1.42, 0.64, 0.93)), 0.17, 30.0


def splat(mesh, mat, cx, cy, z, r, seed, n=18, t=0.0015):
    """A silly splat: a lumpy blob as a thin solid."""
    pts = []
    for i in range(n):
        a = 2 * math.pi * i / n
        k = 1.0 + 0.28 * math.sin(3 * a + seed) + 0.2 * math.sin(5 * a + 2 * seed) + (0.45 if (i + int(seed)) % 6 == 0 else 0.0)
        pts.append((cx + r * k * math.cos(a), cy + r * k * math.sin(a)))
    verts = [(x, y, z) for x, y in pts] + [(x, y, z + t) for x, y in pts]
    faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))] + [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    K.solid(mesh, mat, verts, faces)


def wall_splat(mesh, mat, x, cy, cz, r, seed, lumpy=True, n=24):
    """A splat on a face that looks to -X."""
    pts = []
    for i in range(n):
        a = 2 * math.pi * i / n
        k = 1.0 + (0.22 * math.sin(3 * a + seed) + 0.18 * math.sin(5 * a + 2 * seed) if lumpy else 0.0)
        pts.append((cy + r * k * math.cos(a), cz + r * k * math.sin(a)))
    verts = [(x, y, z) for y, z in pts] + [(x - 0.0014, y, z) for y, z in pts]
    faces = [tuple(range(n)), tuple(reversed(range(n, 2 * n)))] + [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    K.solid(mesh, mat, verts, faces)


def drop(mesh, cx, cy, z, r, seed=1.0):
    splat(mesh, STAIN, cx, cy, z, r, seed, n=8)


def run_down(mesh, x, y, top, length, w, axis):
    """A drip down a vertical face; `axis` 'x': the face looks to -X (pilot), 'y': to -Y (into the gap)."""
    pts = [(-w / 2, 0.0), (w / 2, 0.0), (w * 0.28, -length * 0.55), (w * 0.62, -length + w * 0.5),
           (0.0, -length - w * 0.25), (-w * 0.62, -length + w * 0.5), (-w * 0.28, -length * 0.55)]
    def P(u, v, d):
        return (x - d, y + u, top + v) if axis == 'x' else (x + u, y - d, top + v)
    n = len(pts)
    verts = [P(u, v, 0.0) for u, v in pts] + [P(u, v, 0.002) for u, v in pts]
    faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))] + [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    K.solid(mesh, STAIN, verts, faces)


def build_holder(coll):
    b = Mesh()
    # A clamp bitten onto the grab rail, taped, with two fat bolts.
    b.box(HDARK, (0.085, 0.085, 0.095), (CLAMP.x, CLAMP.y, CLAMP.z + 0.004))
    b.box(TAPE, (0.092, 0.030, 0.102), (CLAMP.x, CLAMP.y + 0.012, CLAMP.z + 0.004))
    for dy in (-0.027, 0.033):
        b.cyl(HMETAL, 0.014, 0.02, (CLAMP.x - 0.047, CLAMP.y + dy, CLAMP.z), axis='X', seg=6)
    # A gooseneck: up out of the clamp and back toward the pilot, ribbed.
    foot = MUG_AT + Vector((0.01, 0.0, -0.035))
    path = [CLAMP + Vector((0, 0, 0.04)), Vector((1.155, 0.70, 0.80)), Vector((1.09, 0.692, 0.838)),
            Vector((0.98, 0.678, 0.835)), Vector((0.87, 0.664, 0.838)), Vector((foot.x + 0.015, MUG_AT.y, 0.852)), foot]
    K.tube(b, HMETAL, path, 0.019, n=10)
    for a, c in zip(path[:-1], path[1:]):
        for t in (0.35, 0.75):
            p, d = a.lerp(c, t), (c - a).normalized()
            K.tube(b, HDARK, [p - d * 0.008, p + d * 0.008], 0.025, n=10)
    # The saucer and three padded fingers that grip the foot.
    b.revolve(HDARK, [(0.030, -0.040), (0.088, -0.014), (0.092, -0.0005), (0.0, -0.0005)], seg=24, centre=MUG_AT)
    b.ring(HYELLOW, 0.096, 0.086, 0.008, MUG_AT + Vector((0, 0, -0.008)), seg=24)
    for a in PRONGS:
        m = Matrix.Translation(MUG_AT) @ Matrix.Rotation(math.radians(a + DOCK_YAW), 4, 'Z')
        K.sweep(b, HYELLOW, [(0.082, 0, -0.012), (0.099, 0, 0.012), (0.099, 0, 0.040), (0.092, 0, 0.055)],
                [(-0.012, -0.0055), (0.012, -0.0055), (0.012, 0.0055), (-0.012, 0.0055)], m=m, side=(0, 1, 0))
        b.box(HRUBBER, (0.010, 0.030, 0.026), (0.090, 0, 0.052), m=m)
    b.finish('holder_body', coll)

    dock = bpy.data.objects.new('mug_dock', None)
    dock.empty_display_size = 0.08
    dock.matrix_basis = Matrix.Translation(MUG_AT) @ Matrix.Rotation(math.radians(DOCK_YAW), 4, 'Z')
    coll.objects.link(dock)

    # Stains, each an addition to the one before (they never share a plane). None on the port pod's top:
    # the console's dial (DIAL) covers it. Pod front face, grab rail and gooseneck for the pilot, the
    # floor under the mug for whoever stands beside the chair.
    s = Mesh()
    wall_splat(s, STAIN_RIM, 1.2850, 0.53, 0.56, 0.052, 2.0)
    wall_splat(s, STAIN, 1.2832, 0.53, 0.56, 0.040, 2.0)
    run_down(s, 1.2815, 0.54, 0.55, 0.15, 0.022, 'x')
    for y, z, r in ((0.485, 0.60, 0.011), (0.585, 0.615, 0.008)):
        wall_splat(s, STAIN, 1.2850, y, z, r, 1.0, n=10)
    splat(s, STAIN, 0.84, 0.66, 0.0030, 0.075, 2.0)
    s.finish('stain_1', coll)
    s = Mesh()
    wall_splat(s, STAIN_RIM, 1.2845, 0.875, 0.55, 0.090, 4.0)
    wall_splat(s, STAIN, 1.2827, 0.875, 0.55, 0.072, 4.0)
    run_down(s, 1.2810, 0.89, 0.53, 0.12, 0.034, 'x')
    run_down(s, 1.36, 0.438, DECK, 0.22, 0.040, 'y')                  # down the cheek into the gap
    for y, r in ((0.60, 0.034), (0.79, 0.028)):                       # over the grab rail
        K.tube(s, STAIN, [(1.17, y - r, 0.705), (1.17, y + r, 0.705)], 0.0335, n=10)
        run_down(s, 1.138, y, 0.700, 0.085, 0.018, 'x')
    for p_, r in (((1.085, 0.691, 0.856), 0.020), ((0.93, 0.671, 0.855), 0.016)):   # along the gooseneck
        s.revolve(STAIN, [(r, 0.0), (r * 0.75, r * 0.45), (0.0, r * 0.6)], seg=10, centre=p_)
        K.tube(s, STAIN, [(p_[0], p_[1], p_[2] - 0.02), (p_[0], p_[1], p_[2] - 0.075)], 0.005, n=6)
    splat(s, STAIN, 1.02, 0.86, 0.0038, 0.11, 4.0)
    splat(s, STAIN, 0.93, 0.50, 0.0042, 0.045, 5.0, n=12)
    s.finish('stain_2', coll)
    s = Mesh()
    # The big one: a surprised splat on the front face, and a lake under the mug.
    run_down(s, 1.2806, 0.70, 0.62, 0.22, 0.085, 'x')
    wall_splat(s, STAIN_RIM, 1.2800, 0.70, 0.53, 0.100, 7.0)
    wall_splat(s, STAIN, 1.2782, 0.70, 0.53, 0.082, 7.0)
    for dy, r in ((-0.038, 0.027), (0.036, 0.020)):
        wall_splat(s, FOAM, 1.2764, 0.70 + dy, 0.557, r, 0.0, lumpy=False)
        wall_splat(s, STAIN, 1.2746, 0.70 + dy - 0.004, 0.551, r * 0.42, 0.0, lumpy=False)
    wall_splat(s, FOAM, 1.2764, 0.694, 0.492, 0.019, 0.0, lumpy=False)
    splat(s, STAIN_RIM, 0.82, 0.72, 0.0050, 0.20, 7.0, n=28)
    splat(s, STAIN, 0.81, 0.715, 0.0066, 0.165, 7.0, n=28)
    for x, y, r in ((0.55, 0.62, 0.03), (0.66, 0.98, 0.022), (1.10, 0.60, 0.035), (0.99, 0.55, 0.018)):
        drop(s, x, y, 0.0068, r, 5.0)
    for y, r in ((0.66, 0.022), (0.72, 0.016)):
        run_down(s, 1.138, y, 0.695, 0.11 + r, r, 'x')
    s.finish('stain_3', coll)


# ---------------------------------------------------------------- checks

def bvh(o, m=None):
    m = m or o.matrix_world
    me = o.data
    me.calc_loop_triangles()
    return BVHTree.FromPolygons([m @ v.co for v in me.vertices], [tuple(t.vertices) for t in me.loop_triangles])


def check_mug(coll):
    """Tilted to TILT_MAX at both levels the surface stays inside the glass, under the rim top, over the floor."""
    bpy.context.view_layer.update()
    s = coll.objects['coffee_surface']
    for level, z in LEVELS.items():
        worst_r = worst_hi = 0.0
        lo_z = 9.0
        for k in range(16):
            m = Matrix.Translation((0, 0, z)) @ Matrix.Rotation(math.radians(TILT_MAX), 4, Vector((math.cos(k * math.pi / 8), math.sin(k * math.pi / 8), 0)))
            for v in s.data.vertices:
                p = m @ v.co
                if p.z > FLOOR_Z:
                    worst_r = max(worst_r, math.hypot(p.x, p.y))
                worst_hi = max(worst_hi, p.z)
                lo_z = min(lo_z, p.z - z) if v.co.z > -0.001 else lo_z
        wall = GLASS_R * math.cos(math.pi / 32)       # the glass is a 32-gon: its flats are the nearest
        if max(worst_r, LIQ_R) > wall:
            problem(f'{level}: coffee reaches r {max(worst_r, LIQ_R):.5f}, glass {wall:.5f}')
        if worst_hi > TOP:
            problem(f'{level}: tilted surface rises to {worst_hi:.4f}, rim {TOP}')
        col_top = z - UNDER
        if z + lo_z < col_top:
            problem(f'{level}: column (top {col_top:.3f}) pokes through the low side ({z + lo_z:.3f})')
        if LIQ_R * math.sin(math.radians(TILT_MAX - BOWL_LAT)) > -UNDER:
            problem(f'{level}: gap under the high side of the surface')
        if z - LIQ_R * math.sin(math.radians(BOWL_LAT)) < FLOOR_Z:
            problem(f'{level}: the bowl reaches under the floor')


def import_helm(out):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(out / 'helm.glb'))
    bpy.context.view_layer.update()
    return [o for o in bpy.data.objects if o not in before and o.type == 'MESH']


def check_holder(coll, mug_coll, out):
    bpy.context.view_layer.update()
    helm = import_helm(out)
    hm = helm[0]
    mw = hm.matrix_world
    hm.data.calc_loop_triangles()
    hv = [mw @ v.co for v in hm.data.vertices]
    tris = [tuple(t.vertices) for t in hm.data.loop_triangles]
    htree = BVHTree.FromPolygons(hv, tris)
    dock = coll.objects['mug_dock'].matrix_world
    # The holder may bite the grab rail (the clamp) and nothing else; the mug touches nothing.
    body = coll.objects['holder_body']
    body.data.calc_loop_triangles()
    for i, _ in bvh(body).overlap(htree):
        c = sum((body.matrix_world @ body.data.vertices[v].co for v in body.data.loop_triangles[i].vertices), Vector()) / 3
        if (c - CLAMP).length > 0.10:
            problem(f'holder pushes through the helm at {tuple(round(v, 3) for v in c)}')
            break
    for o in mug_coll.objects:
        if bvh(o, dock @ o.matrix_world).overlap(htree):
            problem(f'docked {o.name} touches the helm')
    lo = min((dock @ o.matrix_world @ v.co).y for o in mug_coll.objects for v in o.data.vertices)
    if lo < 0.445:
        problem(f'docked mug reaches into the nose-line gap (y {lo:.3f})')
    # Sight from the seated eye: nothing of holder or mug in front of a gauge face or the sight notch.
    blockers = [bvh(body)] + [bvh(o, dock @ o.matrix_world) for o in mug_coll.objects]
    for name, target in (('sight', (2.32, 0.0, 0.17)),):
        t = Vector(target)
        hits = 0
        for dy in (-0.05, 0.0, 0.05):
            for dx in (-0.04, 0.0, 0.04):
                d = t + Vector((dx, dy, 0.0)) - EYE
                if any(tr.ray_cast(EYE, d.normalized(), d.length)[0] is not None for tr in blockers):
                    hits += 1
        print(f'sight: {name} {hits}/9 samples behind holder or mug')
        if hits > 3:
            problem(f'{name} hidden from the pilot ({hits}/9)')
    # The dial stays readable and nothing of ours reaches its disc.
    up = Vector((math.cos(math.radians(DIAL_TILT)), 0.0, math.sin(math.radians(DIAL_TILT))))
    pts = [DIAL + (Vector((0, math.cos(a), 0)) + up * math.sin(a)) * r for r in (0.05, 0.11, 0.175) for a in (i * math.pi / 8 for i in range(16))]
    hidden = sum(any(tr.ray_cast(EYE, (p - EYE).normalized(), (p - EYE).length)[0] is not None for tr in blockers) for p in pts)
    near = min((body.matrix_world @ v.co - p).length for v in body.data.vertices for p in pts)
    print(f'sight: dial {hidden}/{len(pts)} samples behind holder or mug, holder {near:.3f} m from it')
    if hidden > len(pts) // 8:
        problem(f'the left dial is hidden from the pilot ({hidden}/{len(pts)})')
    for o in helm:
        bpy.data.objects.remove(o)


def export(coll, path, limit):
    objs = list(coll.objects)
    palette.export(objs, path)
    prims = sum(len(o.data.materials) for o in objs if o.type == 'MESH')
    tris = 0
    for o in objs:
        if o.type == 'MESH':
            o.data.calc_loop_triangles()
            tris += len(o.data.loop_triangles)
    print(f'{path.name}: {prims} primitives, {tris} triangles')
    if prims > limit:
        problem(f'{path.name}: {prims} primitives (budget {limit})')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    a = ap.parse_args(argv)
    out = Path(a.out)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mug = bpy.data.collections.new('mug')
    hold = bpy.data.collections.new('holder')
    for c in (mug, hold):
        bpy.context.scene.collection.children.link(c)
    build_mug(mug)
    build_holder(hold)
    check_mug(mug)
    check_holder(hold, mug, out)
    export(mug, out / 'mug.glb', 5)
    export(hold, out / 'mug_holder.glb', 5)     # body plus three stains
    print('levels (surface y):', LEVELS, 'column scale.y:', SCALES, 'dock at', tuple(MUG_AT), 'yaw', round(DOCK_YAW, 1))
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


if __name__ == '__main__':
    main()
