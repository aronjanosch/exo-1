"""The starter ship's reactor (#393, greybox): a fat, patched-up boiler with a glowing heart in a glass
column, derived from art/ship/reactor.py, whose mesh helpers it imports.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/reactor.py -- --out content/ship/starter_trial

Writes <out>/reactor.glb. Frame: metres, origin on the lower-deck floor under the axis, Blender Z
up, front -Y (glTF +Z, aft in the ship: toward the service door). Angles here are measured from the
front toward starboard, as hull_layout.polar. The main deck's top is at z 2.9, so everything above
it is seen from the corridor and everything below from the service space.

The export's rest pose is the running state. STATES holds the other states as offsets from it, per
node, in the node's own glTF axes (y up; rx, ry, rz in degrees); the game drives them, the review
script renders them.
"""
import argparse
import importlib.util
import math
import os
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import palette  # noqa: E402

ROOT = HERE.parents[1]

# art/ship/reactor.py has this file's name, so it is loaded by path.
_spec = importlib.util.spec_from_file_location('ship_reactor', ROOT / 'art/ship/reactor.py')
R = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(R)
Mesh, frame, material, fresh_collection = R.Mesh, R.frame, R.material, R.fresh_collection

TRIANGLE_BUDGET = 9000
TOP = H.REACTOR_H
DECK = H.MAIN - H.LOWER          # the main deck's top in this frame

GLASS_R = 0.70
GLASS_Z = (1.26, 4.14)
# The heart floats in the glass: point at z 2.25 (ship y 3.45), lobe tops at 3.70 (ship y 4.90). From
# the corridor the deck edge hides all below y 3.77, so a lower point leaves two ovals; a higher heart
# is lost to the service door under the lower ceiling.
HEART_Z = 2.975
HEART_W, HEART_H = 1.34, 1.45
# A full body, a heart from all four sides of the ship: it has four lobes, on the diagonals. Profiles
# run from the top centre to the point, (radius of the half width, z of the height); LOBE is the
# section through a diagonal, VALLEY the one facing bow, stern, port or starboard, which is the notch.
HEART_LOBE = ((0.0, 0.62), (0.30, 0.90), (0.50, 0.99), (0.66, 1.0), (0.81, 0.95), (0.92, 0.85), (0.98, 0.74), (1.0, 0.62))
HEART_VALLEY = (0.62, 0.62, 0.64, 0.66, 0.68, 0.68, 0.66, 0.62)     # z at LOBE's radii
HEART_TAIL = ((0.93, 0.50), (0.73, 0.37), (0.48, 0.23), (0.23, 0.10), (0.0, 0.0))
HEART_SHARP = 0.8                  # how fast the lobes rise off the valleys
DAMPER_Z = 3.95                   # running: drawn up over the heart; off and scram drop it across the notch
DAMPER_R, DAMPER_H = 0.87, 0.38
RINGS = ((1.58, 0.76, 0.89, 'x', 11.0), (4.00, 0.93, 1.00, 'z', -10.0))   # height, radii, rest tilt
# Kept out of the views of the heart: corridor, stair top, start stand and service door.
CLAWS = (-104.0, -127.0, 120.0)
FLANGE_DEG = 100.0                # the coolant hoses' flanges, starboard
CLAW_PATH = ((1.00, 0.55), (1.09, 1.45), (1.09, 3.30), (1.05, 3.85), (0.95, 4.18), (0.74, 4.30))
FLAPS = (142.0, -142.0, -45.0)    # none straight toward the corridor: an open flap would hide the beacon
FLAP_HINGE, FLAP_TIP = (0.62, 4.60), (0.96, 4.45)     # (radius, height) on the crown's dome

