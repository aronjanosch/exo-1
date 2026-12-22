"""Starter-ship helm (#369): pilot chair, console with physical instruments, grab rail and sight notch.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/helm.py -- \
      --out content/ship/starter_trial [--renders <dir outside git>] [--hull <hull.glb>]

Writes <out>/helm.glb. Blender convention like the hull: bow +X, port +Y, up +Z, but the origin is
the manifest's `seat` anchor (the floor point under the seat). The game places the glb once on the ship
at that anchor with a +90 deg turn about up (glTF +X -> ship -z, the bow).

The console's two pods sit in the manifest's `helm_console_p`/`_s` collider boxes (seat-relative x 1.3..2.1,
|y| 0.45..1.0, top 0.765, just around the collider boxes of top 0.75, so the hull's placeholder blocks stay hidden); the chair fits the game's chair collider (helm.rs `CHAIR_HALF`).
Every check prints one line; real failures start with PROBLEM:.
"""
import argparse
import math
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Matrix, Vector

PROBLEMS = []

# Seated eye (seat space, m) and the chair collider (helm.rs), for the checks.
EYE = Vector((0.05, 0.0, 1.35))   # helm.rs EYE_ABOVE_DECK (#378: 1.35 m, was 1.2)
CHAIR_MIN = Vector((-0.44, -0.36, 0.0))
CHAIR_MAX = Vector((0.30, 0.36, 1.34))
CONSOLE_MIN = Vector((1.29, -1.01, 0.0))
CONSOLE_MAX = Vector((2.11, 1.01, 0.765))
CONSOLE_GAP_HW = 0.45     # hull_layout.CONSOLE_GAP_HW: the clear slot on the nose line
# Sight notch on the bow glass's lower frame (hull_layout BOW - 0.12 and BOW_SILL + 0.07, seat space).
SIGHT_X = 14.0 + 0.12 - 11.8
SIGHT_Z = 0.05 + 0.07


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def srgb(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


# Flat colours (sRGB), the hull's family plus instrument faces and lamps.
MATS = {
    'hull': ((0.95, 0.50, 0.15), 0.55, 0.0),     # console body: the hull's orange
    'rib': ((0.86, 0.85, 0.78), 0.6, 0.0),       # pale instrument deck
    'dark': ((0.10, 0.11, 0.12), 0.6, 0.0),      # pedestal, bezels, top
    'accent': ((0.98, 0.78, 0.10), 0.5, 0.0),    # grab rail, sight notch, lever knob
    'repair': ((0.35, 0.55, 0.52), 0.6, 0.0),    # mismatched repair panel (faded teal)
    'cushion': ((0.42, 0.36, 0.22), 0.9, 0.0),   # old brown seat cushions, patched
    'patch': ((0.62, 0.20, 0.16), 0.9, 0.0),     # red tape patch on the cushion
    'face': ((0.95, 0.94, 0.88), 0.5, 0.0),      # gauge faces
    'needle': ((0.85, 0.08, 0.06), 0.4, 0.0),
    'lamp_green': ((0.25, 0.95, 0.35), 0.3, 4.0),
    'lamp_amber': ((1.0, 0.62, 0.10), 0.3, 4.0),
    'metal': ((0.55, 0.56, 0.58), 0.35, 0.0),    # stick, toggles, bolts
}


def make_materials():
    out = {}
    for key, (col, rough, emit) in MATS.items():
        m = bpy.data.materials.new('helm_' + key)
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
        out[key] = m
    return out


class Builder:
    """All parts into one bmesh with material slots: one node in the glb, no object transforms."""

    def __init__(self, mats):
        self.bm = bmesh.new()
        self.mats = mats
        self.slots = []
        self.parts = []   # (name, min, max) for the checks

    def _slot(self, mat):
        m = self.mats[mat]
        if m not in self.slots:
            self.slots.append(m)
        return self.slots.index(m)

    def _add(self, name, geom_verts, mat, mtx):
        bmesh.ops.transform(self.bm, matrix=mtx, verts=geom_verts)
        idx = self._slot(mat)
        faces = {f for v in geom_verts for f in v.link_faces}
        for f in faces:
            f.material_index = idx
        xs = [v.co for v in geom_verts]
        lo = Vector((min(p.x for p in xs), min(p.y for p in xs), min(p.z for p in xs)))
        hi = Vector((max(p.x for p in xs), max(p.y for p in xs), max(p.z for p in xs)))
        self.parts.append((name, lo, hi))

    def box(self, name, centre, size, mat, rot=None):
        r = bmesh.ops.create_cube(self.bm, size=1.0)
        m = Matrix.Translation(Vector(centre)) @ (rot or Matrix.Identity(4)) @ Matrix.Diagonal((*size, 1.0))
        self._add(name, r['verts'], mat, m)

    def cyl(self, name, centre, radius, length, mat, rot=None, segs=16):
        """Cylinder along local z, centred."""
        r = bmesh.ops.create_cone(self.bm, cap_ends=True, segments=segs, radius1=radius, radius2=radius, depth=length)
        m = Matrix.Translation(Vector(centre)) @ (rot or Matrix.Identity(4))
        self._add(name, r['verts'], mat, m)

    def ball(self, name, centre, radius, mat):
        r = bmesh.ops.create_uvsphere(self.bm, u_segments=12, v_segments=8, radius=radius)
        self._add(name, r['verts'], mat, Matrix.Translation(Vector(centre)))

    def rod(self, name, a, b, radius, mat, segs=12):
        a, b = Vector(a), Vector(b)
        d = b - a
        rot = d.to_track_quat('Z', 'Y').to_matrix().to_4x4()
        self.cyl(name, (a + b) / 2, radius, d.length, mat, rot, segs)

    def finish(self, name):
        me = bpy.data.meshes.new(name)
        self.bm.normal_update()
        self.bm.to_mesh(me)
        self.bm.free()
        for m in self.slots:
            me.materials.append(m)
        o = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(o)
        return o


def rot_y(deg):
    return Matrix.Rotation(math.radians(deg), 4, 'Y')


def rot_x(deg):
    return Matrix.Rotation(math.radians(deg), 4, 'X')


def build(mats):
    b = Builder(mats)
    # ---- chair: pedestal, pan, tilted back, head rest, arm rests, stick and throttle
    b.box('chair_foot', (0.0, 0.0, 0.02), (0.56, 0.56, 0.04), 'dark')
    b.cyl('chair_post', (0.0, 0.0, 0.2), 0.09, 0.32, 'metal')
    b.box('chair_frame', (0.0, 0.0, 0.38), (0.58, 0.6, 0.06), 'hull')
    b.box('chair_pan', (0.0, 0.0, 0.46), (0.54, 0.54, 0.11), 'cushion')
    b.box('pan_patch', (0.08, 0.12, 0.517), (0.16, 0.12, 0.006), 'patch', rot=Matrix.Rotation(0.3, 4, 'Z'))
    back = rot_y(-14)
    # Dark, not hull orange: the other player's pilot sits against it, and player 1 is that orange (#393).
    b.box('chair_back_frame', (-0.33, 0.0, 0.86), (0.07, 0.58, 0.74), 'dark', rot=back)
    b.box('chair_back', (-0.28, 0.0, 0.86), (0.08, 0.5, 0.66), 'cushion', rot=back)
    b.box('head_rest', (-0.40, 0.0, 1.21), (0.1, 0.32, 0.2), 'cushion', rot=back)
    for side in (1, -1):
        y = 0.33 * side
        b.box(f'arm_{side}', (0.03, y, 0.72), (0.44, 0.08, 0.06), 'dark')
        b.box(f'arm_post_{side}', (-0.12, y, 0.58), (0.06, 0.06, 0.24), 'metal')
        b.box(f'arm_post_f_{side}', (0.18, y, 0.58), (0.05, 0.05, 0.24), 'metal')
    # Flight stick on the starboard (-y) arm, throttle lever on the port arm: chunky knobs.
    b.cyl('stick_boot', (0.18, -0.33, 0.77), 0.04, 0.04, 'dark')
    b.rod('stick', (0.18, -0.33, 0.77), (0.21, -0.33, 0.93), 0.017, 'metal')
    b.box('stick_grip', (0.215, -0.33, 0.97), (0.06, 0.05, 0.1), 'dark', rot=rot_y(10))
    b.box('stick_button', (0.245, -0.33, 1.01), (0.02, 0.02, 0.02), 'needle')
    b.box('throttle_quadrant', (0.14, 0.33, 0.77), (0.2, 0.06, 0.04), 'repair')
    b.rod('throttle', (0.12, 0.33, 0.78), (0.2, 0.33, 0.9), 0.016, 'metal')
    b.ball('throttle_knob', (0.2, 0.33, 0.92), 0.04, 'accent')

    # ---- console (#378): two orange pods just around the hull's `helm_console_p`/`_s` colliders
    # (1.3..2.1 ahead, |y| 0.45..1.0, top 0.75), with a clear gap on the nose line: the pilot looks
    # down over the bow between them. Pale instrument decks on top, tilted gauge pods, kept low.
    x0, x1, top = CONSOLE_MIN.x, CONSOLE_MAX.x, CONSOLE_MAX.z
    gap, hw = CONSOLE_GAP_HW, CONSOLE_MAX.y - 0.01
    for side in (1, -1):
        yc, w = side * (gap + hw) / 2, hw - gap
        b.box(f'console_body_{side}', ((x0 + x1) / 2, yc, (top - 0.01) / 2), (x1 - x0, w + 0.02, top - 0.01), 'hull')
        b.box(f'console_kick_{side}', (x0 + 0.04, yc, 0.05), (0.1, w - 0.1, 0.1), 'dark')
        b.box(f'deck_{side}', ((x0 + x1) / 2, yc, top - 0.005), (x1 - x0 - 0.02, w, 0.01), 'rib')
        b.box(f'deck_lip_{side}', (x1 - 0.02, yc, top + 0.01), (0.04, w + 0.02, 0.02), 'dark')
        # Pod cheeks on the gap side: dark, so the gap reads as a slot to look through.
        b.box(f'console_cheek_{side}', ((x0 + x1) / 2, side * (gap + 0.005), (top - 0.01) / 2), (x1 - x0, 0.01, top - 0.01), 'dark')
    # Mismatched repair plate on the port pod, with toggles and lamps.
    rp = Vector((1.75, 0.72, top + 0.002))
    b.box('repair_plate', rp, (0.36, 0.5, 0.008), 'repair', rot=Matrix.Rotation(0.04, 4, 'Z'))
    for i, dy in enumerate((-0.18, -0.06, 0.06, 0.18)):
        base = rp + Vector((-0.08, dy, 0.008))
        b.cyl(f'toggle_base_{i}', base, 0.018, 0.02, 'dark')
        tip = base + Vector((0.02 if i % 2 else -0.02, 0, 0.05))
        b.rod(f'toggle_{i}', base, tip, 0.006, 'metal', segs=8)
        b.ball(f'lamp_{i}', base + Vector((0.12, 0, 0.004)), 0.018, 'lamp_green' if i != 2 else 'lamp_amber')
    for i, (dx, dy) in enumerate(((-0.14, -0.22), (0.14, -0.22), (-0.14, 0.22), (0.14, 0.22))):
        b.ball(f'bolt_{i}', rp + Vector((dx, dy, 0.004)), 0.012, 'metal')
    # Three gauge pods on the pods' pilot edge (kept under the eye-to-front-edge line): tilted 30 deg
    # toward the pilot, big readable faces, red needles. The big one on the starboard pod.
    tilt = rot_y(-30)
    for i, (dy, r, needle_deg) in enumerate(((-0.62, 0.09, 35), (0.6, 0.08, -50), (0.86, 0.07, 80))):
        c = Vector((1.42, dy, top + 0.03))
        b.box(f'gauge_pod_{i}', c - (tilt @ Vector((0, 0, 0.03, 0))).to_3d(), (2 * r + 0.04, 2 * r + 0.04, 0.05), "dark", rot=tilt)
        n = (tilt @ Vector((0, 0, 1, 0))).to_3d()      # face normal: up and toward the pilot
        b.cyl(f'gauge_face_{i}', c + n * 0.002, r, 0.006, 'face', rot=tilt)
        nr = tilt @ Matrix.Rotation(math.radians(needle_deg), 4, 'Z')
        b.box(f'gauge_needle_{i}', c + n * 0.007 + (nr @ Vector((r * 0.4, 0, 0, 0))).to_3d(), (r * 0.85, 0.012, 0.004), 'needle', rot=nr)
        b.ball(f'gauge_hub_{i}', c + n * 0.008, 0.012, 'dark')
    # The big lever on the starboard pod: landing hover, red knob in a slot.
    lb = Vector((1.78, -0.8, top + 0.015))
    b.box('lever_slot', lb, (0.3, 0.08, 0.03), 'dark')
    b.rod('lever', lb, lb + Vector((-0.12, 0.0, 0.3)), 0.022, 'metal')
    b.ball('lever_knob', lb + Vector((-0.13, 0.0, 0.33)), 0.05, 'needle')
    # Chunky grab rails along each pod's pilot side, on stand-offs (none across the gap: it would
    # cut the look down over the bow), plus two side handles.
    rz, rx = top - 0.06, x0 - 0.12
    for side in (1, -1):
        b.rod(f'grab_rail_{side}', (rx, side * (gap + 0.05), rz), (rx, side * 0.95, rz), 0.03, 'accent')
        for y in (gap + 0.05, 0.95):
            b.rod(f'rail_standoff_{side}_{y}', (rx, side * y, rz), (x0 + 0.01, side * y, rz - 0.04), 0.018, 'dark')
        b.rod(f'side_handle_{side}', (x0 + 0.08, side * 1.04, 0.15), (x0 + 0.08, side * 1.04, 0.55), 0.025, 'accent')
    # Sight notch: a small yellow/black V on the bow glass's lower frame, on the nose line: the
    # reference the pilot lines the pad up with.
    nx, nz = SIGHT_X, SIGHT_Z
    b.box('sight_post', (nx, 0.0, nz + 0.02), (0.03, 0.03, 0.04), 'dark')
    for side in (1, -1):
        b.box(f'sight_v_{side}', (nx, 0.03 * side, nz + 0.05), (0.02, 0.045, 0.03), 'accent', rot=Matrix.Rotation(math.radians(-35 * side), 4, 'X'))
    return b


def checks(b, o):
    # The chair inside its collider (a little out is fine for the knobs); the console inside its box.
    for name, lo, hi in b.parts:
        if name.startswith(('chair', 'pan', 'head', 'arm', 'stick', 'throttle')):
            if any(lo[i] < CHAIR_MIN[i] - 0.06 or hi[i] > CHAIR_MAX[i] + 0.06 for i in range(3)):
                problem(f'{name} outside the chair collider: {tuple(round(v, 2) for v in lo)} .. {tuple(round(v, 2) for v in hi)}')
        elif not name.startswith(('grab_rail', 'rail_standoff', 'side_handle', 'lever', 'sight', 'gauge', 'toggle', 'lamp', 'bolt')):
            if any(lo[i] < CONSOLE_MIN[i] - 0.02 or hi[i] > CONSOLE_MAX[i] + 0.02 for i in range(3)):
                problem(f'{name} outside the console box: {tuple(round(v, 2) for v in lo)} .. {tuple(round(v, 2) for v in hi)}')
        if not name.startswith(('chair', 'pan', 'head', 'arm', 'stick', 'throttle', 'sight')) and lo.y < CONSOLE_GAP_HW - 0.02 and hi.y > -CONSOLE_GAP_HW + 0.02:
            problem(f'{name} reaches into the console gap on the nose line: y {lo.y:.2f} .. {hi.y:.2f}')
    # Nothing on the deck may rise into the view over the front edge (the bow view's lower limit).
    edge = math.atan2(EYE.z - CONSOLE_MAX.z, CONSOLE_MAX.x - EYE.x)
    for name, lo, hi in b.parts:
        if name.startswith(('gauge', 'toggle', 'lamp')) and hi.z > EYE.z - (hi.x - EYE.x) * math.tan(edge) + 0.005:
            problem(f'{name} rises into the view over the console edge (top {hi.z:.3f} at x {hi.x:.2f})')
    me = o.data
    dims = [max(v.co[i] for v in me.vertices) - min(v.co[i] for v in me.vertices) for i in range(3)]
    print(f'helm: {len(me.vertices)} vertices, {len(me.polygons)} faces, {len(me.materials)} materials, extent {[round(d, 2) for d in dims]} m')
    if len(me.polygons) > 6000:
        problem('helm heavier than 6000 faces')
    top_in_view = math.degrees(math.atan2(EYE.z - (SIGHT_Z + 0.065), SIGHT_X - EYE.x))
    print(f'sight notch top {top_in_view:.1f} deg below the eye line')


def export(o, out):
    bpy.ops.object.select_all(action='DESELECT')
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    path = out / 'helm.glb'
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False)
    print('wrote', path)
    return path


