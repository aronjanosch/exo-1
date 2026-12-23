"""The crewmate (#41): a goofy figure of rigid parts that reads across the hold.

  nice blender -b -t 2 --python-exit-code 1 -P art/walker/crew_mate.py -- \
      [--out content/walker] [--renders <dir outside git> [--draft] [--sheets contact,far]]

Writes <out>/crew_mate.glb (the rig at rest) and <out>/crew_mate.json (poses, held items, cycles).

Frame: the game's figure space (Bevy / glTF): x right, y up, front -z, metres, origin between the
feet. No mount rotation. Blender here is x right, y forward, z up (export_yup turns it).
All joints rest unrotated, so a pose is per node: translation added to the rest, rotation = Rx*Ry*Rz
in degrees (glam EulerRot::XYZ), scale multiplied.
Every real failure prints a line starting with PROBLEM:.
"""
import argparse
import json
import math
import struct
import sys
from pathlib import Path

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[2]
SHIP = ROOT / 'content' / 'ship' / 'starter_trial'
PROBLEMS = []
RADIUS, HEIGHT = 0.35, 1.8          # walker_core::WalkerConfig
# view.rs FIGURE_COLOURS (sRGB)
COLOURS = [(0.95, 0.55, 0.15), (0.15, 0.75, 0.7), (0.6, 0.35, 0.85), (0.95, 0.85, 0.2)]

