"""The seated crew figure for the starter ship's pilot chair (#393): the game's box figure, sitting.

  nice blender -b -t 2 --python-exit-code 1 -P art/walker/pilot_seated.py -- \
      [--out content/walker] [--renders <dir outside git>] [--samples 8]

Writes <out>/pilot_seated.glb: one mesh, four primitives (materials figure_body, figure_dark,
figure_white, figure_black; the game tints body and dark per player by material name).

Figure space is the game's (Bevy / glTF): x right, y up, front -z. The origin is where the game puts
the seated player, `Helm::seat` = the manifest's `seat` anchor + 0.02 m up, so the glb is mounted at
the other player's entity with an identity transform, like `FIGURE_PARTS`. Head, eyes, antenna,
colours and widths come from the standing figure; only the pose is new.

The checks run against the real chair and console in content/ship/starter_trial/helm.glb.
Every real failure prints a line starting with PROBLEM:.
"""
import argparse
import json
import math
import struct
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[2]
SHIP = ROOT / 'content' / 'ship' / 'starter_trial'
PROBLEMS = []

# ---- the standing figure: crates/exo_app/src/view.rs FIGURE_PARTS (size, centre, colour slot
# 0 body, 1 dark, 2 white, 3 black), figure space.
STANDING = [
    ((0.22, 0.7, 0.26), (-0.15, 0.35, 0.0), 1),
    ((0.22, 0.7, 0.26), (0.15, 0.35, 0.0), 1),
    ((0.62, 0.68, 0.38), (0.0, 1.04, 0.0), 0),
    ((0.16, 0.6, 0.18), (-0.4, 1.02, 0.0), 0),
    ((0.16, 0.6, 0.18), (0.4, 1.02, 0.0), 0),
    ((0.56, 0.46, 0.5), (0.0, 1.62, 0.0), 0),
    ((0.15, 0.15, 0.03), (-0.12, 1.68, -0.26), 2),
    ((0.15, 0.15, 0.03), (0.12, 1.68, -0.26), 2),
    ((0.07, 0.07, 0.03), (-0.1, 1.66, -0.28), 3),
    ((0.07, 0.07, 0.03), (0.14, 1.7, -0.28), 3),
    ((0.04, 0.3, 0.04), (0.08, 2.0, 0.0), 1),
    ((0.12, 0.12, 0.12), (0.08, 2.18, 0.0), 0),
]
# view.rs FIGURE_COLOURS (sRGB) and the dark factor of add_remote_walker_visuals.
COLOURS = [(0.95, 0.55, 0.15), (0.15, 0.75, 0.7), (0.6, 0.35, 0.85), (0.95, 0.85, 0.2),
           (0.95, 0.45, 0.65), (0.55, 0.85, 0.25), (0.35, 0.65, 0.95), (0.9, 0.25, 0.25)]
DARK = 0.45
SLOTS = ['figure_body', 'figure_dark', 'figure_white', 'figure_black']

# ---- chair and grips, converted from art/starter_ship/helm.py (helm space: bow +X, port +Y, up +Z,
# origin at the seat anchor) into figure space: (x, y, z) = (-hy, hz - LIFT, -hx).
LIFT = 0.02                      # helm.rs helm_from: Helm::seat is the anchor + 0.02 up
DECK = -LIFT


def from_helm(x, y, z):
    return Vector((-y, z - LIFT, -x))


STICK_GRIP = from_helm(0.215, -0.33, 0.97)     # the pilot's right hand
THROTTLE_KNOB = from_helm(0.2, 0.33, 0.92)     # left hand

# ---- the seated pose
TORSO_W = 0.56                   # standing 0.62: narrowed to sit between the arm rests (|x| 0.29)
LEAN = 12.0                      # deg aft, a little less than the chair back's 14
TORSO_LEN, TORSO_D = 0.68, 0.38
TORSO_FOOT = Vector((0.0, 0.54, -0.05))        # centre of the torso's bottom face, over the pan
HAND_PAST = 0.025                # the forearm ends this far past the grip centre: the fist closes on it


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def limb(a, b, w, d, ext_a=0.0, ext_b=0.0):
    """A box from a to b: local y along the limb, local x as close to figure x as it goes."""
    a, b = Vector(a), Vector(b)
    up = (b - a).normalized()
    a, b = a - up * ext_a, b + up * ext_b
    right = Vector((1, 0, 0)) - up * up.x
    right.normalize()
    rot = Matrix((right, up, right.cross(up))).transposed()
    return ((w, (b - a).length, d), (a + b) / 2, rot)