# name: (hex colour, roughness, metallic, emission strength, alpha)
R.MATERIALS.update({
    'starter_reactor_boiler': ('c4622a', 0.55, 0.2, 0.0, 1.0),
    'starter_reactor_cream': ('ded6bc', 0.6, 0.1, 0.0, 1.0),
    'starter_reactor_dark': ('3d434b', 0.65, 0.35, 0.0, 1.0),
    'starter_reactor_steel': ('9aa3a8', 0.4, 0.6, 0.0, 1.0),
    'starter_reactor_teal': ('4f9890', 0.6, 0.15, 0.0, 1.0),
    'starter_reactor_yellow': ('eebd22', 0.55, 0.1, 0.0, 1.0),
    'starter_reactor_red': ('c0362c', 0.5, 0.05, 0.0, 1.0),
    'starter_reactor_glass': ('a8d8f0', 0.05, 0.0, 0.0, 0.10),
    'starter_reactor_core': ('5cc8ff', 0.3, 0.0, 3.2, 1.0),
    'starter_reactor_ring_glow': ('6fd0ff', 0.3, 0.0, 2.5, 1.0),
    'starter_reactor_vent': ('3a2a22', 0.7, 0.0, 0.0, 1.0),
    'starter_reactor_beacon': ('6a4a20', 0.25, 0.0, 0.0, 1.0),
    'lamp_off': ('2a3a40', 0.3, 0.0, 0.0, 1.0),
})
BOILER, CREAM, DARK, STEEL, TEAL, YELLOW, RED = ('starter_reactor_' + n for n in ('boiler', 'cream', 'dark', 'steel', 'teal', 'yellow', 'red'))


def _glow(core, ring, beacon=((0.42, 0.29, 0.13), 0.0), vent=((0.23, 0.16, 0.13), 0.0)):
    return {'core_glow': core, 'ring_1': ring, 'ring_2': ring, 'beacon': beacon, 'vent_glow': vent}


def _flaps(deg):
    return {f'vent_flap_{i + 1}': {'rx': deg} for i in range(len(FLAPS))}


_LEVEL = {'ring_1': {'rx': -RINGS[0][4]}, 'ring_2': {'rz': -RINGS[1][4]}}
# Offsets from the exported (running) pose; glow = (sRGB colour, emission strength) per node.
PRIME_LEVELS = 5                   # as the start stand's prime column


def _mix(a, b, u):
    return tuple(round(x + (y - x) * u, 3) for x, y in zip(a, b))


def _priming(n):
    """Level n of the prime column: the heart grows and glows brighter, the damper lifts off it like a
    lid, the rings tip out of level and turn, the vents start to puff. Dark blue rising toward the running
    blue: red and orange mean trouble (hot, SCRAM) and never show here."""
    u = (n - 1) / (PRIME_LEVELS - 1)
    size = 0.5 + 0.5 * u
    lid = HEART_Z + (HEART_LOBE[3][1] - 0.5) * HEART_H * size + DAMPER_H / 2 + 0.03 - DAMPER_Z
    return {'pose': {'core_glow': {'scale': round(size, 3)}, 'damper': {'y': round(min(lid, -0.02), 3)},
                     'ring_1': {'rx': -RINGS[0][4] * (1 - u), 'ry': 18.0 * n},
                     'ring_2': {'rz': -RINGS[1][4] * (1 - u), 'ry': -18.0 * n}, **_flaps(-7.0 * (n - 1))},
            'glow': _glow((_mix((0.02, 0.07, 0.42), (0.20, 0.55, 0.92), u), round(0.5 + 0.9 * u, 2)),
                          (_mix((0.03, 0.10, 0.50), (0.26, 0.62, 0.95), u), round(0.5 + 1.0 * u, 2)),
                          vent=(_mix((0.02, 0.08, 0.45), (0.20, 0.55, 0.95), u), round(1.5 * u, 2)))}


STATES = {
    'off': {'pose': {'damper': {'y': -0.85}, **_LEVEL}, 'glow': _glow(((0.10, 0.12, 0.17), 0.0), ((0.2, 0.22, 0.25), 0.0))},
    **{f'starting_{n}': _priming(n) for n in range(1, PRIME_LEVELS + 1)},
    'running': {'pose': {}, 'glow': _glow(((0.36, 0.78, 1.0), 2.4), ((0.44, 0.82, 1.0), 2.5))},
    'hot': {'pose': {'damper': {'y': 0.02}, 'ring_1': {'ry': 70.0, 'rz': 9.0}, 'ring_2': {'rx': -11.0}, **_flaps(-70.0)},
            'glow': _glow(((1.0, 0.22, 0.0), 1.7), ((1.0, 0.45, 0.08), 3.0), ((1.0, 0.62, 0.02), 9.0), ((1.0, 0.36, 0.05), 6.0))},
    'scram': {'pose': {'damper': {'y': -1.05, 'rz': 14.0}, **_LEVEL},
              'glow': _glow(((0.55, 0.02, 0.02), 0.8), ((0.3, 0.05, 0.04), 0.0), ((1.0, 0.02, 0.01), 7.0))},
}


