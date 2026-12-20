"""Starter ship moving parts (#368): the stern loading ramp leaf, the service door leaf and the
outside ramp control post. Goofy repaired-freighter look: hull orange, a yellow/black loading
sill, dark non-slip treads, a chunky lever.

This script is the only source of these models. Blender units are metres, bow +X, port +Y,
up +Z (the study convention). Each model sits on its own origin:

- ramp.glb: origin on the hinge line centre, the leaf laid flat towards aft (-X), top face at
  Z 0, the body below it. Width along Y, length and thickness from the manifest anchor.
- door.glb: origin at the doorway's bottom centre, leaf upright, width along Y, thickness
  along X.
- ramp_control.glb: origin on the ground under the post, the panel's face looking aft (-X).

The game turns each by RotY(+90 deg) (glTF to ship space, as the hull) on its leaf.

Run headless:
    blender -b -t 2 --python-exit-code 1 -P art/starter_ship/mechanisms.py -- \
        --out content/ship/starter_trial [--renders DIR]
"""

import argparse
import json
import math
import os
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from mesh_checks import orientation_problems  # noqa: E402

REPO = Path(__file__).resolve().parents[2]

# sRGB colours and roughness.
MATS = {
    'hull': ((0.95, 0.50, 0.15), 0.55),
    'hull_dark': ((0.70, 0.33, 0.10), 0.6),
    'tread': ((0.13, 0.13, 0.14), 0.95),
    'stripe_y': ((0.98, 0.82, 0.10), 0.5),
    'stripe_k': ((0.08, 0.08, 0.09), 0.6),
    'steel': ((0.55, 0.56, 0.60), 0.4),
    'inner': ((0.55, 0.55, 0.60), 0.6),
    'lever': ((0.90, 0.15, 0.12), 0.35),
    'glass': ((0.20, 0.35, 0.40), 0.1),
}

PROBLEMS = []


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM', msg)


def srgb(c):
    return tuple(x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c)


def make_materials():
    out = {}
    for key, (col, rough) in MATS.items():
        m = bpy.data.materials.new('mech_' + key)
        lin = srgb(col)
        m.use_nodes = True
        p = m.node_tree.nodes.get('Principled BSDF')
        p.inputs['Base Color'].default_value = (*lin, 1)
        p.inputs['Roughness'].default_value = rough
        p.inputs['Metallic'].default_value = 0.3 if key == 'steel' else 0.0
        m.diffuse_color = (*lin, 1)
        out[key] = m
    return out


class Builder:
    """Boxes and cylinders into one bmesh with material slots."""

    def __init__(self, mats):
        self.bm = bmesh.new()
        self.mats = mats
        self.slots = []

    def slot(self, key):
        m = self.mats[key]
        if m not in self.slots:
            self.slots.append(m)
        return self.slots.index(m)

    def box(self, lo, hi, key, rot=None):
        lo, hi = Vector(lo), Vector(hi)
        c = (lo + hi) / 2
        s = hi - lo
        m = Matrix.Translation(c)
        if rot is not None:
            m = m @ rot
        m = m @ Matrix.Diagonal((s.x, s.y, s.z, 1))
        res = bmesh.ops.create_cube(self.bm, size=1.0, matrix=m)
        idx = self.slot(key)
        for f in {f for v in res['verts'] for f in v.link_faces}:
            f.material_index = idx

    def cyl(self, at, axis, r, length, key, segments=12):
        rot = {'x': Matrix.Rotation(math.pi / 2, 4, 'Y'), 'y': Matrix.Rotation(math.pi / 2, 4, 'X'), 'z': Matrix.Identity(4)}[axis]
        m = Matrix.Translation(Vector(at)) @ rot
        res = bmesh.ops.create_cone(self.bm, cap_ends=True, segments=segments, radius1=r, radius2=r, depth=length, matrix=m)
        idx = self.slot(key)
        for f in {f for v in res['verts'] for f in v.link_faces}:
            f.material_index = idx

    def object(self, name):
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        for p in orientation_problems(self.bm):
            problem(f'{name}: {p}')
        me = bpy.data.meshes.new(name)
        self.bm.to_mesh(me)
        self.bm.free()
        for m in self.slots:
            me.materials.append(m)
        o = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(o)
        return o