def renders(o, rdir, hull):
    """Review renders: three-quarter, the pilot's eye, a top view; with the hull when given."""
    sc = bpy.context.scene
    r = sc.render
    r.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = 24
    sc.cycles.use_denoising = True
    r.resolution_x, r.resolution_y = 960, 540
    r.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'AgX'
    w = bpy.data.worlds.new('sky')
    w.use_nodes = True
    w.node_tree.nodes['Background'].inputs[0].default_value = (0.55, 0.65, 0.80, 1)
    sc.world = w
    sun = bpy.data.objects.new('sun', bpy.data.lights.new('sun', 'SUN'))
    sun.data.energy = 3.5
    sc.collection.objects.link(sun)
    sun.rotation_euler = (math.radians(50), math.radians(-25), math.radians(-35))
    lamp = bpy.data.objects.new('lamp', bpy.data.lights.new('lamp', 'POINT'))
    lamp.data.energy = 200
    sc.collection.objects.link(lamp)
    lamp.location = (0.8, 0.0, 2.4)
    if hull:
        bpy.ops.import_scene.gltf(filepath=str(hull))
        # Hull origin: main-deck centre; seat anchor at game z -11.8 -> Blender x +11.8.
        for h in bpy.context.selected_objects:
            if h.parent is None:
                h.location.x -= 11.8
    views = {
        'three_quarter': ((-1.6, -2.2, 1.9), (0.9, 0.0, 0.6), 28),
        'pilot_eye': (tuple(EYE), (6.0, 0.0, EYE.z - 6.0 * math.tan(math.radians(6))), 18),
        'from_console': ((2.6, -0.9, 1.6), (0.0, 0.0, 0.6), 24),
        'top': ((0.9, 0.0, 4.5), (0.9, 0.0, 0.0), 24),
    }
    rdir.mkdir(parents=True, exist_ok=True)
    for name, (eye, tgt, lens) in views.items():
        cam = bpy.data.objects.new(name, bpy.data.cameras.new(name))
        sc.collection.objects.link(cam)
        cam.location = eye
        cam.rotation_euler = (Vector(tgt) - Vector(eye)).to_track_quat('-Z', 'Y').to_euler()
        cam.data.lens = lens
        cam.data.clip_start = 0.02
        sc.camera = cam
        r.filepath = str(rdir / f'helm_{name}.png')
        bpy.ops.render.render(write_still=True)
        print('render', r.filepath)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    ap.add_argument('--renders')
    ap.add_argument('--hull')
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mats = make_materials()
    b = build(mats)
    parts = list(b.parts)
    o = b.finish('starter_helm')
    b.parts = parts
    checks(b, o)
    export(o, Path(a.out))
    if a.renders:
        renders(o, Path(a.renders), a.hull)
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


main()