# ---------------------------------------------------------------- shared helpers (controls.py too)

def pol(r, deg, z=0.0):
    a = math.radians(deg)
    return Vector((r * math.sin(a), -r * math.cos(a), z))


def solid(mesh, mat, verts, faces, m=None):
    vs = [mesh.bm.verts.new(v) for v in verts]
    for f in faces:
        mesh.bm.faces.new([vs[i] for i in f])
    return mesh._place(vs, mat, m or Matrix.Identity(4))


def sweep(mesh, mat, pts, ring, m=None, side=None):
    """A closed tube along the polyline `pts`; `ring` holds (u, v) section offsets, u sideways."""
    pts = [Vector(p) for p in pts]
    loops = []
    side = None if side is None else Vector(side)
    for i, p in enumerate(pts):
        d0 = (p - pts[i - 1]).normalized() if i else (pts[1] - p).normalized()
        d1 = (pts[i + 1] - p).normalized() if i + 1 < len(pts) else d0
        t = (d0 + d1).normalized()
        if side is None:
            side = t.orthogonal().normalized()
        side = (side - t * side.dot(t)).normalized()
        up = t.cross(side)
        k = 1.0 / max(0.5, t.dot(d0))      # mitre: keeps the section's width round a bend
        loops.append([p + (side * u + up * v) * k for u, v in ring])
    n = len(ring)
    verts = [v for loop in loops for v in loop]
    faces = [(i * n + j, i * n + (j + 1) % n, (i + 1) * n + (j + 1) % n, (i + 1) * n + j)
             for i in range(len(pts) - 1) for j in range(n)]
    faces += [tuple(reversed(range(n))), tuple(range(len(verts) - n, len(verts)))]
    return solid(mesh, mat, verts, faces, m)


def tube(mesh, mat, pts, r, n=8, m=None):
    return sweep(mesh, mat, pts, [(r * math.cos(2 * math.pi * i / n), r * math.sin(2 * math.pi * i / n)) for i in range(n)], m)


def heart_outline(w, h, n=20):
    """A heart in (x, z), w wide and h tall, centred on its box."""
    pts = []
    for i in range(n):
        t = 2 * math.pi * i / n
        pts.append((16 * math.sin(t) ** 3, 13 * math.cos(t) - 5 * math.cos(2 * t) - 2 * math.cos(3 * t) - math.cos(4 * t)))
    xs, zs = [p[0] for p in pts], [p[1] for p in pts]
    cx, cz = (max(xs) + min(xs)) / 2, (max(zs) + min(zs)) / 2
    return [((x - cx) * w / (max(xs) - min(xs)), (z - cz) * h / (max(zs) - min(zs))) for x, z in pts]


def heart_body(mesh, mat, w, h, seg=32):
    """The four-lobed heart, centred on its box."""
    rings = []
    for i in range(1, len(HEART_LOBE) + len(HEART_TAIL) - 1):
        ring = []
        for k in range(seg):
            a = 2 * math.pi * k / seg
            if i < len(HEART_LOBE):
                r, z = HEART_LOBE[i]
                z = HEART_VALLEY[i] + (z - HEART_VALLEY[i]) * abs(math.sin(2 * a)) ** HEART_SHARP
            else:
                r, z = HEART_TAIL[i - len(HEART_LOBE)]
            ring.append((r * w / 2 * math.sin(a), -r * w / 2 * math.cos(a), (z - 0.5) * h))
        rings.append(ring)
    n = len(rings)
    verts = [v for ring in rings for v in ring] + [(0, 0, (HEART_LOBE[0][1] - 0.5) * h), (0, 0, -h / 2)]
    top, tip = len(verts) - 2, len(verts) - 1
    faces = [(i * seg + k, (i + 1) * seg + k, (i + 1) * seg + (k + 1) % seg, i * seg + (k + 1) % seg)
             for i in range(n - 1) for k in range(seg)]
    faces += [(top, k, (k + 1) % seg) for k in range(seg)]
    faces += [(tip, (n - 1) * seg + (k + 1) % seg, (n - 1) * seg + k) for k in range(seg)]
    return solid(mesh, mat, verts, faces)