def seated():
    """(name, size, centre, rotation 3x3, slot) in figure space; also the two hand ends."""
    parts = []

    def box(name, size, centre, slot, rot=None):
        parts.append((name, Vector(size), Vector(centre), rot or Matrix.Identity(3), slot))

    for side, tag in ((-1, 'l'), (1, 'r')):
        x = 0.15 * side
        # Thighs forward on the pan (pan top, patch included, is y 0.50), shins down past its front edge.
        box(f'thigh_{tag}', (0.22, 0.23, 0.56), (x, 0.615, -0.21), 1)
        box(f'shin_{tag}', (0.215, 0.57, 0.22), (x, 0.275, -0.43), 1)

    lean = Matrix.Rotation(math.radians(LEAN), 3, 'X')   # +x turns up (+y) toward aft (+z)
    axis = lean @ Vector((0, 1, 0))
    box('torso', (TORSO_W, TORSO_LEN, TORSO_D), TORSO_FOOT + axis * (TORSO_LEN / 2), 0, lean)
    top = TORSO_FOOT + axis * TORSO_LEN

    hands = {}
    for side, tag, grip in ((-1, 'l', THROTTLE_KNOB), (1, 'r', STICK_GRIP)):
        shoulder = TORSO_FOOT + axis * (TORSO_LEN - 0.09) + Vector((0.36 * side, 0, 0))
        elbow = Vector((0.475 * side, 0.865, 0.085))      # out wide and above the arm rest (top 0.73)
        size, c, rot = limb(shoulder, elbow, 0.16, 0.17, ext_a=0.07, ext_b=0.05)
        box(f'upper_arm_{tag}', size, c, 0, rot)
        d = (grip - elbow).normalized()
        end = grip + d * HAND_PAST
        size, c, rot = limb(elbow, end, 0.15, 0.155, ext_a=0.04)
        box(f'forearm_{tag}', size, c, 0, rot)
        hands[tag] = (end, grip)

    # Head, eyes and antenna: the standing parts, moved as one onto the leaning torso.
    head_std = Vector(STANDING[5][1])
    move = Vector((top.x, top.y + 0.235, top.z - 0.035)) - head_std
    names = ['head', 'eye_l', 'eye_r', 'pupil_l', 'pupil_r', 'antenna', 'bobble']
    for name, (size, centre, slot) in zip(names, STANDING[5:]):
        box(name, size, Vector(centre) + move, slot)
    return parts, hands


def standing():
    return [(f'standing_{i}', Vector(s), Vector(c), Matrix.Identity(3), slot) for i, (s, c, slot) in enumerate(STANDING)]


def to_blender(v):
    """Figure (glTF) space to Blender space: export_yup turns it back."""
    return Vector((v.x, -v.z, v.y))


def material(name, rgb):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    set_colour(m, rgb)
    return m


def set_colour(m, rgb):
    lin = tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in rgb)
    p = m.node_tree.nodes.get('Principled BSDF')
    p.inputs['Base Color'].default_value = (*lin, 1)
    p.inputs['Roughness'].default_value = 1.0
    p.inputs['Metallic'].default_value = 0.0
    m.diffuse_color = (*lin, 1)


def player_colours(i):
    c = COLOURS[i]
    return [c, tuple(v * DARK for v in c), (1.0, 1.0, 1.0), (0.0, 0.0, 0.0)]


def mesh_object(name, parts, mats, offset=Vector((0, 0, 0))):
    bm = bmesh.new()
    for _, size, centre, rot, slot in parts:
        verts = bmesh.ops.create_cube(bm, size=1.0)['verts']
        for v in verts:
            v.co = to_blender(centre + rot @ Vector((v.co.x * size.x, v.co.y * size.y, v.co.z * size.z))) + offset
        for f in {f for v in verts for f in v.link_faces}:
            f.material_index = slot
    bm.normal_update()
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    for m in mats:
        me.materials.append(m)
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    return o