UPPER_ARM, FORE_ARM, PALM = 0.23, 0.21, 0.07
EYE_R = {'R': 0.118, 'L': 0.106}


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def lin(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


# Shades of the player colour (multipliers, material crew_suit) and palette colours (crew_palette).
FULL, MID, DARK, DEEP = (1.0,) * 3, (0.55,) * 3, (0.22,) * 3, (0.04,) * 3
GLOVE, BLACK, MOUTH, SOOT, EYE = lin((0.93, 0.90, 0.80)), lin((0.04, 0.04, 0.05)), lin((0.16, 0.03, 0.05)), lin((0.06, 0.055, 0.05)), lin((0.97, 0.97, 0.93))


def V(x, y, z):
    return Vector((x, y, z))


# ---------------------------------------------------------------- mesh

class Part:
    def __init__(self):
        self.bm = bmesh.new()
        self.mats = []
        self.bm.loops.layers.float_color.new('Col')

    def _paint(self, faces, colour, mat):
        if mat not in self.mats:
            self.mats.append(mat)
        col = self.bm.loops.layers.float_color['Col']      # looked up anew: from_mesh moves the layer data
        for f in faces:
            f.material_index = self.mats.index(mat)
            f.smooth = True
            for loop in f.loops:
                loop[col] = (*colour, 1.0)

    def _new(self, verts, colour, mat):
        self._paint({f for v in verts for f in v.link_faces}, colour, mat)

    def box(self, size, at, colour, bevel=0.03, mat='crew_suit', taper=1.0, segs=2):
        tmp = bmesh.new()
        bmesh.ops.create_cube(tmp, size=1.0)
        bmesh.ops.scale(tmp, vec=V(*size), verts=tmp.verts)
        for v in tmp.verts:
            if v.co.z > 0:
                v.co.x *= taper
                v.co.y *= taper
        bmesh.ops.bevel(tmp, geom=list(tmp.edges), offset=bevel, segments=segs, profile=0.5, affect='EDGES', clamp_overlap=True)
        old = set(self.bm.verts)
        me = bpy.data.meshes.new('tmp')
        tmp.to_mesh(me)
        tmp.free()
        self.bm.from_mesh(me)
        bpy.data.meshes.remove(me)
        verts = [v for v in self.bm.verts if v not in old]
        bmesh.ops.translate(self.bm, vec=V(*at), verts=verts)
        self._new(verts, colour, mat)

    def ball(self, r, at, colour, mat='crew_suit', scale=(1, 1, 1), u=14, v=9):
        res = bmesh.ops.create_uvsphere(self.bm, u_segments=u, v_segments=v, radius=r)
        bmesh.ops.transform(self.bm, matrix=Matrix.Translation(V(*at)) @ Matrix.Diagonal((*scale, 1)), verts=res['verts'])
        self._new(res['verts'], colour, mat)

    def rod(self, a, b, r0, r1, colour, mat='crew_suit', segs=10, caps=True):
        a, b = V(*a), V(*b)
        d = b - a
        res = bmesh.ops.create_cone(self.bm, cap_ends=True, segments=segs, radius1=r0, radius2=r1, depth=d.length)
        bmesh.ops.transform(self.bm, matrix=Matrix.Translation((a + b) / 2) @ d.to_track_quat('Z', 'Y').to_matrix().to_4x4(), verts=res['verts'])
        self._new(res['verts'], colour, mat)
        if caps:
            self.ball(r0, a, colour, mat, u=10, v=6)
            self.ball(r1, b, colour, mat, u=10, v=6)

    def grid(self, rows, colour, mat):
        """Faces over a lattice of points; None leaves a hole."""
        vs = [[None if p is None else self.bm.verts.new(p) for p in row] for row in rows]
        faces = []
        for a, b in zip(vs, vs[1:]):
            for i in range(len(a) - 1):
                q = (a[i], a[i + 1], b[i + 1], b[i])
                if all(q):
                    faces.append(self.bm.faces.new(q))
        self._paint(faces, colour, mat)


def material(name, colour_from_mesh=True):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes['Principled BSDF']
    p.inputs['Roughness'].default_value = 0.75
    a = m.node_tree.nodes.new('ShaderNodeVertexColor')
    a.layer_name = 'Col'
    m.node_tree.links.new(a.outputs['Color'], p.inputs['Base Color'])
    if name == 'crew_eye':          # a faint own light: the eyes are what one finds in smoke and dark
        p.inputs['Emission Color'].default_value = (*EYE, 1)
        p.inputs['Emission Strength'].default_value = 0.25
    return m


# ---------------------------------------------------------------- the rig

def node(name, at, parent, part=None):
    data = None
    if part:
        data = bpy.data.meshes.new(name)
        part.bm.normal_update()
        part.bm.to_mesh(data)
        part.bm.free()
        for m in part.mats:
            data.materials.append(bpy.data.materials[m])
        data.color_attributes.active_color = data.color_attributes['Col']
    o = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(o)
    o.parent = parent
    o.location = at
    return o


HEAD = (0.50, 0.38, 0.42)
HEAD_BEVEL = 0.10


def head_front(x, z, off):
    """Depth of the head's rounded front at (x, z), pushed out by `off`; None past its edge."""
    a, b, c, r = HEAD[0] / 2, HEAD[1] / 2, HEAD[2] / 2, HEAD_BEVEL
    dx, dz = max(0.0, abs(x) - (a - r)), max(0.0, abs(z - c) - (c - r))
    s = r * r - dx * dx - dz * dz
    return None if s < 0 else V(x, b - r + math.sqrt(s) + off, z)


EYES = {'R': V(0.118, 0.155, 0.25), 'L': V(-0.112, 0.155, 0.262)}


def build():
    for n in ('crew_suit', 'crew_palette', 'crew_eye'):
        material(n)
    rig = {}

    def add(name, at, parent, part=None):
        rig[name] = node(name, V(*at), rig.get(parent), part)

    add('CrewRoot', (0, 0, 0), None)
    p = Part()
    p.box((0.34, 0.25, 0.17), (0, 0, 0.0), DARK, 0.06)
    add('Pelvis', (0, 0, 0.56), 'CrewRoot', p)
    p = Part()
    p.box((0.40, 0.30, 0.44), (0, 0, 0.22), FULL, 0.09, taper=0.86)
    p.box((0.412, 0.312, 0.07), (0, 0, 0.075), DARK, 0.02, segs=1)
    p.box((0.09, 0.03, 0.06), (0, 0.155, 0.075), FULL, 0.008, segs=1)
    p.box((0.28, 0.12, 0.26), (0, -0.18, 0.23), MID, 0.035)                 # back pack
    add('Torso', (0, 0, 0.06), 'Pelvis', p)

    p = Part()
    p.box(HEAD, (0, 0, HEAD[2] / 2), FULL, HEAD_BEVEL, segs=3)
    add('Head', (0, 0, 0.44), 'Torso', p)
    for s, at in EYES.items():
        r = EYE_R[s]
        p = Part()
        p.ball(r, (0, 0, 0), EYE, 'crew_eye', u=16, v=10)
        add(f'Eye{s}', at, 'Head', p)
        p = Part()
        p.ball(0.043, (0, r - 0.004, 0), BLACK, 'crew_palette', scale=(1, 0.3, 1), u=12, v=8)
        add(f'Pupil{s}', (0, 0, 0), f'Eye{s}', p)
        # Lid: a half ball over the eye, tipped 35 deg back. Turning it down (rx -) covers the eye;
        # the dark seam over its pole is the closed eye's line.
        p = Part()
        tip = Matrix.Rotation(math.radians(35), 3, 'X')

        def on_lid(az, el, k):
            return tip @ V(math.cos(el) * math.cos(az), math.cos(el) * math.sin(az), math.sin(el)) * (r * k)

        p.grid([[on_lid(math.tau * i / 18, math.pi / 2 * j / 5, 1.09) for i in range(19)] for j in range(6)], (0.8,) * 3, 'crew_suit')
        p.grid([[tip @ V(math.sin(t), y, math.cos(t)) * (r * 1.12) for t in [math.radians(a) for a in range(-75, 76, 15)]] for y in (0.085, -0.085)], DEEP, 'crew_suit')
        add(f'Lid{s}', (0, 0, 0), f'Eye{s}', p)
    p = Part()
    p.ball(0.08, (0, 0, 0), MOUTH, 'crew_palette', scale=(1.0, 0.16, 0.2), u=12, v=8)
    add('Mouth', (0.01, 0.192, 0.08), 'Head', p)

    parent, z = 'Head', (0.03, -0.02, 0.42)
    for i, length in enumerate((0.09, 0.09, 0.08), 1):
        p = Part()
        p.rod((0, 0, 0), (0, 0, length), 0.024, 0.022, MID, segs=8)
        if i == 3:
            p.ball(0.06, (0, 0, length), FULL, u=12, v=8)
        add(f'Antenna{i}', z, parent, p)
        parent, z = f'Antenna{i}', (0, 0, length)

    # The bump that comes up when one is hurt, with a plaster cross. Hidden until then.
    p = Part()
    p.ball(0.095, (0, 0, 0.03), FULL, scale=(1, 1, 1.15))
    for dims in ((0.11, 0.03, 0.035), (0.035, 0.03, 0.11)):
        p.box(dims, (0, 0.092, 0.055), GLOVE, 0.006, mat='crew_palette', segs=1)
    add('Lump', (-0.13, 0.0, 0.42), 'Head', p)

    # Soot on the face after a fire: the whole front, with clean rings round the eyes. Hidden until then.
    p = Part()
    rows = []
    for j in range(29):
        zz = 0.012 + j / 28 * 0.396
        row = []
        for i in range(37):
            x = -0.232 + i / 36 * 0.464
            clean = any((x - e.x) ** 2 + (zz - e.z) ** 2 < (EYE_R[s] + 0.012) ** 2 for s, e in EYES.items())
            row.append(None if clean else head_front(x, zz, 0.004))
        rows.append(row)
    p.grid(rows, SOOT, 'crew_palette')
    add('Soot', (0, 0, 0), 'Head', p)

    for s, k in (('R', 1), ('L', -1)):
        p = Part()
        p.rod((0, 0, 0), (0, 0, -UPPER_ARM), 0.062, 0.052, MID)
        add(f'ArmUpper{s}', (0.245 * k, 0, 0.35), 'Torso', p)
        p = Part()
        p.rod((0, 0, 0), (0, 0, -FORE_ARM + 0.03), 0.052, 0.05, MID)
        p.rod((0, 0, -FORE_ARM + 0.05), (0, 0, -FORE_ARM), 0.064, 0.064, FULL, caps=False)
        add(f'ArmLower{s}', (0, 0, -UPPER_ARM), f'ArmUpper{s}', p)
        p = Part()
        p.ball(0.072, (0, 0.005, -PALM), GLOVE, 'crew_palette', scale=(0.82, 1.0, 1.1))
        p.rod((-0.035 * k, 0.035, -0.04), (-0.06 * k, 0.075, -0.075), 0.024, 0.022, GLOVE, 'crew_palette', segs=8)
        add(f'Hand{s}', (0, 0, -FORE_ARM), f'ArmLower{s}', p)
        add(f'SocketHand{s}', (0, 0.01, -PALM), f'Hand{s}')
    for s, k in (('R', 1), ('L', -1)):
        p = Part()
        p.rod((0, 0, 0), (0, 0, -0.25), 0.082, 0.07, MID)
        add(f'LegUpper{s}', (0.105 * k, 0, -0.02), 'Pelvis', p)
        p = Part()
        p.rod((0, 0, 0), (0, 0, -0.19), 0.07, 0.068, MID)
        p.box((0.165, 0.27, 0.12), (0.005 * k, 0.04, -0.23), DARK, 0.045)
        add(f'LegLower{s}', (0, 0, -0.25), f'LegUpper{s}', p)
    add('SocketCase', (0, 0.43, 0.20), 'Torso')
    return rig


# ---------------------------------------------------------------- poses (figure space: x right, y up, z back)

def rot(e):
    x, y, z = (math.radians(a) for a in e)
    return Matrix.Rotation(x, 3, 'X') @ Matrix.Rotation(y, 3, 'Y') @ Matrix.Rotation(z, 3, 'Z')


def euler(m):
    return [math.degrees(a) for a in m.to_euler('ZYX')]        # inverse of rot()


C = Matrix(((1, 0, 0), (0, 0, 1), (0, -1, 0)))                  # Blender -> figure


def g2b(v):
    return C.transposed() @ Vector(v)


class Pose:
    def __init__(self, rig, spec):
        self.rig, self.spec = rig, spec
        self.r = {n: list(v) for n, v in spec.get('r', {}).items()}
        self.t = {n: Vector(v) for n, v in spec.get('t', {}).items()}
        self.s = {n: list(v) for n, v in spec.get('s', {}).items()}
        for side, (target, pole) in spec.get('reach', {}).items():
            self.reach(side, Vector(target), Vector(pole))

    def world(self, name):
        """(rotation, position) of a node in figure space."""
        o = self.rig[name]
        if o.parent is None:
            return rot(self.r.get(name, (0, 0, 0))), self.t.get(name, Vector()).copy()
        pr, pp = self.world(o.parent.name)
        local = C @ o.location + self.t.get(name, Vector())
        return pr @ rot(self.r.get(name, (0, 0, 0))), pp + pr @ local

    def reach(self, side, target, pole):
        """Two-bone IK: the palm of `side` onto a figure-space point, the elbow toward `pole`."""
        tr, _ = self.world('Torso')
        _, sh = self.world(f'ArmUpper{side}')
        a, b = UPPER_ARM, FORE_ARM + PALM
        d = target - sh
        dist = max(abs(a - b) + 0.01, min(a + b - 0.002, d.length))
        if d.length > a + b + 0.04:
            print(f'  note: hand {side} is {d.length - a - b:.3f} m short of {tuple(round(v, 2) for v in target)}')
        d.normalize()
        bend = (pole - d * pole.dot(d)).normalized()
        cos = (a * a + dist * dist - b * b) / (2 * a * dist)
        elbow = sh + (d * cos + bend * math.sqrt(max(0, 1 - cos * cos))) * a
        down = Vector((0, -1, 0))
        up_w = (tr @ down).rotation_difference(elbow - sh).to_matrix() @ tr
        self.r[f'ArmUpper{side}'] = euler(tr.inverted() @ up_w)
        low_w = (up_w @ down).rotation_difference(sh + d * dist - elbow).to_matrix() @ up_w
        self.r[f'ArmLower{side}'] = euler(up_w.inverted() @ low_w)

    def apply(self, objs):
        for name, o in objs.items():
            rest = self.rig[name].location
            o.location = rest + g2b(self.t.get(name, (0, 0, 0)))
            o.rotation_mode = 'QUATERNION'
            o.rotation_quaternion = (C.transposed() @ rot(self.r.get(name, (0, 0, 0))) @ C).to_quaternion()
            sx, sy, sz = self.s.get(name, (1, 1, 1))
            o.scale = (sx, sz, sy)


def face(lid=0.0, tilt=0.0, wide=1.0, lid_l=None, look=(0, 0), split=0.0, mouth=(1, 1)):
    """Eyes and mouth. lid: 0 open, -35 half, -60 squint, -125 shut. tilt: + angry, - worried.
    look: pupils (pitch, yaw) deg; split: pupils apart; mouth: (width, open)."""
    r = {'LidR': (lid, 0, tilt), 'LidL': (lid if lid_l is None else lid_l, 0, -tilt),
         'PupilR': (look[0] + split * 0.6, look[1] - split, 0), 'PupilL': (look[0] - split * 0.6, look[1] + split, 0)}
    s = {'EyeR': (wide,) * 3, 'EyeL': (wide,) * 3, 'Mouth': (mouth[0], mouth[1], 1)}
    return r, s


def antenna(a, b, c, side=0.0):
    return {'Antenna1': (a, 0, side), 'Antenna2': (b, 0, side), 'Antenna3': (c, 0, side)}


def arms(ur, lr, ul, ll, out=5.0):
    return {'ArmUpperR': (ur, 0, out), 'ArmLowerR': (lr, 0, 0), 'ArmUpperL': (ul, 0, -out), 'ArmLowerL': (ll, 0, 0)}


def legs(ur, lr, ul, ll):
    return {'LegUpperR': (ur, 0, 0), 'LegLowerR': (lr, 0, 0), 'LegUpperL': (ul, 0, 0), 'LegLowerL': (ll, 0, 0)}


def spec(*rs, f=None, reach=None, t=None, show=(), level=None, lift=0.0):
    r, s = {}, {}
    fr, fs = f or face()
    for d in (*rs, fr):
        r.update(d)
    s.update(fs)
    return {'r': r, 's': s, 'reach': reach or {}, 't': t or {}, 'show': list(show), 'level': level or {}, 'lift': lift}


RELAX = arms(3, 12, 3, 12, 4)
OUT_R, OUT_L, DOWN = (1, -0.3, 0.4), (-1, -0.3, 0.4), (0, -1, 0.5)

POSES = {
    'stand': spec(RELAX, antenna(3, -6, 4)),
    'walk_contact_r': spec(arms(-28, 15, 32, 30, 7), legs(32, -6, -28, -22), antenna(8, 12, 14), {'Torso': (-5, 8, 0), 'Head': (3, -6, 0)}),
    'walk_pass_r': spec(arms(-5, 12, 8, 18, 7), legs(2, -2, 14, -62), antenna(2, -4, -12), {'Torso': (-4, 0, 0)}, lift=0.015),
    'run_contact_r': spec(arms(-50, 85, 72, 80, 12), legs(58, -28, -38, -80), antenna(42, 30, 26), {'Torso': (-20, 12, 0), 'Head': (12, -8, 0)},
                          f=face(wide=1.12, lid=4, look=(-4, 0), mouth=(0.8, 4.5))),
    'run_flight_r': spec(arms(-20, 90, 40, 90, 14), legs(48, -100, -8, -96), antenna(55, 35, 30), {'Torso': (-18, 4, 0), 'Head': (10, -3, 0)},
                         f=face(wide=1.12, mouth=(0.8, 4.5)), lift=0.09),
    'carry_wrench': spec(arms(0, 0, 5, 15), antenna(0, -8, 2), reach={'R': ((0.34, 0.90, -0.40), OUT_R)},
                         level={'SocketHandR': (65, 0, -18)}),
    'carry_extinguisher': spec(arms(0, 0, -6, 20, 9), antenna(-4, -10, -6), {'Torso': (2, 0, -5), 'Head': (0, 0, 4)},
                               reach={'R': ((0.37, 0.83, -0.33), OUT_R)}, level={'SocketHandR': (0, 25, 0)}),
    'carry_mug': spec(arms(0, 0, 8, 20), antenna(6, -18, 10, 6), {'Head': (0, 8, -5)}, reach={'R': ((0.28, 1.00, -0.40), OUT_R)},
                      level={'SocketHandR': (0, 0, 0)}, f=face(lid=-38, look=(-6, 8), mouth=(1.1, 1.8))),
    'carry_case': spec(antenna(-6, -10, -8), {'Torso': (5, 0, 0), 'Head': (-4, 0, 0)},
                       reach={'R': ((0.29, 0.80, -0.44), OUT_R), 'L': ((-0.29, 0.80, -0.44), OUT_L)}, f=face(look=(-10, 0))),
    'carry_case_big': spec(antenna(20, 25, 25), legs(-4, -6, 6, -10), {'Torso': (10, 0, 0), 'Head': (6, 0, 0)},
                           reach={'R': ((0.55, 0.74, -0.34), (1, 0.2, 0.3)), 'L': ((-0.55, 0.74, -0.34), (-1, 0.2, 0.3))},
                           t={'SocketCase': (0, -0.10, -0.28)}, f=face(wide=1.15, look=(-14, 0), mouth=(0.5, 2.5))),
    'spray': spec(legs(34, -44, -22, -16), antenna(-22, -26, -30), {'Torso': (-12, -14, 0), 'Head': (2, 12, 0)},
                  reach={'R': ((0.24, 0.86, -0.32), OUT_R), 'L': ((-0.02, 0.74, -0.50), OUT_L)},
                  level={'SocketHandR': (-62, 0, 0)}, f=face(lid=-42, tilt=20, mouth=(0.6, 2.0))),
    'repair': spec(legs(92, -92, 8, -100), antenna(-30, -34, -30), {'Torso': (-24, 0, 0), 'Head': (-4, -8, 10)},
                   reach={'R': ((0.14, 0.52, -0.50), OUT_R), 'L': ((-0.22, 0.62, -0.42), OUT_L)},
                   level={'SocketHandR': (-35, 25, 0)}, f=face(lid=-8, lid_l=-62, look=(-16, 6), mouth=(0.5, 1.6))),
    'thump_up': spec(legs(14, -18, -10, -8), antenna(-12, 22, 30), {'Torso': (10, -10, 0), 'Head': (-6, 8, -6)},
                     reach={'R': ((0.52, 1.40, -0.02), (1, -0.4, 0)), 'L': ((-0.36, 0.66, -0.12), OUT_L)},
                     f=face(tilt=27, lid=-28, mouth=(1.0, 6.0))),
    'thump_down': spec(legs(28, -40, -14, -14), antenna(-38, -36, -30), {'Torso': (-26, 10, 0), 'Head': (12, -6, 0)},
                       reach={'R': ((0.20, 0.70, -0.52), OUT_R), 'L': ((-0.42, 0.95, 0.10), (-1, 0, 1))},
                       f=face(tilt=27, lid=-28, mouth=(1.0, 4.0))),
    'press_button': spec(legs(10, -8, -12, -4), antenna(-26, -14, -6), {'Torso': (-9, 8, 0), 'Head': (0, -4, -10)},
                         reach={'R': ((0.20, 1.02, -0.56), OUT_R), 'L': ((-0.34, 0.62, 0.10), (-1, 0, 1))},
                         f=face(lid=-18, lid_l=8, look=(-6, -10))),
    'hurt': spec(legs(18, -34, 4, -6), antenna(-52, -58, -55, 8), {'Torso': (-17, 0, -7), 'Head': (-8, 0, 15), 'LegUpperR': (18, 0, -8)},
                 reach={'R': ((0.33, 1.27, -0.14), (1, -0.6, 0)), 'L': ((-0.02, 0.70, -0.27), OUT_L)},
                 f=face(lid=-112, lid_l=-45, tilt=-24, look=(-12, 0), mouth=(0.6, 3.0)), show=('Lump',)),
    'knocked_over': spec(arms(25, 30, -10, 20, 78), legs(48, -30, 16, -12), antenna(-30, -55, -50, 14),
                         {'Pelvis': (82, 0, 0), 'Head': (-20, 14, 8)}, f=face(wide=1.12, lid=4, lid_l=-55, split=26, mouth=(0.6, 5.0)),
                         show=('Lump',)),
    'soot': spec(arms(8, 20, 8, 20, 16), antenna(14, -28, 40, 10), f=face(wide=1.1, mouth=(0.5, 2.0)), show=('Soot',)),
}

FACES = {'open': face(), 'squint': face(lid=-60), 'wide': face(wide=1.18, lid=6), 'shut': face(lid=-125),
         'angry': face(lid=-28, tilt=27), 'worried': face(lid=-30, tilt=-24), 'dazed': face(split=26, lid_l=-55)}


def mirrored(sp):
    """The other foot forward: sides swapped, sideways angles flipped."""
    def swap(n):
        return n[:-1] + {'R': 'L', 'L': 'R'}[n[-1]] if n.startswith(('Arm', 'Leg', 'Hand')) else n

    out = dict(sp)
    out['r'] = {swap(n): (v[0], -v[1], -v[2]) for n, v in sp['r'].items() if not n.startswith(('Lid', 'Pupil'))}
    out['r'].update({n: v for n, v in sp['r'].items() if n.startswith(('Lid', 'Pupil'))})
    return out


for _n in ('walk_contact_r', 'walk_pass_r', 'run_contact_r', 'run_flight_r'):
    POSES[_n[:-1] + 'l'] = mirrored(POSES[_n])

CYCLES = {
    'walk': {'stride_m': 1.3, 'keys': ['walk_contact_r', 'walk_pass_r', 'walk_contact_l', 'walk_pass_l']},
    'run': {'stride_m': 2.6, 'keys': ['run_contact_r', 'run_flight_r', 'run_contact_l', 'run_flight_l']},
    'thump': {'seconds': 0.45, 'keys': ['thump_up', 'thump_down']},
}

# Item models in SocketHandR: the grip in the model's own glTF frame, and the turn inside the socket.
ITEMS = {
    'wrench': {'grip': (0, 0.02, 0.10), 'turn': (0, 0, 0)},
    'extinguisher': {'grip': (0, 0.508, 0.03), 'turn': (0, 0, 0)},
    'mug': {'grip': (0, 0.10, -0.145), 'turn': (0, 180, 0)},
}
CARRY = {'carry_wrench': 'wrench', 'carry_extinguisher': 'extinguisher', 'carry_mug': 'mug', 'spray': 'extinguisher',
         'repair': 'wrench'}


def item_offset(name):
    it = ITEMS[name]
    return -(rot(it['turn']) @ Vector(it['grip'])), rot(it['turn'])


# ---------------------------------------------------------------- solve: ground it, level the held item

def meshes_of(pose):
    hidden = {'Lump', 'Soot'} - set(pose.spec['show'])
    return [n for n, o in pose.rig.items() if o.data and n not in hidden]


def points(pose, names):
    pts = []
    for n in names:
        r, p = pose.world(n)
        sx, sy, sz = pose.s.get(n, (1, 1, 1))
        for v in pose.rig[n].data.vertices:
            g = C @ v.co
            pts.append(p + r @ Vector((g.x * sx, g.y * sy, g.z * sz)))
    return pts


def solve(rig, sp):
    pose = Pose(rig, sp)
    low = min(p.y for p in points(pose, meshes_of(pose)))
    pose.t['Pelvis'] = pose.t.get('Pelvis', Vector()) + Vector((0, sp['lift'] - low, 0))
    for sock, want in sp['level'].items():
        r, _ = pose.world(rig[sock].parent.name)
        pose.r[sock] = euler(r.inverted() @ rot(want))
    return pose


def entry(pose):
    out = {}
    for n in sorted(set(pose.r) | set(pose.t) | set(pose.s)):
        e = {}
        if n in pose.r and any(abs(a) > 0.05 for a in pose.r[n]):
            e['rotation'] = [round(a, 1) for a in pose.r[n]]
        if n in pose.t and pose.t[n].length > 0.0005:
            e['translation'] = [round(a, 3) for a in pose.t[n]]
        if n in pose.s and any(abs(a - 1) > 0.005 for a in pose.s[n]):
            e['scale'] = [round(a, 2) for a in pose.s[n]]
        if e:
            out[n] = e
    return out


def extent(pose):
    pts = points(pose, meshes_of(pose))
    return max(math.hypot(p.x, p.z) for p in pts), max(p.y for p in pts), min(p.y for p in pts)


def report(rig, solved):
    print('pose                  radius  height  (collision 0.35 x 1.80)')
    for name, pose in solved.items():
        r, top, low = extent(pose)
        print(f'  {name:20s} {r:.3f}  {top:.3f}{"   leaves it" if r > RADIUS + 0.002 or top > HEIGHT + 0.002 else ""}')
        if name == 'stand' and (r > RADIUS + 0.002 or top > HEIGHT + 0.002 or abs(low) > 0.003):
            problem(f'the standing figure leaves the collision size: radius {r:.3f}, height {top:.3f}, sole {low:.3f}')
    tris = draws = extra = 0
    for n, o in rig.items():
        if o.data:
            t = sum(len(p.vertices) - 2 for p in o.data.polygons)
            if n in ('Lump', 'Soot'):
                extra += len(o.data.materials)
                print(f'  hidden node {n}: {t} triangles, {len(o.data.materials)} draws')
            else:
                tris, draws = tris + t, draws + len(o.data.materials)
    print(f'crew_mate: {tris} triangles and {draws} draws per figure (+{extra} with soot and lump); four players {4 * tris} / {4 * draws}')
    if tris > 7000:
        problem(f'{tris} triangles per figure')


# ---------------------------------------------------------------- export

def export(rig, out):
    bpy.ops.object.select_all(action='DESELECT')
    for o in rig.values():
        o.select_set(True)
    path = out / 'crew_mate.glb'
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False,
                              export_vertex_color='MATERIAL')
    # The file alone shows player 1: the game sets crew_suit's base colour per player.
    blob = path.read_bytes()
    n = struct.unpack_from('<I', blob, 12)[0]
    doc = json.loads(blob[20:20 + n])
    for m in doc['materials']:
        if m['name'] == 'crew_suit':
            m['pbrMetallicRoughness']['baseColorFactor'] = [round(v, 4) for v in lin(COLOURS[0])] + [1.0]
    js = json.dumps(doc, separators=(',', ':')).encode()
    js += b' ' * (-len(js) % 4)
    rest = blob[20 + n:]
    path.write_bytes(struct.pack('<4sII', b'glTF', 2, 20 + len(js) + len(rest)) + struct.pack('<I4s', len(js), b'JSON') + js + rest)
    print('wrote', path, path.stat().st_size, 'bytes')