def puffy(mesh, mat, outline, layers, m=None):
    """A cushion from a plan outline in (x, z): `layers` are (y, scale) from front to back."""
    n = len(outline)
    verts = [(x * s, y, z * s) for y, s in layers for x, z in outline]
    faces = [(i * n + j, i * n + (j + 1) % n, (i + 1) * n + (j + 1) % n, (i + 1) * n + j)
             for i in range(len(layers) - 1) for j in range(n)]
    faces += [tuple(reversed(range(n))), tuple(range(len(verts) - n, len(verts)))]
    return solid(mesh, mat, verts, faces, m)


def bolt(mesh, mat, at, normal, r=0.04, h=0.035):
    """A hex bolt head standing on a surface."""
    m = Matrix.Translation(at) @ Vector(normal).normalized().to_track_quat('Z', 'Y').to_matrix().to_4x4()
    mesh.cyl(mat, r, h, (0, 0, h / 2 - 0.008), seg=6, m=m)


# ---------------------------------------------------------------- the reactor

OCT = math.pi / 8                  # phase that turns a flat side of the octagon to the front


def face(deg, r, z, roll=0.0):
    """A frame on a flat: local -Y out of the face, x along it."""
    return frame(pol(r, deg, z), rz=deg) @ Matrix.Rotation(math.radians(roll), 4, 'Y')


APOTHEM = 1.19 * math.cos(OCT)     # the boiler's flats


def build_base(b):
    b.revolve(DARK, [(1.17, 0.0), (1.17, 0.13)], seg=8, phase=OCT)
    b.revolve(BOILER, [(1.13, 0.11), (1.19, 0.30), (1.19, 0.80), (1.00, 1.08), (0.78, 1.14)], seg=8, phase=OCT)
    # Hazard band round the foot: a yellow hoop with slanted dark bars.
    b.revolve(YELLOW, [(1.192, 0.16), (1.198, 0.30)], seg=8, phase=OCT)
    for k in range(8):
        m = face(45 * k, APOTHEM + 0.012, 0.23)
        for x in (-0.30, -0.05, 0.20):
            solid(b, DARK, [(x, 0, -0.068), (x + 0.11, 0, -0.068), (x + 0.21, 0, 0.068), (x + 0.10, 0, 0.068),
                            (x, 0.02, -0.068), (x + 0.11, 0.02, -0.068), (x + 0.21, 0.02, 0.068), (x + 0.10, 0.02, 0.068)],
                  [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)], m)
    # Big bolts at every corner of the shoulder.
    for k in range(8):
        deg = 45 * k + 22.5
        bolt(b, STEEL, pol(1.145, deg, 0.74), pol(1.0, deg), r=0.065, h=0.05)
    # The neck under the column.
    b.revolve(STEEL, [(0.80, 1.12), (0.80, 1.22), (0.68, 1.34)], seg=16)
    b.ring(YELLOW, 0.815, 0.77, 0.035, (0, 0, 1.17), seg=16)
    # Repair plates, bolted on crooked.
    for deg, w, h, z, roll in ((45, 0.48, 0.32, 0.54, -9.0), (180, 0.62, 0.42, 0.57, 4.0)):
        m = face(deg, APOTHEM + 0.02, z, roll)
        b.box(TEAL, (w, 0.045, h), (0, 0, 0), m=m)
        for x in (-w / 2 + 0.06, w / 2 - 0.06):
            for dz in (-h / 2 + 0.06, h / 2 - 0.06):
                b.cyl(STEEL, 0.028, 0.03, (x, -0.03, dz), axis='Y', seg=6, m=m)