def stripes(b, x0, x1, y0, y1, z0, z1, n, axis='y'):
    """Alternating yellow/black bands across [y0, y1] (or [x0, x1])."""
    for i in range(n):
        k = 'stripe_y' if i % 2 == 0 else 'stripe_k'
        if axis == 'y':
            a = y0 + (y1 - y0) * i / n
            c = y0 + (y1 - y0) * (i + 1) / n
            b.box((x0, a, z0), (x1, c, z1), k)
        else:
            a = x0 + (x1 - x0) * i / n
            c = x0 + (x1 - x0) * (i + 1) / n
            b.box((a, y0, z0), (c, y1, z1), k)


def build_ramp(mats, width, length, thick):
    b = Builder(mats)
    hw = width / 2
    # Plate: top face at Z 0 (the walkable surface stays the collider's box top in the game).
    b.box((-length, -hw, -thick), (0, hw, -0.01), 'hull')
    # Non-slip treads: dark strips in the top 1 cm, so they read as treads but the walkable
    # surface stays the collider's flat box top.
    n = int((length - 0.6) / 0.28)
    for i in range(n):
        x = -0.35 - i * 0.28
        b.box((x - 0.16, -hw + 0.18, -0.01), (x, hw - 0.18, 0.0), 'tread')
    # Loading sill at the hinge and the toe: yellow/black.
    stripes(b, -0.3, -0.02, -hw, hw, -0.01, 0.003, 10)
    stripes(b, -length, -length + 0.25, -hw, hw, -0.01, 0.003, 10)
    # Side kerbs (low, outside the walk path) in darker orange.
    for s in (-1, 1):
        y_in, y_out = s * (hw - 0.12), s * hw
        b.box((-length + 0.05, min(y_in, y_out), -0.01), (-0.05, max(y_in, y_out), 0.06), 'hull_dark')
    # Hinge knuckles along the hinge line, under the top face.
    for y in (-hw + 0.3, -0.45, 0.45, hw - 0.3):
        b.cyl((0.0, y, -thick * 0.5), 'y', thick * 0.55, 0.34, 'steel')
    # Underside (the outside of the stern door when closed): two dark stiffeners and a patch.
    for y in (-hw * 0.55, hw * 0.55):
        b.box((-length + 0.3, y - 0.08, -thick - 0.04), (-0.3, y + 0.08, -thick), 'hull_dark')
    b.box((-length * 0.62, -0.45, -thick - 0.02), (-length * 0.38, 0.25, -thick), 'steel')
    return b.object('starter_ramp')


def build_door(mats, width, height, thick):
    b = Builder(mats)
    hw, ht = width / 2, thick / 2
    b.box((-ht, -hw, 0.0), (ht, hw, height), 'inner')
    # A hazard band at hip height on both faces, a porthole and a recessed grip.
    for s in (-1, 1):
        x0, x1 = (ht, ht + 0.005) if s > 0 else (-ht - 0.005, -ht)
        stripes(b, x0, x1, -hw + 0.05, hw - 0.05, 0.95, 1.15, 8)
        b.box((x0, -0.25, 1.55), (x1, 0.25, 1.9), 'glass')
        g0, g1 = (ht, ht + 0.03) if s > 0 else (-ht - 0.03, -ht)
        b.box((g0, -hw + 0.1, 0.9), (g1, -hw + 0.18, 1.25), 'steel')
    # Rubber edge on the leading (starboard, -Y) edge.
    b.box((-ht - 0.003, -hw - 0.02, 0.0), (ht + 0.003, -hw, height), 'tread')
    return b.object('starter_door')


