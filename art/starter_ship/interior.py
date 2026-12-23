"""Starter-ship interior dressing (#370): headless Blender build, glTF export, collider/light manifest,
checks, review renders.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/interior.py -- \
      --out content/ship/starter_trial --renders <dir outside git> [--views a,b] [--no-renders]

Writes <out>/interior.glb (Blender convention like hull.glb: bow +X, up +Z, origin at the main-deck
centre floor top, no node transforms) and <out>/interior_colliders.json (furniture colliders in the
README's boxes[] format, plus the local lights, ship body frame). The layout lives in
interior_layout.py. Every check prints one line; real failures start with PROBLEM:.
"""
import argparse
import json
import math
import sys
from pathlib import Path

import bpy
import bmesh
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import palette
import interior_layout as L  # noqa: E402

ROOT = HERE.parents[1]
PROBLEMS = []


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def srgb(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


# Flat colours (sRGB) and roughness. The hull's family (#366) plus the few the dressing needs; the
# status colours follow ui_theme.rs (INK for paper and letters, INFO-like blue for coolant, BAD-like
# red only for danger (extinguisher, gauge red zones)). Emissive: (colour, strength).
MATS = {
    'rib': ((0.86, 0.85, 0.78), 0.6, None),
    'dark': ((0.18, 0.19, 0.21), 0.6, None),
    'metal': ((0.38, 0.40, 0.42), 0.45, None),
    'accent': ((0.98, 0.78, 0.10), 0.5, None),
    'stripe': ((0.98, 0.78, 0.10), 0.5, None),
    'stripe_dark': ((0.18, 0.19, 0.21), 0.6, None),
    'repair': ((0.35, 0.55, 0.52), 0.6, None),
    'repair_dark': ((0.22, 0.34, 0.36), 0.7, None),
    'crate': ((0.55, 0.42, 0.26), 0.8, None),
    'strap': ((0.16, 0.20, 0.30), 0.8, None),
    'pipe': ((0.30, 0.52, 0.66), 0.5, None),
    'coffee': ((0.35, 0.55, 0.52), 0.4, None),     # the machine: the ship's faded teal
    'alarm': ((1.0, 0.36, 0.30), 0.4, None),
    'sign_plate': ((0.06, 0.07, 0.10), 0.7, None),
    'sign_ink': ((0.95, 0.95, 0.88), 0.6, None),
    'lamp_warm': ((1.0, 0.70, 0.36), 0.5, 4.0),
    'lamp_cool': ((0.85, 0.92, 1.0), 0.5, 2.0),     # bridge only (lamp face, ceiling strips): dimmer than the helm
    'glow_edge': ((1.0, 0.86, 0.42), 0.5, 2.5),
    'power_body': ((0.30, 0.14, 0.40), 0.9, None),   # the one colour of power cables, matte
    'power': ((0.70, 0.32, 0.95), 0.45, 1.4),        # its flow bands; the game lights these
}
MAT_ALIAS = {'stripe': 'accent', 'stripe_dark': 'dark'}


def make_materials():
    out = {}
    for key, (col, rough, glow) in MATS.items():
        if key in MAT_ALIAS:
            continue
        m = bpy.data.materials.new('starter_int_' + key)
        lin = srgb(col)
        m.use_nodes = True
        p = m.node_tree.nodes.get('Principled BSDF')
        p.inputs['Base Color'].default_value = (*lin, 1)
        p.inputs['Roughness'].default_value = rough
        p.inputs['Metallic'].default_value = 0.0
        if glow:
            p.inputs['Emission Color'].default_value = (*lin, 1)
            p.inputs['Emission Strength'].default_value = glow
        m.diffuse_color = (*lin, 1)
        out[key] = m
    for k, v in MAT_ALIAS.items():
        out[k] = out[v]
    return out


def signed_volume(verts, faces):
    vol = 0.0
    for f in faces:
        a = Vector(verts[f[0]])
        for i in range(1, len(f) - 1):
            b, c = Vector(verts[f[i]]), Vector(verts[f[i + 1]])
            vol += a.dot(b.cross(c)) / 6
    return vol


# ---------------------------------------------------------------- signs

def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def text_polys(text, h):
    """Flat letter polygons (local x right, y up) for `text` with cap height about h, centred."""
    cu = bpy.data.curves.new('sign_text', 'FONT')
    cu.body = text
    cu.size = h / 0.72          # Blender's font size is the em; capitals are about 0.72 em tall
    cu.align_x = 'CENTER'
    cu.align_y = 'CENTER'
    cu.resolution_u = 2         # low poly letters
    cu.fill_mode = 'FRONT'
    ob = bpy.data.objects.new('sign_text', cu)
    bpy.context.scene.collection.objects.link(ob)
    dg = bpy.context.evaluated_depsgraph_get()
    ev = ob.evaluated_get(dg)
    me = ev.to_mesh()
    bm = bmesh.new()
    bm.from_mesh(me)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    polys = [[(v.co.x, v.co.y) for v in f.verts] for f in bm.faces]
    bm.free()
    ev.to_mesh_clear()
    bpy.data.objects.remove(ob)
    bpy.data.curves.remove(cu)
    return polys


def arrow_poly(direction, size):
    """Arrow polygon pointing `direction` (reader's view), centred on 0, about size tall."""
    s = size
    up = [(-0.18 * s, -0.5 * s), (0.18 * s, -0.5 * s), (0.18 * s, 0.0), (0.42 * s, 0.0), (0.0, 0.5 * s), (-0.42 * s, 0.0), (-0.18 * s, 0.0)]
    rot = {'up': 0, 'left': 90, 'down': 180, 'right': -90}[direction]
    c, sn = math.cos(math.radians(rot)), math.sin(math.radians(rot))
    return [(x * c - y * sn, x * sn + y * c) for x, y in up]


def sign_geometry(sg):
    """(plate part or None, [(verts, faces, mat)]) for a sign, in the game frame."""
    n, t = sg['n'], sg['t']
    r = cross(t, n)
    c = sg['centre']
    h = sg['h']
    polys = text_polys(sg['text'], h)
    xs = [x for p in polys for x, _ in p] or [0.0]
    tw = max(xs) - min(xs)
    pieces = []
    shift = 0.0
    if sg['arrow']:
        gap, asz = 0.35 * h, 1.25 * h
        total = tw + gap + asz
        shift = -total / 2 + tw / 2          # text left, arrow right
        ax = shift + tw / 2 + gap + asz / 2
        pieces.append(('arrow', [[(ax + x, y) for x, y in arrow_poly(sg['arrow'], asz)]]))
    pieces.append(('text', [[(x + shift, y) for x, y in p] for p in polys]))
    off = 0.004 if sg['plate'] else 0.0

    def G(u, v):
        return tuple(c[i] + u * r[i] + v * t[i] + off * n[i] for i in range(3))
    out = []
    for kind, ps in pieces:
        verts, faces = [], []
        for p in ps:
            base = len(verts)
            verts += [G(u, v) for u, v in p]
            faces.append(tuple(range(base, base + len(p))))
        out.append((verts, faces, sg['mat']))
    plate = None
    if sg['plate']:
        w, ph = sg['plate']
        vs = []
        for sw in (-0.018, 0.0):
            for sv in (-1, 1):
                for su in (-1, 1):
                    vs.append(tuple(c[i] + su * w / 2 * r[i] + sv * ph / 2 * t[i] + sw * n[i] for i in range(3)))
        # index = sw*4 + sv*2 + su (bits)
        faces = [(4, 5, 7, 6), (0, 2, 3, 1), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
        plate = (vs, faces, sg['plate_mat'])
    return plate, out


# ---------------------------------------------------------------- build

def build_objects(mats):
    """Everything in one mesh object, one material slot per material: Bevy draws one mesh per
    material (the parts are unique and static, so merging beats instancing here)."""
    bm = bmesh.new()
    slots = []
    flipped = 0
    tris = 0

    def add(verts, faces, mk, closed=True):
        nonlocal flipped
        if closed and faces and len(faces) > 1 and signed_volume(verts, faces) < 0:
            faces = [tuple(reversed(f)) for f in faces]
            flipped += 1
        vs = [bm.verts.new(H.g2b(v)) for v in verts]
        m = mats[mk]
        if m not in slots:
            slots.append(m)
        for f in faces:
            try:
                face = bm.faces.new([vs[i] for i in f])
            except ValueError:
                continue
            face.material_index = slots.index(m)

    for p in L.PARTS:
        if p.get('collider_only'):
            continue
        if 'verts' in p:
            add(p['verts'], p['faces'], p['mat'])
        else:
            add(H.box_corners(p), H.BOX_FACES, p['mat'])
    for sg in L.SIGNS:
        plate, pieces = sign_geometry(sg)
        if plate:
            add(*plate)
        for verts, faces, mk in pieces:
            add(verts, faces, mk, closed=False)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0002)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    tris = len(bm.faces)
    me = bpy.data.meshes.new('starter_interior')
    bm.to_mesh(me)
    bm.free()
    for m in slots:
        me.materials.append(m)
    o = bpy.data.objects.new('starter_interior', me)
    bpy.context.scene.collection.objects.link(o)
    print(f'interior: {tris} triangles, {len(slots)} materials, {flipped} parts flipped to outward winding')
    if tris > 25000:
        problem(f'{tris} triangles (budget 25000)')
    return o, tris, len(slots)


def wrench_hook():
    """An empty where wrench.glb hangs: its model +Y out of the board (ship -x), its head (-Z) up."""
    e = bpy.data.objects.new('wrench_hook', None)
    bpy.context.scene.collection.objects.link(e)
    x, y, z = H.WRENCH_AT
    e.matrix_world = Matrix(((-1, 0, 0, 0), (0, 0, 1, 0), (0, 1, 0, 0), (0, 0, 0, 1)))
    e.location = H.g2b((x + 0.02, y, z))          # the model's origin: the item box's bottom, toward the wall
    return e


def extinguisher_hook():
    """An empty where extinguisher.glb hangs: upright, its handle (+Z) out of the wall (ship -x)."""
    e = bpy.data.objects.new('extinguisher_hook', None)
    bpy.context.scene.collection.objects.link(e)
    x, y, z = H.EXT_HOOK
    e.matrix_world = Matrix(((-1, 0, 0, 0), (0, -1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1)))
    e.location = H.g2b((x, y - 0.26, z))          # the model's origin: the item box's bottom
    return e


def export(obj, out):
    return palette.export([obj, wrench_hook(), extinguisher_hook()], out / 'interior.glb')


# ---------------------------------------------------------------- checks

def aa_faces(parts):
    """Faces of axis-aligned boxes: (axis, plane, (lo_u, lo_v), (hi_u, hi_v), name)."""
    out = []
    for p in parts:
        if 'verts' in p or p.get('rot', H.IDQ) != H.IDQ or not p.get('draw', True) or p.get('collider_only'):
            continue
        c, s = p['centre'], p['size']
        lo = [c[i] - s[i] / 2 for i in range(3)]
        hi = [c[i] + s[i] / 2 for i in range(3)]
        for ax in range(3):
            o = [i for i in range(3) if i != ax]
            for sgn, plane in ((-1, lo[ax]), (1, hi[ax])):
                out.append((ax * 2 + (sgn > 0), plane, (lo[o[0]], lo[o[1]]), (hi[o[0]], hi[o[1]]), p['name']))
    return out


def check_zfight():
    """Coplanar overlapping faces facing the same way (within 2 mm) between the dressing and the
    hull, and inside the dressing. Faces in contact back to back (a box standing on another) are hidden."""
    hull = aa_faces(H.PARTS)
    hits = 0

    def overlap(a, b):
        du = min(a[3][0], b[3][0]) - max(a[2][0], b[2][0])
        dv = min(a[3][1], b[3][1]) - max(a[2][1], b[2][1])
        return du > 0.005 and dv > 0.005

    def hidden(a):
        # A face turned toward a hull surface less than 1 cm away (a foot on the floor, a panel's back
        # on the wall) is never seen.
        ax, sgn = a[0] // 2, (1 if a[0] % 2 else -1)
        if a[0] == 2 and any(0.0 <= a[1] - deck <= 0.01 for deck in (H.MAIN, H.LOWER)):
            return True     # on a deck (the main floor is drawn as a prism, not a box)
        for b in hull:
            if b[0] // 2 == ax and b[0] != a[0] and -0.0005 <= (b[1] - a[1]) * sgn <= 0.01 and overlap(a, b):
                return True
        return False

    mine = [f for f in aa_faces(L.PARTS) if not hidden(f)]

    for a in mine:
        for b in hull:
            if a[0] == b[0] and abs(a[1] - b[1]) < 0.002 and overlap(a, b):
                hits += 1
                problem(f'z-fighting risk: {a[4]} and hull {b[4]} share the plane {"xyz"[a[0] // 2]} = {a[1]:.3f}')
    for i, a in enumerate(mine):
        for b in mine[i + 1:]:
            if a[4] != b[4] and a[0] == b[0] and abs(a[1] - b[1]) < 0.002 and overlap(a, b):
                hits += 1
                problem(f'z-fighting risk: {a[4]} and {b[4]} share the plane {"xyz"[a[0] // 2]} = {a[1]:.3f}')
    print(f'z-fighting: {hits} coplanar overlaps (dressing vs hull and inside the dressing)')


def check_colliders(man, geo):
    """Furniture colliders must not overlap the hull's floors/walls deeply nor sit on a route anchor."""
    from_hull = [b for b in geo['boxes'] if b['kind'] in ('floor', 'stair', 'wall', 'rail', 'glass')]
    for b in man['boxes']:
        c, s = b['centre'], b['size']
        lo = [c[i] - s[i] / 2 for i in range(3)]
        hi = [c[i] + s[i] / 2 for i in range(3)]
        spots = [n for n in geo['anchors'] if n.endswith('_use')]
        for name in ['mess', 'stair_top', 'stair_foot', 'cargo_bay', 'reactor_service', 'seat_stand', 'clamp'] + spots:
            a = geo['anchors'][name]['at']
            if all(lo[i] - 0.35 < a[i] + (0.9 if i == 1 else 0) < hi[i] + 0.35 for i in range(3)):
                problem(f'collider {b["name"]} within the walker radius of anchor {name}')
        for h in from_hull:
            if 'rot' in h:
                continue
            hc, hs = h['centre'], h['size']
            pen = [min(hi[i], hc[i] + hs[i] / 2) - max(lo[i], hc[i] - hs[i] / 2) for i in range(3)]
            if min(pen) > 0.05:
                problem(f'collider {b["name"]} sinks {min(pen):.2f} m into hull {h["name"]}')
    print(f'colliders: {len(man["boxes"])} furniture boxes, {len(man["lights"])} lights')


def check_lights(man, geo):
    """An unshadowed light reaches through walls: report how far its range pokes outside the cabin
    volumes (the outer skin is about 0.2-0.4 m outside them)."""
    vols = geo['volumes']
    for l in man['lights']:
        at, rng = l['at'], l['range']
        inside = any(all(v['min'][i] <= at[i] <= v['max'][i] for i in range(3)) for v in vols)
        if not inside:
            problem(f'light {l["name"]} is outside the cabin volumes')
        print(f'light {l["name"]}: {l["colour"]} {l["lumens"]:.0f} lm, range {rng} m, shadows {l["shadows"]}')


# ---------------------------------------------------------------- renders

def setup_scene(lowlight=False):
    sc = bpy.context.scene
    r = sc.render
    r.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = 24
    sc.cycles.use_denoising = True
    sc.cycles.max_bounces = 4
    r.resolution_x, r.resolution_y = 960, 540
    r.resolution_percentage = 100
    r.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'AgX'
    if sc.world is None:
        w = bpy.data.worlds.new('sky')
        w.use_nodes = True
        sc.world = w
    bg = sc.world.node_tree.nodes['Background']
    bg.inputs[0].default_value = (0.55, 0.65, 0.80, 1) if not lowlight else (0.10, 0.10, 0.18, 1)
    bg.inputs[1].default_value = 0.9 if not lowlight else 0.08
    sun = bpy.data.objects.get('sun')
    if sun is None:
        d = bpy.data.lights.new('sun', 'SUN')
        d.angle = 0.2
        sun = bpy.data.objects.new('sun', d)
        sc.collection.objects.link(sun)
        sun.rotation_euler = (math.radians(50), math.radians(-25), math.radians(-35))
    sun.data.energy = 3.5 if not lowlight else 0.05
    if lowlight:
        sun.data.color = (1.0, 0.55, 0.35)
    else:
        sun.data.color = (1.0, 1.0, 1.0)


def add_game_lights(man):
    """The game's point lights in Blender (review only). Bevy lumens -> Blender watts: lm / 683 * 1.6,
    a rough match so the renders and the game agree on which room is bright."""
    for l in man['lights']:
        d = bpy.data.lights.new('game_' + l['name'], 'POINT')
        d.energy = l['lumens'] / 683.0 * 1.6
        d.color = srgb((1.0, 0.70, 0.36)) if l['colour'] == 'warm' else srgb((0.85, 0.92, 1.0))
        d.shadow_soft_size = 0.3
        d.use_custom_distance = True
        d.cutoff_distance = l['range']
        o = bpy.data.objects.new('game_' + l['name'], d)
        bpy.context.scene.collection.objects.link(o)
        o.location = H.g2b(l['at'])


def camera(name, eye_g, target_g, lens=18, ortho=None, clip=None):
    d = bpy.data.cameras.new(name)
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    eye, tgt = Vector(H.g2b(eye_g)), Vector(H.g2b(target_g))
    o.location = eye
    o.rotation_euler = (tgt - eye).to_track_quat('-Z', 'Y').to_euler()
    d.lens = lens
    d.clip_start, d.clip_end = clip or (0.05, 500)
    if ortho:
        d.type = 'ORTHO'
        d.ortho_scale = ortho
    return o


def ground():
    me = bpy.data.meshes.new('ground')
    s = 80
    me.from_pydata([(-s, -s, -H.MAIN), (s, -s, -H.MAIN), (s, s, -H.MAIN), (-s, s, -H.MAIN)], [], [(0, 1, 2, 3)])
    m = bpy.data.materials.new('review_ground')
    m.diffuse_color = (*srgb((0.42, 0.40, 0.34)), 1)
    me.materials.append(m)
    o = bpy.data.objects.new('review_ground', me)
    bpy.context.scene.collection.objects.link(o)
    return o


EYE = 1.65


def views():
    """Route viewpoints at eye height (game frame), plus plans. 'low' renders the low-light copy too."""
    M, Lo = H.MAIN + EYE, H.LOWER + EYE
    return {
        'plan_main': dict(eye=(0.0, 40.0, 0.5), tgt=(0.0, 0.0, 0.5), ortho=36, clip=(40.0 - 6.75, 80)),
        'plan_lower': dict(eye=(0.0, 40.0, 0.5), tgt=(0.0, 0.0, 0.5), ortho=36, clip=(40.0 - 3.80, 80)),
        'apron_ramp': dict(eye=(0.8, 1.7, 22.0), tgt=(0.0, 2.6, 10.0), lens=22, low=True),
        'ramp_head': dict(eye=(0.0, Lo, 14.6), tgt=(0.5, 2.6, 4.0), lens=16, low=True),
        'sill_band': dict(eye=(-0.6, Lo, 11.0), tgt=(0.0, 1.0, 15.0), lens=18),
        'service_doorway': dict(eye=(0.3, Lo, 6.5), tgt=(0.0, 2.2, -1.0), lens=18, low=True),
        'reactor_service': dict(eye=(1.6, Lo, 3.2), tgt=(-0.5, 2.0, -1.5), lens=16),
        'stair_turn': dict(eye=(2.35, H.LOWER + 1.4 + EYE, 8.5), tgt=(1.0, 5.6, 2.0), lens=16, low=True),
        'gallery_aft': dict(eye=(2.35, M, 3.4), tgt=(-1.0, 3.0, 12.0), lens=16),
        'corridor_fwd': dict(eye=(1.6, M, 3.6), tgt=(-1.0, 5.4, -8.0), lens=16),
        'mess': dict(eye=(-2.4, M, -3.6), tgt=(-6.4, 5.0, -7.0), lens=16, low=True),
        'coffee': dict(eye=(-3.6, M, -4.6), tgt=(-6.0, 5.2, -3.0), lens=20),
        'bridge_route': dict(eye=(-0.8, M, -5.5), tgt=(0.0, 5.0, -14.0), lens=16, low=True),
        'bridge_back': dict(eye=(0.0, M, -12.6), tgt=(0.0, 5.2, -2.0), lens=16),
    }


def do_renders(rdir, man, only=None):
    rdir.mkdir(parents=True, exist_ok=True)
    hull = ROOT / 'content/ship/starter_trial/hull.glb'
    bpy.ops.import_scene.gltf(filepath=str(hull))
    g = ground()
    add_game_lights(man)
    for name, v in views().items():
        if only and name not in only:
            continue
        cam = camera(name, v['eye'], v['tgt'], v.get('lens', 18), v.get('ortho'), v.get('clip'))
        bpy.context.scene.camera = cam
        g.hide_render = name.startswith('plan')
        for low in ((False, True) if v.get('low') else (False,)):
            setup_scene(lowlight=low)
            path = rdir / (f'{name}_low.png' if low else f'{name}.png')
            bpy.context.scene.render.filepath = str(path)
            bpy.ops.render.render(write_still=True)
            print('render', path)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content/ship/starter_trial'))
    ap.add_argument('--renders', default=None)
    ap.add_argument('--views', default=None)
    ap.add_argument('--blend', default=None)
    ap.add_argument('--no-renders', action='store_true')
    a = ap.parse_args(argv)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    man = L.manifest()
    for line in L.check_layout():
        problem(line.removeprefix('PROBLEM: '))
    mats = make_materials()
    obj, tris, nmat = build_objects(mats)
    export(obj, out)
    (out / 'interior_colliders.json').write_text(json.dumps(man, indent=1) + '\n')
    print('wrote', out / 'interior_colliders.json')
    geo = json.loads((out / 'geometry.json').read_text())
    check_zfight()
    check_colliders(man, geo)
    check_lights(man, geo)
    print('report:', json.dumps({'triangles': tris, 'materials': nmat, 'colliders': len(man['boxes']), 'lights': len(man['lights']), 'signs': len(L.SIGNS)}))
    if a.renders and not a.no_renders:
        do_renders(Path(a.renders), man, a.views.split(',') if a.views else None)
    if a.blend:
        bpy.ops.wm.save_as_mainfile(filepath=a.blend)
    print(f'done: {len(PROBLEMS)} PROBLEM lines')


if __name__ == '__main__':      # controls.py imports the sign lettering
    main()