def build_charm(b):
    # A fat gauge like an eye, on the front flat, with a heavy brow.
    m = face(0, APOTHEM, 0.63)
    b.cyl(DARK, 0.245, 0.07, (0, -0.02, 0), axis='Y', seg=20, m=m)
    b.ring(STEEL, 0.235, 0.195, 0.05, (0, -0.05, 0), axis='Y', seg=20, m=m)
    b.cyl(CREAM, 0.205, 0.02, (0, -0.058, 0), axis='Y', seg=20, m=m)
    b.cyl(DARK, 0.075, 0.015, (0.035, -0.072, -0.03), axis='Y', seg=14, m=m)
    b.cyl(CREAM, 0.022, 0.008, (0.06, -0.082, -0.008), axis='Y', seg=8, m=m)
    b.box(RED, (0.025, 0.008, 0.15), (-0.05, -0.078, 0.03), m=m @ Matrix.Rotation(math.radians(0), 4, 'Y'))
    b.box(DARK, (0.48, 0.07, 0.07), (0, -0.035, 0.27), m=m @ Matrix.Rotation(math.radians(-5), 4, 'Y'))
    # A heart-shaped patch, riveted on.
    m = face(-45, APOTHEM + 0.02, 0.60, 12.0)
    puffy(b, RED, heart_outline(0.46, 0.40), ((-0.035, 0.90), (-0.012, 1.0), (0.02, 1.0)), m)
    for x, z in ((-0.12, 0.09), (0.12, 0.09), (0.0, -0.11)):
        b.cyl(CREAM, 0.024, 0.03, (x, -0.045, z), axis='Y', seg=6, m=m)
    # A mug somebody left on a little shelf.
    m = face(27, 1.02, 0.93)
    b.box(DARK, (0.26, 0.20, 0.03), (0, -0.02, 0), m=m)
    b.cyl(CREAM, 0.075, 0.17, (-0.02, -0.04, 0.095), seg=12, m=m)
    b.cyl(DARK, 0.062, 0.006, (-0.02, -0.04, 0.183), seg=12, m=m)
    b.ring(CREAM, 0.05, 0.03, 0.022, (0.068, -0.04, 0.095), axis='Y', seg=10, m=m)
    b.cyl(RED, 0.078, 0.035, (-0.02, -0.04, 0.09), seg=12, m=m)
    # Coolant flanges (starboard fore) and the power flange (port); hoses and cables belong to the
    # pump model and the dressing.
    for z in (0.42, 0.70):
        m = face(90, APOTHEM + 0.01, z) @ Matrix.Translation((APOTHEM * math.tan(math.radians(FLANGE_DEG - 90)), 0, 0))
        b.cyl(STEEL, 0.132, 0.06, (0, -0.01, 0), axis='Y', seg=12, m=m)
    # A chunky flange plugged into the port shoulder, aft of the claws: the power cable screws onto it.
    a = math.radians(H.GLAND_DEG + 90)
    m = face(-90, H.GLAND_R * math.cos(a) - 0.15, H.GLAND_Y) @ Matrix.Translation((H.GLAND_R * math.sin(a), 0, 0))
    b.cyl(STEEL, 0.16, 0.10, (0, -0.06, 0), axis='Y', seg=12, m=m)
    b.cyl(DARK, 0.115, 0.06, (0, -0.122, 0), axis='Y', seg=12, m=m)
    for k in range(6):
        u = math.radians(60 * k + 30)
        b.cyl(CREAM, 0.022, 0.028, (0.132 * math.cos(u), -0.116, 0.132 * math.sin(u)), axis='Y', seg=6, m=m)