def write_data(solved, out):
    items = {}
    for n in ITEMS:
        t, r = item_offset(n)
        items[n] = {'socket': 'SocketHandR', 'translation': [round(v, 3) for v in t], 'rotation': [round(v, 1) for v in euler(r)]}
    faces = {}
    for n, (r, s) in FACES.items():
        e = {k: {'rotation': [round(a, 1) for a in v]} for k, v in r.items()}
        for k, v in s.items():
            e.setdefault(k, {})['scale'] = [round(a, 2) for a in v]
        faces[n] = e
    data = {
        'version': 1,
        'model': 'walker/crew_mate.glb',
        'units': 'per node offsets from the rest pose, figure space (x right, y up, front -z): translation m (added), rotation deg (rest * EulerRot::XYZ), scale (multiplies). A node a pose does not name is at rest.',
        'hidden_at_rest': ['Lump', 'Soot'],
        'player_material': 'crew_suit',
        'blink': {'every_s': [2.0, 5.0], 'shut_s': 0.12, 'face': 'shut'},
        'cycles': CYCLES,
        'items': items,
        'poses': {n: {'show': p.spec['show'], 'item': CARRY.get(n), 'nodes': entry(p)} for n, p in solved.items()},
        'faces': faces,
    }
    text = json.dumps(data, indent=1)
    # Vectors on one line each.
    import re
    text = re.sub(r'\[\s+([-0-9.]+),\s+([-0-9.]+)(?:,\s+([-0-9.]+))?\s+\]', lambda m: '[' + ', '.join(g for g in m.groups() if g) + ']', text)
    (out / 'crew_mate.json').write_text(text + '\n')