# ---- checks

def box_solid(size, centre, rot):
    verts = [centre + rot @ Vector((sx * size.x, sy * size.y, sz * size.z)) * 0.5
             for sx in (-1, 1) for sy in (-1, 1) for sz in (-1, 1)]
    axes = [rot.col[i].copy() for i in range(3)]
    return verts, axes, axes


def unique_dirs(dirs):
    out = []
    for d in dirs:
        if d.length < 1e-6:
            continue
        d = d.normalized()
        if all(abs(d.dot(o)) < 0.9999 for o in out):
            out.append(d)
    return out


def helm_solids(path):
    """The loose parts of helm.glb (all convex: boxes, cylinders, balls) in figure space."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    new = [o for o in bpy.data.objects if o not in before]
    out = []
    for o in [o for o in new if o.type == 'MESH']:
        bm = bmesh.new()
        bm.from_mesh(o.data)
        bm.transform(o.matrix_world)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
        bm.normal_update()
        seen = set()
        for start in bm.verts:
            if start in seen:
                continue
            seen.add(start)
            stack, island = [start], []
            while stack:
                v = stack.pop()
                island.append(v)
                for e in v.link_edges:
                    w = e.other_vert(v)
                    if w not in seen:
                        seen.add(w)
                        stack.append(w)
            # imported Blender space is helm space
            verts = [from_helm(*v.co) for v in island]
            normals = unique_dirs([from_helm(*f.normal) - from_helm(0, 0, 0) for f in {f for v in island for f in v.link_faces}])
            edges = unique_dirs([from_helm(*e.verts[1].co) - from_helm(*e.verts[0].co) for e in {e for v in island for e in v.link_edges}])
            out.append((verts, normals, edges))
        bm.free()
    for o in new:
        bpy.data.objects.remove(o)
    return out


def depth(a, b):
    """Separating-axis penetration depth of two convex solids (0 = apart or touching)."""
    for i in range(3):
        if (max(v[i] for v in a[0]) <= min(v[i] for v in b[0]) or max(v[i] for v in b[0]) <= min(v[i] for v in a[0])):
            return 0.0
    best = 1e9
    axes = list(a[1]) + list(b[1]) + [x.cross(y).normalized() for x in a[2] for y in b[2] if x.cross(y).length > 1e-4]
    for n in axes:
        pa = [v.dot(n) for v in a[0]]
        pb = [v.dot(n) for v in b[0]]
        o = min(max(pa) - min(pb), max(pb) - min(pa))
        if o <= 0:
            return 0.0
        best = min(best, o)
    return best


def distance_to_box(p, size, centre, rot):
    local = rot.transposed() @ (p - centre)
    return Vector([max(abs(local[i]) - size[i] / 2, 0.0) for i in range(3)]).length


def checks(parts, hands, helm):
    for tag, (end, grip) in hands.items():
        fore = next(p for p in parts if p[0] == f'forearm_{tag}')
        gap = distance_to_box(grip, fore[1], fore[2], fore[3])
        print(f'hand {tag}: end {(end - grip).length * 100:.1f} cm from the grip centre, grip-to-forearm gap {gap * 100:.1f} cm')
        if (end - grip).length > 0.03 or gap > 0.03:
            problem(f'hand {tag} is not on its grip')

    worst, worst_hold = (0.0, '-'), (0.0, '-')
    for name, size, centre, rot, _ in parts:
        solid = box_solid(size, centre, rot)
        for i, h in enumerate(helm):
            d = depth(solid, h)
            if d <= 0:
                continue
            mid = sum(h[0], Vector()) / len(h[0])
            # A forearm closing around its stick or lever is the hold itself.
            hold = name.startswith('forearm') and min((mid - g).length for g in (STICK_GRIP, THROTTLE_KNOB)) < 0.16
            label = f'{name} / helm part at ({mid.x:.2f}, {mid.y:.2f}, {mid.z:.2f})'
            if hold:
                worst_hold = max(worst_hold, (d, label))
                continue
            worst = max(worst, (d, label))
            if d > 0.005:
                problem(f'{label}: {d * 100:.1f} cm deep')
    print(f'worst chair/console overlap: {worst[0] * 100:.1f} cm ({worst[1]})')
    print(f'inside the fists (stick, lever, grips): {worst_hold[0] * 100:.1f} cm ({worst_hold[1]})')

    low = min(v.y for _, s, c, r, _ in parts for v in box_solid(s, c, r)[0])
    top = max(v.y for _, s, c, r, _ in parts for v in box_solid(s, c, r)[0])
    print(f'lowest point {(low - DECK) * 100:.1f} cm over the deck, top {top:.2f} m over the origin')
    if low < DECK - 1e-4:
        problem('something reaches below the deck')


def check_glb(path):
    data = path.read_bytes()
    j = json.loads(data[20:20 + struct.unpack('<I', data[12:16])[0]])
    prims = [p for m in j['meshes'] for p in m['primitives']]
    names = [j['materials'][p['material']]['name'] for p in prims]
    tris = sum(j['accessors'][p['indices']]['count'] // 3 for p in prims)
    print(f'{path.name}: {len(j["nodes"])} node "{j["nodes"][0]["name"]}", {len(j["meshes"])} mesh, '
          f'{len(prims)} primitives {names}, {tris} triangles, {len(data)} bytes')
    if len(j['meshes']) != 1 or len(prims) > 4:
        problem('more than one mesh or four primitives')
    if sorted(names) != sorted(SLOTS):
        problem(f'material names {names}')
    if any(k in n for n in j['nodes'] for k in ('translation', 'rotation', 'scale', 'matrix')):
        problem('a node carries a transform')


# ---- review renders

def renders(rdir, samples, mats):
    sc = bpy.context.scene
    r = sc.render
    r.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = samples
    sc.cycles.use_denoising = True
    r.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'Standard'
    w = bpy.data.worlds.new('sky')
    w.use_nodes = True
    w.node_tree.nodes['Background'].inputs[0].default_value = (0.20, 0.30, 0.45, 1)
    sc.world = w
    for o in list(bpy.data.objects):
        bpy.data.objects.remove(o)
    ship = []
    for f in ('hull', 'interior', 'helm'):
        bpy.ops.import_scene.gltf(filepath=str(SHIP / f'{f}.glb'))
        ship += list(bpy.context.selected_objects)
    for o in ship:
        # Hull and interior: origin at the main-deck centre; the seat anchor is 11.8 m bow-ward.
        if o.parent is None and not o.name.startswith('starter_helm'):
            o.location.x -= 11.8
    # Bridge light: the ceiling panel, a soft fill from the mess and daylight through the bow glass.
    for name, at, energy, col in (('ceiling', (-0.4, 0.0, 2.25), 70, (0.92, 0.95, 1.0)),
                                  ('fill', (-3.0, 1.2, 2.1), 30, (1.0, 0.85, 0.7)),
                                  ('day', (1.4, -1.6, 2.0), 25, (0.8, 0.88, 1.0))):
        lamp = bpy.data.objects.new(name, bpy.data.lights.new(name, 'POINT'))
        lamp.data.energy, lamp.data.color = energy, col
        lamp.data.shadow_soft_size = 0.4
        lamp.location = at
        sc.collection.objects.link(lamp)
    # Figures in helm space: figure -z is the bow (+X), so turn the Blender object -90 deg about up.
    figs = {}
    for name, parts in (('before', standing()), ('after', seated()[0])):
        o = mesh_object('fig_' + name, parts, mats)
        o.rotation_euler = (0, 0, math.radians(-90))
        o.location = (0, 0, LIFT)
        figs[name] = o
    rdir.mkdir(parents=True, exist_ok=True)

    def shot(file, which, player, eye, tgt, vfov=45.0, res=(960, 540), hide=(), near=0.02):
        for n, o in figs.items():
            o.hide_render = n != which
        for o in ship:
            o.hide_render = o.name.startswith(hide) if hide else False
        for m, col in zip(mats, player_colours(player - 1)):
            set_colour(m, col)
        cam = bpy.data.objects.new('cam', bpy.data.cameras.new('cam'))
        sc.collection.objects.link(cam)
        cam.location = eye
        cam.rotation_euler = (Vector(tgt) - Vector(eye)).to_track_quat('-Z', 'Y').to_euler()
        cam.data.sensor_fit = 'VERTICAL'
        cam.data.angle = math.radians(vfov)
        cam.data.clip_start = near
        sc.camera = cam
        r.resolution_x, r.resolution_y = res
        r.filepath = str(rdir / f'{file}.png')
        bpy.ops.render.render(write_still=True)
        bpy.data.objects.remove(cam)
        print('render', r.filepath)
        return r.filepath

    # bridge_portal (0, 4.1, -8.6) is 3.2 m aft of the seat; 1.6 m eyes, level, the game's 45 deg.
    portal = ((-3.2, 0.0, 1.6), (0.0, 0.0, 1.6))
    sheet = []
    for which in ('before', 'after'):
        sheet.append([shot(f'portal_{which}_p{p}', which, p, *portal) for p in (1, 2, 4, 8)])
    compose(sheet, rdir / 'sheet_portal_before_after.png')
    for p in (1, 2):
        shot(f'portal_off_centre_p{p}', 'after', p, (-3.2, 1.3, 1.6), (0.0, 0.0, 1.1))
        shot(f'behind_p{p}', 'after', p, (-1.5, 0.25, 1.6), (0.0, 0.0, 1.1))
    shot('side_p1', 'after', 1, (0.0, -2.7, 1.15), (0.0, 0.0, 0.95))
    shot('side_p2', 'after', 2, (0.0, -2.7, 1.15), (0.0, 0.0, 0.95))
    shot('front_three_quarter_p1', 'after', 1, (1.9, -1.35, 1.65), (-0.05, 0.0, 0.95), 50)
    # One metre further back, through the portal frame.
    shot('portal_step_back_p1', 'after', 1, (-4.4, 0.0, 1.6), (0.0, 0.0, 1.6))
    # From above the roof; the near clip cuts the ceiling away at 2.3 m.
    shot('top_p2', 'after', 2, (0.1, 0.0, 6.0), (0.101, 0.0, 0.0), 30, hide=('starter_hull_roof',), near=3.7)


def compose(rows, path):
    """Rows of equally sized renders into one picture, half size each, with a white gap."""
    import numpy as np
    out = []
    for row in rows:
        cells = []
        for f in row:
            im = bpy.data.images.load(f)
            w, h = im.size
            a = np.array(im.pixels[:], dtype=np.float32).reshape(h, w, 4)
            a = (a[0::2, 0::2] + a[1::2, 0::2] + a[0::2, 1::2] + a[1::2, 1::2]) / 4
            cells += [a, np.ones((h // 2, 6, 4), dtype=np.float32)]
            bpy.data.images.remove(im)
        out.append(np.concatenate(cells[:-1], axis=1))
    gap = np.ones((10, out[0].shape[1], 4), dtype=np.float32)
    # Blender's rows run bottom to top: the last row goes first.
    full = np.concatenate([out[1], gap, out[0]], axis=0)
    im = bpy.data.images.new('sheet', full.shape[1], full.shape[0], alpha=True)
    im.pixels = full.ravel()
    im.filepath_raw, im.file_format = str(path), 'PNG'
    im.save()
    print('sheet', path)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content' / 'walker'))
    ap.add_argument('--renders')
    ap.add_argument('--samples', type=int, default=8)
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    parts, hands = seated()
    checks(parts, hands, helm_solids(SHIP / 'helm.glb'))
    mats = [material(n, c) for n, c in zip(SLOTS, player_colours(0))]
    o = mesh_object('pilot_seated', parts, mats)
    bpy.ops.object.select_all(action='DESELECT')
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    path = Path(a.out) / 'pilot_seated.glb'
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False,
                              export_texcoords=False)
    print('wrote', path)
    check_glb(path)
    if a.renders:
        renders(Path(a.renders), a.samples, mats)
    print(f'{len(PROBLEMS)} problem(s)')
    sys.exit(1 if PROBLEMS else 0)


if __name__ == '__main__':
    main()