def build_bay(b, coll):
    """The canister sockets on the shoulder, and their slot and lamp nodes."""
    s, c = math.sin(math.radians(H.SLOT_TILT)), math.cos(math.radians(H.SLOT_TILT))
    for i, deg in enumerate(H.SLOT_DEG, start=1):
        out = pol(1.0, deg) * s + Vector((0, 0, c))
        seat = pol(H.SLOT_R, deg, H.SLOT_Y)
        m = Matrix.Translation(seat) @ out.to_track_quat('Z', 'Y').to_matrix().to_4x4()
        b.ring(DARK, 0.122, 0.090, 0.30, (0, 0, 0.11), seg=12, m=m)
        # A fat yellow mouth with two latch jaws and the slot's number as dots (local +y is uphill).
        b.ring(YELLOW, 0.142, 0.090, 0.045, (0, 0, 0.262), seg=12, m=m)
        for x in (-0.128, 0.128):
            b.box(STEEL, (0.045, 0.07, 0.075), (x, 0, 0.29), m=m)
        for k in range(i):
            b.cyl(DARK, 0.017, 0.012, ((k - (i - 1) / 2) * 0.044, -0.117, 0.288), seg=8, m=m)
        plate = Mesh()
        plate.cyl(DARK, 0.080, 0.012, (0, 0, -0.008), seg=12)
        plate.finish(f'slot_{i}', coll, m)
        # A collar and a fat pilot lamp on top: seen lit past a seated canister.
        material(f'lamp_slot_{i}', 'lamp_off')
        lamp = Mesh()
        lamp.ring(f'lamp_slot_{i}', 0.158, 0.122, 0.036, (0, 0, -0.014), seg=12)
        lamp.revolve(f'lamp_slot_{i}', [(0.044, 0.0), (0.040, 0.030), (0.020, 0.052), (0.0, 0.058)], seg=10, centre=(0, 0.166, 0.030))
        lamp.box(f'lamp_slot_{i}', (0.05, 0.05, 0.05), (0, 0.150, 0.003))
        lamp.finish(f'lamp_slot_{i}', coll, m @ Matrix.Translation((0, 0, 0.232)))