def build_post(mats, height):
    b = Builder(mats)
    # Base plate with stripes, a dark post, a chunky yellow head, a big red lever.
    stripes(b, -0.3, 0.3, -0.3, 0.3, 0.0, 0.04, 6, axis='x')
    b.box((-0.09, -0.09, 0.04), (0.09, 0.09, height - 0.13), 'tread')
    b.box((-0.06, -0.19, height - 0.15), (0.12, 0.19, height + 0.13), 'stripe_y')
    b.box((-0.065, -0.17, height + 0.13), (0.10, 0.17, height + 0.16), 'stripe_k')
    # Lever on the aft face (-X): a pivot and a tilted arm with a knob.
    b.cyl((-0.08, 0.07, height), 'y', 0.035, 0.08, 'steel')
    arm = Matrix.Rotation(math.radians(-35), 4, 'Y')
    b.box((-0.11, 0.05, height), (-0.09, 0.09, height + 0.24), 'steel', rot=arm)
    b.cyl((-0.17, 0.07, height + 0.2), 'z', 0.045, 0.09, 'lever')
    # A lamp socket (the game puts its own lit lamp on the panel's face).
    b.box((-0.075, -0.12, height + 0.03), (-0.06, -0.04, height + 0.11), 'stripe_k')
    return b.object('starter_ramp_control')


def export(o, path):
    bpy.ops.object.select_all(action='DESELECT')
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False)
    tris = sum(len(p.vertices) - 2 for p in o.data.polygons)
    print(f'wrote {path} ({tris} triangles)')
    if tris > 3000:
        problem(f'{o.name}: {tris} triangles, over 3000')


def render(objs, out_dir):
    out_dir.mkdir(parents=True, exist_ok=True)
    scene = bpy.context.scene
    # Cycles on the CPU: the NAS has no GPU or EGL for Workbench/Eevee.
    scene.render.engine = 'CYCLES'
    scene.cycles.device = 'CPU'
    scene.cycles.samples = 24
    world = bpy.data.worlds.new('review') if scene.world is None else scene.world
    scene.world = world
    world.use_nodes = True
    world.node_tree.nodes['Background'].inputs['Color'].default_value = (0.55, 0.6, 0.7, 1)
    world.node_tree.nodes['Background'].inputs['Strength'].default_value = 1.0
    sun = bpy.data.objects.new('sun', bpy.data.lights.new('sun', 'SUN'))
    sun.data.energy = 3.0
    sun.rotation_euler = (math.radians(50), math.radians(10), math.radians(140))
    scene.collection.objects.link(sun)
    scene.render.resolution_x, scene.render.resolution_y = 800, 600
    cam = bpy.data.objects.new('cam', bpy.data.cameras.new('cam'))
    scene.collection.objects.link(cam)
    scene.camera = cam
    for name, o, target, dist in objs:
        for other in bpy.data.objects:
            if other.type == 'MESH':
                other.hide_render = other is not o
        t = Vector(target)
        cam.location = t + Vector((-dist, -dist * 0.8, dist * 0.6))
        cam.rotation_euler = (t - cam.location).to_track_quat('-Z', 'Y').to_euler()
        scene.render.filepath = str(out_dir / f'{name}.png')
        bpy.ops.render.render(write_still=True)
        print('render', scene.render.filepath)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(REPO / 'content/ship/starter_trial'))
    ap.add_argument('--renders')
    args = ap.parse_args(argv)
    out = Path(args.out)
    man = json.loads((REPO / 'content/ship/starter_trial/geometry.json').read_text())
    a = man['anchors']
    rw, rl, rt = a['ramp_hinge']['size']
    dw, dh, dt = a['door_service']['size']
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mats = make_materials()
    ramp = build_ramp(mats, rw, rl, rt)
    door = build_door(mats, dw, dh, dt)
    # The post's panel height matches POST_HEIGHT in mechanisms.rs.
    post = build_post(mats, 1.15)
    export(ramp, out / 'ramp.glb')
    export(door, out / 'door.glb')
    export(post, out / 'ramp_control.glb')
    if args.renders:
        render([('ramp', ramp, (-rl / 2, 0, 0), rl * 1.2), ('door', door, (0, 0, dh / 2), dh * 1.1), ('ramp_control', post, (0, 0, 0.7), 1.6)], Path(args.renders))
    print(f'{len(PROBLEMS)} problems')


main()