# ---------------------------------------------------------------- review sheets (never exported)

def flat(name, colour, emit=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    p = m.node_tree.nodes['Principled BSDF']
    p.inputs['Base Color'].default_value = (*lin(colour), 1)
    p.inputs['Roughness'].default_value = 0.8
    if emit:
        p.inputs['Emission Color'].default_value = (*lin(colour), 1)
        p.inputs['Emission Strength'].default_value = emit
    return m


def tinted(i):
    m = material(f'suit_{i}')
    nt = m.node_tree
    mix = nt.nodes.new('ShaderNodeMix')
    mix.data_type, mix.blend_type = 'RGBA', 'MULTIPLY'
    mix.inputs['Factor'].default_value = 1.0
    attr = next(n for n in nt.nodes if n.type == 'VERTEX_COLOR')
    nt.links.new(attr.outputs['Color'], mix.inputs[6])
    mix.inputs[7].default_value = (*lin(COLOURS[i]), 1)
    nt.links.new(mix.outputs[2], nt.nodes['Principled BSDF'].inputs['Base Color'])
    return m


def link(o):
    bpy.context.scene.collection.objects.link(o)
    return o


def import_glb(path, hide=()):
    """The roots and all objects of a model, taken out of the scene to be copied per cell."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    bpy.context.view_layer.update()
    new = [o for o in bpy.data.objects if o not in before]
    keep = [(o.data, o.matrix_world.copy()) for o in new if o.type == 'MESH' and not o.name.startswith(hide)]
    for o in new:
        bpy.data.objects.remove(o)
    return keep


def place(model, matrix):
    for data, m in model:
        o = link(bpy.data.objects.new('prop', data))
        o.matrix_world = matrix @ m


class Stage:
    def __init__(self, rig):
        self.rig = rig
        self.suits = [tinted(i) for i in range(4)]
        self.items = {n: import_glb(SHIP / f'{n}.glb') for n in ITEMS}
        self.jb = import_glb(SHIP / 'junction_box_1.glb', hide=('scorch', 'dent', 'damage', 'heat', 'spark'))
        for o in rig.values():
            bpy.context.scene.collection.objects.unlink(o)
        self.case = flat('case', (0.55, 0.50, 0.42))
        self.band = flat('band', (0.20, 0.22, 0.24))
        self.puff = flat('puff', (0.90, 0.92, 0.95), 0.35)
        self.ink = flat('ink', (0.05, 0.05, 0.06))

    def cube(self, size, matrix, mat):
        bm = bmesh.new()
        bmesh.ops.create_cube(bm, size=1.0)
        bmesh.ops.scale(bm, vec=V(*size), verts=bm.verts)
        me = bpy.data.meshes.new('cube')
        bm.to_mesh(me)
        bm.free()
        me.materials.append(mat)
        o = link(bpy.data.objects.new('cube', me))
        o.matrix_world = matrix
        return o

    def figure(self, pose, at, yaw, colour, case=None):
        base = Matrix.Translation(at) @ Matrix.Rotation(math.radians(yaw), 4, 'Z')
        objs = {}
        shown = set(meshes_of(pose))
        for n, o in self.rig.items():
            c = o.copy()
            objs[n] = link(c)
            if o.data and n not in shown:
                c.hide_render = True
        for n, c in objs.items():
            p = self.rig[n].parent
            c.parent = objs[p.name] if p else None
        pose.apply(objs)
        root = objs['CrewRoot']
        root.location = base.translation
        root.rotation_quaternion = base.to_quaternion() @ root.rotation_quaternion
        for n, c in objs.items():
            for slot in c.material_slots:
                if slot.material and slot.material.name == 'crew_suit':
                    slot.link = 'OBJECT'
                    slot.material = self.suits[colour]

        def world(n):
            r, p = pose.world(n)
            m = (C.transposed() @ r @ C).to_4x4()
            m.translation = g2b(p)
            return base @ m

        name = pose.name
        if name in CARRY:
            t, r = item_offset(CARRY[name])
            m = (C.transposed() @ r @ C).to_4x4()
            m.translation = g2b(t)
            held = world('SocketHandR') @ m
            place(self.items[CARRY[name]], held)
            if name == 'spray':
                nozzle = held @ g2b((0, 0.44, -0.10))
                ahead = (base.to_3x3() @ g2b((0, -0.25, -1))).normalized()
                for i in range(9):
                    d = 0.12 + i * 0.09
                    side = Vector((math.sin(i * 2.4), math.cos(i * 1.7), math.sin(i * 3.1))) * 0.05 * (1 + i * 0.3)
                    self.blob(nozzle + ahead * d + side, 0.03 + i * 0.012)
        if case:
            m = world('SocketCase')
            self.cube((case,) * 3, m, self.case)
            self.cube((case + 0.012, case + 0.012, case * 0.18), m, self.band)

    def blob(self, at, r):
        bm = bmesh.new()
        bmesh.ops.create_icosphere(bm, subdivisions=1, radius=r)
        me = bpy.data.meshes.new('puff')
        bm.to_mesh(me)
        bm.free()
        me.materials.append(self.puff)
        link(bpy.data.objects.new('puff', me)).location = at

    def label(self, text, at, size):
        cu = bpy.data.curves.new('label', 'FONT')
        cu.body, cu.size, cu.align_x = text, size, 'CENTER'
        cu.materials.append(self.ink)
        o = link(bpy.data.objects.new('label', cu))
        o.location = at
        o.rotation_euler = (math.radians(90), 0, math.radians(180))


def scene_setup(samples, backdrop):
    sc = bpy.context.scene
    sc.render.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = samples
    sc.cycles.use_denoising = False
    sc.cycles.max_bounces = 3
    sc.view_settings.view_transform = 'Standard'
    sc.render.film_transparent = True
    w = bpy.data.worlds.new('w')
    w.use_nodes = True
    w.node_tree.nodes['Background'].inputs[0].default_value = (0.75, 0.78, 0.85, 1)
    w.node_tree.nodes['Background'].inputs[1].default_value = 0.7
    sc.world = w
    sun = link(bpy.data.objects.new('sun', bpy.data.lights.new('sun', 'SUN')))
    sun.data.energy = 2.2
    sun.rotation_euler = (math.radians(-52), math.radians(20), 0)     # from the camera side, up left
    return sc


def shoot(cells, stage, path, ppm, cell_w, cell_h, cols, label_size):
    """Cells [(label, pose, yaw, colour, extra)] on a grid facing an ortho camera at +y."""
    made = set(bpy.data.objects)
    rows = math.ceil(len(cells) / cols)
    for i, (text, pose, yaw, colour, extra) in enumerate(cells):
        col, row = i % cols, i // cols
        # Camera looks toward -y, so screen right is -x.
        at = Vector((((cols - 1) / 2 - col) * cell_w, 0, (rows - 1 - row) * cell_h))
        stage.figure(pose, at, yaw, colour, case=extra.get('case'))
        if extra.get('jb'):
            place(stage.jb, Matrix.Translation(at + Vector((-0.75, 0, 0))) @ Matrix.Rotation(math.pi, 4, 'Z'))
        stage.label(text, at + Vector((0, 0.3, -label_size * 1.7)), label_size)
        stage.cube((cell_w - 0.1, 0.9, 0.02), Matrix.Translation(at + Vector((0, -0.1, -0.011))), stage.band)
    sc = bpy.context.scene
    total_w, total_h = cols * cell_w, rows * cell_h
    cam = link(bpy.data.objects.new('cam', bpy.data.cameras.new('cam')))
    cam.data.type = 'ORTHO'
    cam.data.ortho_scale = max(total_w, total_h)
    pitch = math.radians(4)                                  # eye 1.65 m, 10 m away
    centre = Vector((0, 0, total_h / 2 - label_size * 2.6))
    cam.location = centre + Vector((0, math.cos(pitch), math.sin(pitch))) * 40
    cam.rotation_euler = (centre - cam.location).to_track_quat('-Z', 'Y').to_euler()
    sc.camera = cam
    sc.render.resolution_x, sc.render.resolution_y = round(total_w * ppm), round(total_h * ppm)
    sc.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    for o in set(bpy.data.objects) - made:
        bpy.data.objects.remove(o)


def pixels(path):
    img = bpy.data.images.load(str(path))
    w, h = img.size
    a = np.array(img.pixels[:], dtype=np.float32).reshape(h, w, 4)
    bpy.data.images.remove(img)
    return a


def save(a, path):
    h, w = a.shape[:2]
    img = bpy.data.images.new('out', w, h, alpha=True)
    img.pixels = a.ravel()
    img.filepath_raw, img.file_format = str(path), 'PNG'
    img.save()
    bpy.data.images.remove(img)


def over(a, bg, haze=0.0):
    """Lay a transparent render over a flat wall, then fade both toward smoke (sRGB, a stand-in)."""
    alpha = a[..., 3:]
    rgb = a[..., :3] * alpha + np.array(bg, np.float32) * (1 - alpha)
    rgb = rgb * (1 - haze) + np.array((0.47, 0.45, 0.43), np.float32) * haze
    return np.concatenate([rgb, np.ones_like(alpha)], axis=2).astype(np.float32)


def renders(rig, solved, rdir, draft, sheets):
    rdir.mkdir(parents=True, exist_ok=True)
    scene_setup(4 if draft else 12, None)
    for n, p in solved.items():
        p.name = n
    stage = Stage(rig)
    S = solved
    wall = (0.72, 0.66, 0.58)

    def c(label, pose, yaw=30, colour=0, **extra):
        return (label, S[pose], yaw, colour, extra)

    if 'contact' in sheets:
        cells = [
            c('front', 'stand', 0), c('back', 'stand', 180), c('player 2', 'stand', 30, 1), c('player 3', 'stand', 30, 2),
            c('player 4', 'stand', 30, 3), c('next to JB-1', 'stand', 20, jb=True), c('soot', 'soot', 15),
            c('walk: contact', 'walk_contact_r', 70), c('walk: passing', 'walk_pass_r', 70), c('run: contact', 'run_contact_r', 65, 1),
            c('run: flight', 'run_flight_r', 65, 1), c('press a button', 'press_button', 55, 3), c('thump: up', 'thump_up', 25, 2),
            c('thump: down', 'thump_down', 45, 2),
            c('wrench', 'carry_wrench', 35), c('extinguisher', 'carry_extinguisher', 30, 1), c('mug', 'carry_mug', 30, 2),
            c('case', 'carry_case', 45, 3, case=0.5), c('big case', 'carry_case_big', 30, 0, case=1.0),
            c('spraying (puffs: stand-in)', 'spray', 65, 1), c('repairing', 'repair', 55, 2),
            c('hurt', 'hurt', 20), c('knocked over', 'knocked_over', 75, 3), c('knocked over, from the front', 'knocked_over', 20, 3),
        ]
        for face_name in ('squint', 'wide', 'shut', 'angry'):
            p = Pose(rig, POSES['stand'])
            p.r.update({k: list(v) for k, v in FACES[face_name][0].items()})
            p.s.update({k: list(v) for k, v in FACES[face_name][1].items()})
            p.name = 'stand'
            cells.append((face_name, p, 10, 0, {}))
        raw = rdir / '_contact.png'
        shoot(cells, stage, raw, 70 if draft else 125, 1.9, 2.3, 7, 0.14)
        save(over(pixels(raw), wall), rdir / 'crew_mate_contact.png')
        raw.unlink()
    if 'far' in sheets:
        # 10 m, 75 deg vertical field of view on a 720 p window: 720 / 2 / tan(37.5 deg) / 10 = 46.9 px per m.
        cells = [
            c('stand', 'stand', 20), c('walk', 'walk_contact_r', 60), c('run', 'run_contact_r', 60, 1), c('wrench', 'carry_wrench', 30),
            c('extinguisher', 'carry_extinguisher', 25, 1), c('mug', 'carry_mug', 25, 2), c('case', 'carry_case', 30, 3, case=0.5),
            c('big case', 'carry_case_big', 25, case=1.0),
            c('spraying', 'spray', 60, 1), c('repairing', 'repair', 50, 2), c('thumping', 'thump_up', 20, 2), c('button', 'press_button', 55, 3),
            c('hurt', 'hurt', 15), c('knocked over', 'knocked_over', 75, 3), c('soot', 'soot', 10), c('front', 'stand', 0, 1),
        ]
        raw = rdir / '_far.png'
        samples = bpy.context.scene.cycles.samples
        bpy.context.scene.cycles.samples = 16
        shoot(cells, stage, raw, 46.9, 2.0, 2.3, 8, 0.2)
        lit = pixels(raw)
        bpy.context.view_layer.material_override = flat('shadow', (0, 0, 0))
        shoot(cells, stage, raw, 46.9, 2.0, 2.3, 8, 0.2)
        black = pixels(raw)
        black[..., :3] = 0
        bpy.context.view_layer.material_override = None
        bpy.context.scene.cycles.samples = samples
        raw.unlink()
        gap = np.ones((6, lit.shape[1], 4), np.float32)
        # Image rows run bottom to top: the last block is the top one.
        sheet = np.concatenate([over(lit, wall, 0.72), gap, over(lit, wall, 0.45), gap, over(lit, wall), gap, over(black, wall)])
        save(sheet, rdir / 'crew_mate_10m.png')
        save(np.repeat(np.repeat(sheet, 2, axis=0), 2, axis=1), rdir / 'crew_mate_10m_x2.png')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content' / 'walker'))
    ap.add_argument('--renders')
    ap.add_argument('--draft', action='store_true')
    ap.add_argument('--sheets', default='contact,far')
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    for v, m in zip(((1, 2, 3), (-30, 40, 10), (80, -20, 135)), range(3)):
        assert max(abs(x - y) for x, y in zip(euler(rot(v)), v)) < 0.01, 'euler order'
    rig = build()
    bpy.context.view_layer.update()
    solved = {n: solve(rig, sp) for n, sp in POSES.items()}
    report(rig, solved)
    export(rig, Path(a.out))
    write_data(solved, Path(a.out))
    if a.renders:
        renders(rig, solved, Path(a.renders), a.draft, a.sheets.split(','))
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


main()