def build_column(b, coll):
    # Spindle: the heart hangs between two injectors.
    b.revolve(STEEL, [(0.30, 1.32), (0.17, 1.55), (0.14, 1.80)], seg=12)
    b.revolve(DARK, [(0.18, 1.78), (0.18, 1.86)], seg=12)
    # The upper injector stops well above the notch: nothing may fill it.
    b.revolve(STEEL, [(0.06, 3.74), (0.09, 3.96), (0.24, GLASS_Z[1])], seg=12)
    # Collar that seats the glass.
    b.ring(DARK, 0.79, 0.66, 0.11, (0, 0, GLASS_Z[0] + 0.05), seg=16)

    g = Mesh()
    g.revolve('starter_reactor_glass', [(GLASS_R, GLASS_Z[0]), (GLASS_R, GLASS_Z[1])], seg=16, centre=(0, 0, -sum(GLASS_Z) / 2))
    g.finish('core_glass', coll, Matrix.Translation((0, 0, sum(GLASS_Z) / 2)))

    core = Mesh()
    heart_body(core, 'starter_reactor_core', HEART_W, HEART_H)
    core.finish('core_glow', coll, Matrix.Translation((0, 0, HEART_Z)))

    # The damper: a fat hazard collar, the reactor's state you can read from the far end of the corridor.
    d = Mesh()
    half, ro = DAMPER_H / 2, DAMPER_R
    d.ring(YELLOW, ro, 0.72, DAMPER_H, seg=16)
    for z in (-half, half):
        d.ring(DARK, ro + 0.02, 0.72, 0.05, (0, 0, z), seg=16)
    for k in range(10):
        a = 36 * k
        verts = [pol(r, a + u, z) for r in (ro + 0.012, ro - 0.02) for u, z in ((0, -half), (17, -half), (31, half), (14, half))]
        solid(d, DARK, verts, [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    d.finish('damper', coll, Matrix.Translation((0, 0, DAMPER_Z)))

    for i, (z, r0, r1, axis, tilt) in enumerate(RINGS, start=1):
        ring = Mesh()
        ring.revolve(STEEL, [(r0, -0.045), (r1, -0.045), (r1, 0.045), (r0, 0.045)], seg=16, loop=True)
        glow = f'starter_reactor_ring_glow'
        for k in range(4):
            m = Matrix.Rotation(math.radians(90 * k + 20 * i), 4, 'Z')
            ring.box(DARK, (r1 - r0 + 0.05, 0.17, 0.15), ((r0 + r1) / 2, 0, 0), m=m)
            ring.box(glow, (0.03, 0.11, 0.09), (r1 + 0.026, 0, 0), m=m)
        # Blender X is glTF x; Blender -Y is glTF z.
        rot = Matrix.Rotation(math.radians(tilt), 4, 'X' if axis == 'x' else Vector((0, -1, 0)))
        ring.finish(f'ring_{i}', coll, Matrix.Translation((0, 0, z)) @ rot)


def build_claws(b):
    section = ((-0.15, -0.085), (0.15, -0.085), (0.12, 0.085), (-0.12, 0.085))
    for deg in CLAWS:
        m = Matrix.Rotation(math.radians(deg), 4, 'Z')
        pts = [(0.0, -r, z) for r, z in CLAW_PATH]     # local -Y is outward
        # The section's u runs along x (round the reactor) for a path in the y-z plane.
        sweep(b, DARK, pts, section, m, side=(1, 0, 0))
        b.box(DARK, (0.40, 0.24, 0.26), (0, -1.02, 0.66), m=m)
        for x in (-0.13, 0.13):
            bolt(b, CREAM, (m @ Matrix.Translation((x, -1.135, 0.66))).translation, m.to_3x3() @ Vector((0, -1, 0)), r=0.05)
        # Knuckles, and the fist that grips the crown.
        for z in (1.62, 3.32):
            b.box(CREAM, (0.34, 0.20, 0.17), (0, -1.065, z), m=m)
        b.box(CREAM, (0.34, 0.24, 0.20), (0, -0.98, 4.10), m=m)


def build_crown(b, coll):
    b.revolve(DARK, [(0.55, 4.12), (1.05, 4.18)], seg=8, phase=OCT)
    b.revolve(CREAM, [(1.10, 4.17), (1.12, 4.21), (1.12, 4.31), (1.07, 4.34)], seg=8, phase=OCT)
    b.revolve(BOILER, [(1.08, 4.32), (0.95, 4.45), (0.62, 4.57), (0.28, 4.61)], seg=8, phase=OCT)
    for k in range(8):
        for off in (-9, 9):
            deg = 45 * k + off
            bolt(b, STEEL, pol(1.12 * math.cos(OCT) / math.cos(math.radians(off)), deg, 4.26), pol(1.0, deg), r=0.035, h=0.03)

    # Vent flaps hinged high on the dome; under each a slot that glows when the core runs hot.
    (r0, z0), (r1, z1) = FLAP_HINGE, FLAP_TIP
    slope = math.atan2(z0 - z1, r1 - r0)
    length = math.hypot(r1 - r0, z0 - z1)
    vent = Mesh()
    for i, deg in enumerate(FLAPS, start=1):
        m = face(deg, r0 * math.cos(OCT) + 0.02, z0 - 0.012) @ Matrix.Rotation(slope, 4, 'X')
        vent.box('starter_reactor_vent', (0.34, length - 0.08, 0.05), (0, -length / 2, -0.01), m=m)
        flap = Mesh()
        flap.box(TEAL, (0.44, length, 0.035), (0, -length / 2, 0.04))
        flap.box(YELLOW, (0.45, 0.06, 0.055), (0, -length + 0.02, 0.042))
        flap.cyl(STEEL, 0.028, 0.48, (0, 0, 0.035), axis='X', seg=8)
        for x in (-0.11, 0.0, 0.11):
            flap.box(DARK, (0.05, length - 0.14, 0.012), (x, -length / 2, 0.061))
        flap.finish(f'vent_flap_{i}', coll, m)
    vent.finish('vent_glow', coll)

    # A strapped-on patch on the dome, front starboard.
    m = face(8, 0.84, 4.46) @ Matrix.Rotation(math.radians(68), 4, 'X')
    b.box(CREAM, (0.42, 0.04, 0.32), (0, 0, 0), m=m)
    for x in (-0.11, 0.12):
        b.box(DARK, (0.055, 0.03, 0.44), (x, -0.028, 0.0), m=m @ Matrix.Rotation(math.radians(9), 4, 'Y'))
    # One more repair, on the side the corridor sees.
    m = face(172, 0.86, 4.455) @ Matrix.Rotation(math.radians(68), 4, 'X')
    b.box(TEAL, (0.40, 0.035, 0.28), (0, 0, 0), m=m)
    for x in (-0.15, 0.15):
        for z in (-0.09, 0.09):
            b.cyl(CREAM, 0.028, 0.03, (x, -0.025, z), axis='Y', seg=6, m=m)
    # The crooked stack.
    m = Matrix.Translation(pol(0.56, -92, 4.46)) @ Matrix.Rotation(math.radians(11), 4, 'Y')
    b.cyl(DARK, 0.14, 0.30, (0, 0, 0.13), seg=10, m=m)
    b.cyl(BOILER, 0.155, 0.06, (0, 0, 0.13), seg=10, m=m)
    b.cyl(CREAM, 0.18, 0.05, (0, 0, 0.275), seg=10, m=m)

    # The beacon: a big lamp, readable from the far end of the corridor.
    b.revolve(DARK, [(0.36, 4.56), (0.33, 4.68)], seg=12)
    beacon = Mesh()
    beacon.revolve('starter_reactor_beacon', [(0.28, 0.0), (0.27, 0.14), (0.20, 0.26), (0.10, 0.32), (0.0, 0.33)], seg=12)
    beacon.finish('beacon', coll, Matrix.Translation((0, 0, 4.672)))
    for deg in (45, 135, 225, 315):
        b.box(STEEL, (0.03, 0.03, 0.37), (0, -0.31, 4.85), m=Matrix.Rotation(math.radians(deg), 4, 'Z'))
    b.ring(STEEL, 0.33, 0.27, 0.03, (0, 0, TOP - 0.015), seg=12)


REQUIRED = (['reactor_body', 'core_glow', 'core_glass', 'ring_1', 'ring_2', 'damper', 'vent_glow', 'beacon']
            + [f'vent_flap_{i + 1}' for i in range(len(FLAPS))] + ['slot_1', 'slot_2', 'lamp_slot_1', 'lamp_slot_2'])


def build():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = fresh_collection('reactor')
    b = Mesh()
    build_base(b)
    build_charm(b)
    build_bay(b, coll)
    build_column(b, coll)
    build_claws(b)
    build_crown(b, coll)
    b.finish('reactor_body', coll)
    return coll


def report(coll):
    tris = R.triangles(coll)         # prints a PROBLEM line for every inside-out or broken part
    print(f'reactor: {len(coll.objects)} objects, {tris} triangles (budget {TRIANGLE_BUDGET})')
    if tris > TRIANGLE_BUDGET:
        print(f'PROBLEM: reactor over the triangle budget ({tris} > {TRIANGLE_BUDGET})')
    for need in REQUIRED:
        if need not in coll.objects.keys():
            print(f'PROBLEM: reactor node {need} missing')
    bpy.context.view_layer.update()
    pts = [o.matrix_world @ v.co for o in coll.objects if o.type == 'MESH' for v in o.data.vertices]
    radius = max(math.hypot(p.x, p.y) for p in pts)
    lo, hi = min(p.z for p in pts), max(p.z for p in pts)
    print(f'reactor: footprint radius {radius:.3f} m, height {lo:.3f} .. {hi:.3f} m')
    if radius > H.REACTOR_R + 0.005:
        print(f'PROBLEM: reactor footprint radius {radius:.3f} > {H.REACTOR_R}')
    if lo < -0.001 or hi > TOP + 0.005:
        print(f'PROBLEM: reactor height {lo:.3f} .. {hi:.3f} outside 0 .. {TOP}')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content/ship/starter_trial'))
    a = ap.parse_args(argv)
    os.makedirs(a.out, exist_ok=True)
    coll = build()
    report(coll)
    palette.export(list(coll.objects), os.path.join(a.out, 'reactor.glb'))


if __name__ == '__main__':
    main()
