"""Starter-ship hull (#366): headless Blender build, glTF export, collider manifest, checks, renders.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/hull.py -- \
      --out content/ship/starter_trial --renders <dir outside git> [--blend <file>] [--no-renders] [--compare <study.glb>]

Writes <out>/hull.glb (static structure and glass, Blender convention: bow +X, up +Z, origin at the
main-deck centre floor top; no node transforms) and <out>/geometry.json (colliders, volumes and anchors in
the game ship body frame, format in content/ship/starter_trial/README.md). The layout itself lives in
hull_layout.py, so the drawn floors and the collider floors are the same numbers.
Every check prints one line; real failures start with PROBLEM:.
"""
import argparse
import json
import math
import sys
import zlib
from pathlib import Path

import bpy
import bmesh
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as L
import glazing  # noqa: E402
import palette  # noqa: E402
import interior_layout  # noqa: E402  (furniture colliders, for the machines' standing spots)

ROOT = HERE.parents[1]
sys.stdout.reconfigure(line_buffering=True)   # check lines show up in logs while the renders run
PROBLEMS = []


def problem(msg):
    PROBLEMS.append(msg)
    print('PROBLEM:', msg)


def srgb(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


# Flat colours (sRGB); the game lights them itself.
MATS = {
    'hull': ((0.95, 0.50, 0.15), 0.55),     # the orange family of the game's hull
    'inner': ((0.56, 0.58, 0.58), 0.7),     # interior grey
    'floor': ((0.33, 0.30, 0.27), 0.9),     # warm mid grey nonslip
    'rib': ((0.86, 0.85, 0.78), 0.6),       # pale structural ribs and frames
    'accent': ((0.98, 0.78, 0.10), 0.5),    # yellow: mess window and portholes, rails, stripes
    'dark': ((0.18, 0.19, 0.21), 0.6),      # dark metal: keel, struts, vents
    'repair': ((0.35, 0.55, 0.52), 0.6),    # mismatched repair panels (faded teal)
    'stripe': ((0.98, 0.78, 0.10), 0.5),
    'stripe_dark': ((0.18, 0.19, 0.21), 0.6),
    'ochre': ((0.60, 0.47, 0.20), 0.6),     # bridge window frames: quieter than the helm
    'glass': ((0.55, 0.78, 0.85), 0.05),
    'glass_deck': ((0.55, 0.78, 0.85), 0.05),   # clearer: the pilot looks through it and the chin pane
}
ALPHA = {'glass': 0.25, 'glass_deck': 0.08}
MAT_ALIAS = {'stripe': 'accent', 'stripe_dark': 'dark'}


def make_materials():
    out = {}
    for key, (col, rough) in MATS.items():
        if key in MAT_ALIAS:
            continue
        name = 'starter_' + key
        m = bpy.data.materials.new(name)
        lin = srgb(col)
        m.use_nodes = True
        p = m.node_tree.nodes.get('Principled BSDF')
        p.inputs['Base Color'].default_value = (*lin, 1)
        p.inputs['Roughness'].default_value = rough
        p.inputs['Metallic'].default_value = 0.0
        if key in ALPHA:
            p.inputs['Alpha'].default_value = ALPHA[key]
            m.surface_render_method = 'BLENDED'
            m.use_backface_culling = True       # seen from outside only (`glazing.one_way`)
            m.diffuse_color = (*lin, ALPHA[key])
        else:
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


def part_mesh(p):
    if 'verts' in p:
        return p['verts'], p['faces']
    if not p['kind']:
        # Decoration grows by 2-6 mm (fixed per name), so its faces never lie in a structure face or in each
        # other's: coplanar faces render as black flicker in Cycles and as z-fighting in the game.
        g = 0.002 + 0.004 * (zlib.crc32(p['name'].encode()) % 100) / 100
        p = dict(p, size=tuple(v + 2 * g for v in p['size']))
    return L.box_corners(p), L.BOX_FACES


def build_objects(mats):
    """One object for the structure, one for the roof masses, one for the glass. No object transforms."""
    groups = {}
    flipped = 0
    for p in L.PARTS:
        if not p['draw']:
            continue
        verts, faces = part_mesh(p)
        closed = 'verts' not in p or p['name'] not in ('keel',)
        if closed and signed_volume(verts, faces) < 0:
            faces = [tuple(reversed(f)) for f in faces]
            flipped += 1
        # The gear moves (`gear.rs`): the pads as one, the struts shorten, fore and aft from another height.
        gear = p['name'].startswith('foot_') and not p['name'].endswith('_sleeve')
        key = 'glass' if p['mat'] == 'glass' else p['group']
        if gear:
            key = f"strut_{p['name'].split('_')[1]}" if p['name'].endswith('_strut') else 'pads'
        groups.setdefault(key, []).append((p, verts, faces))
    objs = {}
    names = {'main': 'starter_hull', 'roof': 'starter_hull_roof', 'glass': 'starter_hull_glass', 'pads': 'gear_pads', 'strut_fwd': 'gear_strut_fwd', 'strut_aft': 'gear_strut_aft'}
    for key, items in groups.items():
        slots = []
        bm = bmesh.new()
        for p, verts, faces in items:
            vs = [bm.verts.new(L.g2b(v)) for v in verts]
            fm = p.get('mats') or [p['mat']] * len(faces)
            for f, mk in zip(faces, fm):
                m = mats[mk]
                if m not in slots:
                    slots.append(m)
                try:
                    face = bm.faces.new([vs[i] for i in f])
                except ValueError:
                    continue
                face.material_index = slots.index(m)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0005)
        me = bpy.data.meshes.new(names[key])
        bm.to_mesh(me)
        bm.free()
        for m in slots:
            me.materials.append(m)
        o = bpy.data.objects.new(names[key], me)
        bpy.context.scene.collection.objects.link(o)
        objs[key] = o
    print(f'normals: {flipped} parts flipped to outward winding before the build')
    return objs


def export(objs, out):
    return palette.export(list(objs.values()), out / 'hull.glb')


# ---------------------------------------------------------------- collider ray casts (pure python)

def boxes_from_manifest(man):
    out = []
    for b in man['boxes']:
        q = tuple(b.get('rot', (0, 0, 0, 1)))
        qi = (-q[0], -q[1], -q[2], q[3])
        out.append((b, q, qi))
    return out


def ray_boxes(boxes, o, d, kinds=None, tmax=1e9):
    """First hit of a ray against the collider boxes: (t, box) or (None, None)."""
    best, hit = tmax, None
    for b, q, qi in boxes:
        if kinds and b['kind'] not in kinds:
            continue
        c = b['centre']
        lo = L.qrot(qi, (o[0] - c[0], o[1] - c[1], o[2] - c[2]))
        ld = L.qrot(qi, d)
        t0, t1 = -1e9, 1e9
        ok = True
        for i in range(3):
            h = b['size'][i] / 2
            if abs(ld[i]) < 1e-12:
                if abs(lo[i]) > h:
                    ok = False
                    break
            else:
                a, bb = (-h - lo[i]) / ld[i], (h - lo[i]) / ld[i]
                if a > bb:
                    a, bb = bb, a
                t0, t1 = max(t0, a), min(t1, bb)
                if t0 > t1:
                    ok = False
                    break
        if ok and t1 >= 0:
            t = max(t0, 0.0)
            if t < best:
                best, hit = t, b
    return (best, hit) if hit else (None, None)


def inside_any(boxes, pt, kinds=None, pad=0.0):
    for b, q, qi in boxes:
        if kinds and b['kind'] not in kinds:
            continue
        c = b['centre']
        lp = L.qrot(qi, (pt[0] - c[0], pt[1] - c[1], pt[2] - c[2]))
        if all(abs(lp[i]) <= b['size'][i] / 2 + pad for i in range(3)):
            return b
    return None


# ---------------------------------------------------------------- checks

def mesh_bvh(objs, with_glass=False):
    dg = bpy.context.evaluated_depsgraph_get()
    verts, polys = [], []
    for key, o in objs.items():
        if key == 'glass' and not with_glass:
            continue
        ev = o.evaluated_get(dg)
        me = ev.to_mesh()
        base = len(verts)
        verts += [o.matrix_world @ v.co for v in me.vertices]
        polys += [[base + i for i in p.vertices] for p in me.polygons]
        ev.to_mesh_clear()
    return BVHTree.FromPolygons(verts, polys)


def ray_mesh(bvh, o, d, dist=100.0):
    """Ray in the game frame against the Blender mesh."""
    ob = Vector(L.g2b(o))
    db = Vector(L.g2b((d[0], d[1] + L.MAIN, d[2])))   # direction: rotate only
    hit, nrm, idx, t = bvh.ray_cast(ob, db, dist)
    return t if hit is not None else None


def check(objs, man, glb):
    boxes = boxes_from_manifest(man)
    bvh = mesh_bvh(objs)
    bvh_g = mesh_bvh(objs, with_glass=True)
    report = {}
    # Mesh facts.
    tris = 0
    mins, maxs = [1e9] * 3, [-1e9] * 3
    dg = bpy.context.evaluated_depsgraph_get()
    for o in objs.values():
        me = o.evaluated_get(dg).to_mesh()
        me.calc_loop_triangles()
        tris += len(me.loop_triangles)
        for v in me.vertices:
            w = o.matrix_world @ v.co
            for i in range(3):
                mins[i], maxs[i] = min(mins[i], w[i]), max(maxs[i], w[i])
        o.evaluated_get(dg).to_mesh_clear()
    ext = [b - a for a, b in zip(mins, maxs)]
    print(f'mesh: {tris} triangles; Blender bounds x {mins[0]:.2f}..{maxs[0]:.2f} y {mins[1]:.2f}..{maxs[1]:.2f} z {mins[2]:.2f}..{maxs[2]:.2f} = {ext[0]:.2f} x {ext[1]:.2f} x {ext[2]:.2f} m')
    report['triangles'] = tris
    report['extent'] = [round(e, 2) for e in ext]
    if tris > 30000:
        problem(f'{tris} triangles, budget 30000')
    if abs(mins[2] + L.MAIN) > 0.02:
        problem(f'lowest vertex at Blender z {mins[2]:.3f}, support plane is {-L.MAIN}')
    # Re-import the glb: node transforms, materials.
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb))
    new = [o for o in bpy.data.objects if o not in before]
    mats = sorted({s.material.name for o in new if o.type == 'MESH' for s in o.material_slots if s.material})
    for o in new:
        m = o.matrix_world
        ident = all(abs(m[i][j] - (1.0 if i == j else 0.0)) < 1e-5 for i in range(4) for j in range(4))
        if not ident:
            problem(f'glb node {o.name} has a transform {o.matrix_world}')
    print(f'glb: {len(new)} nodes {[o.name for o in new]}, all transforms identity unless a PROBLEM says so; materials {mats}')
    report['materials'] = mats
    if not any('glass' in m for m in mats):
        problem('no glass material in the glb')
    for o in new:
        bpy.data.objects.remove(o)
    # Downward probe grid over every volume (colliders and mesh).
    holes, mismatch, n = [], [], 0
    for v in man['volumes']:
        lo, hi = v['min'], v['max']
        x = lo[0] + 0.17   # off the 0.05 m grid of the layout, so no probe runs down a box edge
        while x <= hi[0] - 0.2 + 1e-9:
            z = lo[2] + 0.17
            while z <= hi[2] - 0.2 + 1e-9:
                o = (x, hi[1] - 0.12, z)   # under the ceiling ribs
                if inside_any(boxes, o):
                    z += 0.25
                    continue
                if v['name'] == 'main_deck' and abs(x) > L.deck_half_width(z):
                    z += 0.25
                    continue     # behind the nose glass: in the volume, out of reach
                n += 1
                t, b = ray_boxes(boxes, o, (0, -1, 0))
                if t is None or o[1] - t < lo[1] - 0.05:
                    holes.append((v['name'], round(x, 2), round(z, 2)))
                elif b['kind'] in ('floor', 'stair'):
                    tm = ray_mesh(bvh_g, o, (0, -1, 0))     # the deck window is floor too
                    near_rail = tm is not None and tm < t and inside_any(boxes, (o[0], o[1] - tm, o[2]), kinds=('rail',), pad=0.12)
                    if (tm is None or abs(tm - t) > 0.02) and not near_rail:
                        mismatch.append((v['name'], round(x, 2), round(z, 2), round(o[1] - t, 3), None if tm is None else round(o[1] - tm, 3), b['name']))
                z += 0.25
            x += 0.25
    print(f'probe grid 0.25 m: {n} probes, {len(holes)} holes, {len(mismatch)} collider/mesh floor mismatches > 2 cm')
    for h in holes[:20]:
        problem(f'hole in volume {h[0]} at x {h[1]} z {h[2]}')
    for m in mismatch[:20]:
        problem(f'floor mismatch in {m[0]} at x {m[1]} z {m[2]}: collider top {m[3]}, mesh {m[4]} ({m[5]})')
    report['probes'] = n
    # Stair.
    rise, run, ang = L.stair_geometry()
    deg = math.degrees(ang)
    print(f'stair: rise {rise:.2f} m over run {run:.2f} m = {deg:.1f} deg, slab length {math.hypot(rise, run):.2f} m')
    report['stair_deg'] = round(deg, 1)
    if deg > 30:
        problem(f'stair {deg:.1f} deg > 30')
    widths, heads = [], []
    for z in [L.MAIN_AFT + 0.3 + i * (run - 0.6) / 6 for i in range(7)]:
        ys = L.stair_top_y(z)
        for h in (0.3, 1.0, 1.7):
            o = (sum(L.STAIR_X) / 2, ys + h, z)
            tl, _ = ray_boxes(boxes, o, (-1, 0, 0))
            tr, _ = ray_boxes(boxes, o, (1, 0, 0))
            widths.append((tl or 99) + (tr or 99))
        for x in (L.STAIR_X[0] + 0.2, sum(L.STAIR_X) / 2, L.STAIR_X[1] - 0.2):
            o = (x, ys + 0.05, z)
            tb, _ = ray_boxes(boxes, o, (0, 1, 0))
            tm = ray_mesh(bvh, o, (0, 1, 0))
            heads.append(min(tb or 99, tm or 99) + 0.05)
    report['stair_width'] = round(min(widths), 2)
    report['stair_head'] = round(min(heads), 2)
    print(f'stair: clear width min {min(widths):.2f} m (rail to wall, 0.3/1.0/1.7 m over the tread), head clearance min {min(heads):.2f} m')
    if min(widths) < 2.4 - 1e-6:
        problem(f'stair clear width {min(widths):.2f} < 2.4')
    if min(heads) < 2.1:
        problem(f'stair head clearance {min(heads):.2f} < 2.1')
    # Openings: clear width (horizontal rays both ways) and height.
    def opening(name, o, axis, up_from):
        dirs = {'x': ((-1, 0, 0), (1, 0, 0)), 'z': ((0, 0, -1), (0, 0, 1))}[axis]
        ws = []
        for h in (0.1, 1.0, 1.9):
            p = (o[0], up_from + h, o[2])
            a, _ = ray_boxes(boxes, p, dirs[0])
            b, _ = ray_boxes(boxes, p, dirs[1])
            am, bm_ = ray_mesh(bvh, p, dirs[0]), ray_mesh(bvh, p, dirs[1])
            ws.append(min((a or 99), (am or 99)) + min((b or 99), (bm_ or 99)))
        p = (o[0], up_from + 0.05, o[2])
        hb, _ = ray_boxes(boxes, p, (0, 1, 0))
        hm = ray_mesh(bvh, p, (0, 1, 0))
        ht = min(hb or 99, hm or 99) + 0.05
        w = min(ws)
        passing = 'two pass (2 x 0.7 m)' if w >= 1.4 else 'single file'
        print(f'opening {name}: clear width {w:.2f} m, height {ht:.2f} m, {passing}')
        report['open_' + name] = [round(w, 2), round(ht, 2)]
        return w, ht
    w, h = opening('service_door', (0, 0, L.BULK), 'x', L.LOWER)
    if w < L.DOOR_W - 0.02 or h < L.DOOR_H - 0.02:
        problem(f'service doorway {w:.2f} x {h:.2f} < {L.DOOR_W} x {L.DOOR_H}')
    w, h = opening('stern', (0, 0, (L.STERN + L.STERN_OUT) / 2), 'x', L.LOWER)
    if w < L.RAMP_W + 0.1 or h < L.RAMP_LEN:
        problem(f'stern opening {w:.2f} x {h:.2f} too small for the ramp leaf {L.RAMP_W} x {L.RAMP_LEN}')
    w, h = opening('bridge_portal', (0, 0, L.BRIDGE_AFT - 0.1), 'x', L.MAIN)
    opening('mess_opening', (-L.HW - 0.1, 0, -5.5), 'z', L.MAIN)
    opening('gallery_stair_top', (sum(L.STAIR_X) / 2, 0, L.MAIN_AFT - 0.3), 'x', L.MAIN)
    opening('corridor_lab_door', (0, 0, 0.8), 'x', L.MAIN)
    # Ramp: the lowered leaf top reaches the ground, the swing is clear.
    a = math.radians(man['anchors']['ramp_lowered_deg']['at'][0])
    hinge = man['anchors']['ramp_hinge']
    wid, ln, th = hinge['size']
    end_y = hinge['at'][1] - ln * math.sin(a)
    print(f'ramp: {wid} x {ln} m, lowered {math.degrees(a):.2f} deg, top face ends at y {end_y:.3f} (ground 0), run {ln * math.cos(a):.2f} m')
    if abs(end_y) > 0.02:
        problem(f'lowered ramp ends {end_y:.3f} m off the ground')
    hz = hinge['at'][2]
    clash = set()
    for k in range(0, 91, 5):   # leaf angle from up (0) to lowered
        phi = math.radians(k / 90 * (90 + math.degrees(a)))
        for s in (0.1, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, ln - 0.02):
            for xx in (-wid / 2 + 0.05, 0, wid / 2 - 0.05):
                p = (xx, hinge['at'][1] + s * math.cos(phi) + 0.02, hz + s * math.sin(phi) + 0.02)
                b = inside_any(boxes, p)
                if b:
                    clash.add(b['name'])
    if clash:
        problem(f'ramp swing clashes with {sorted(clash)}')
    else:
        print('ramp: swing from closed to lowered clear of every collider')
    check_shaft(boxes, man)
    check_aims(boxes, man)
    check_wrench(man)
    # Anchors on floors, ground anchors free.
    for name, an in man['anchors'].items():
        at = an['at']
        if name == 'ramp_lowered_deg' or name in L.MACHINE_ANCHORS:
            continue        # a machine's origin is on the machine; its `_use` spot is checked
        if name.startswith('window') or name.startswith('door_') or name in ('ramp_control_inside', 'handhold_stair', 'airlock_inactive', 'ramp_hinge', 'bridge_portal', 'pilot_eye'):
            continue
        if name == 'ramp_control_outside':
            # Hull-mounted (#376): its back on the plating 0.12 m behind the face, clear of the leaf.
            f = an['forward']
            t, b = ray_boxes(boxes, tuple(at), (-f[0], -f[1], -f[2]))
            if t is None or abs(t - 0.12) > 0.03:
                problem(f'anchor {name} {at} not 0.12 m off the plating (hit {None if b is None else b["name"]} at {t})')
            elif abs(at[0]) - 0.17 < L.RAMP_W / 2 + 0.2:
                problem(f'anchor {name} {at} inside the ramp leaf sweep')
            else:
                print(f'anchor {name}: on {b["name"]}, {t:.2f} m off, clear of the ramp sweep')
            continue
        if at[1] == 0.0:
            b = inside_any(boxes, (at[0], 0.9, at[2]), pad=0.35)
            if b:
                problem(f'ground anchor {name} {at} inside collider {b["name"]}')
            continue
        o = (at[0], at[1] + 0.5, at[2])
        t, b = ray_boxes(boxes, o, (0, -1, 0))
        if t is None or abs(o[1] - t - at[1]) > 0.02 or b['kind'] not in ('floor', 'stair'):
            problem(f'anchor {name} {at} not on a floor (hit {None if b is None else b["name"]} at {None if t is None else o[1] - t})')
        else:
            free = inside_any(boxes, (at[0], at[1] + 0.9, at[2]), pad=0.3)
            print(f'anchor {name}: on {b["name"]}' + (f', but within 0.3 m of {free["name"]}' if free else ''))
    # Seat: 1 m free around (except the console ahead).
    s = man['anchors']['seat']['at']
    near = []
    for dx in (-1.0, 0, 1.0):
        for dz in (-1.0, 0, 1.0):
            b = inside_any(boxes, (s[0] + dx, s[1] + 0.5, s[2] + dz))
            if b and not b['name'].startswith('helm_console'):
                near.append(b['name'])
    if near:
        problem(f'seat surroundings blocked by {near}')
    # Deck areas (walkable collider floor inside the volumes).
    areas = {}
    for v in man['volumes']:
        lo, hi = v['min'], v['max']
        cnt = 0
        for i in range(int((hi[0] - lo[0]) / 0.1)):
            for j in range(int((hi[2] - lo[2]) / 0.1)):
                x, z = lo[0] + 0.05 + i * 0.1, lo[2] + 0.05 + j * 0.1
                t, b = ray_boxes(boxes, (x, lo[1] + 0.35, z), (0, -1, 0), tmax=0.1)
                if b and b['kind'] in ('floor', 'stair') and not inside_any(boxes, (x, lo[1] + 1.2, z)):
                    cnt += 1
        areas[v['name']] = round(cnt * 0.01, 1)
    print(f'walkable floor per volume (m2, floor level only, overlaps counted twice): {areas}')
    report['areas'] = areas
    return report


def check_aims(boxes, man):
    """Every control's aim point is outside all colliders (but its own thin control) and in plain
    sight of a player standing on its spot: eye 1.65, within 2.2 m."""
    solid = boxes + boxes_from_manifest({'boxes': interior_layout.manifest()['boxes']})
    aims = {name: (use, own) for name, (_, _, use, own) in L.AIMS.items()}
    aims['extinguisher_hook'] = ('extinguisher_use', ())
    aims.update({f'canister_{i + 1}': ('canister_use', ()) for i in range(len(L.SLOTS))})
    for name, (use, own) in aims.items():
        at, spot = man['anchors'][name]['at'], man['anchors'][use]['at']
        others = [b for b in solid if b[0]['name'] not in own]
        eye = (spot[0], spot[1] + 1.65, spot[2])
        d = [at[i] - eye[i] for i in range(3)]
        dist = math.hypot(*d)
        inside = inside_any(others, at, pad=0.005)
        t, b = ray_boxes(others, eye, [c / dist for c in d], tmax=dist)
        if inside:
            problem(f'aim {name} {at} is inside collider {inside["name"]}')
        elif b:
            problem(f'aim {name} is hidden from {use} by {b["name"]} at {t:.2f} of {dist:.2f} m')
        elif dist > 2.2:
            problem(f'aim {name} is {dist:.2f} m from {use}')
        else:
            print(f'aim {name}: in sight of {use}, {dist:.2f} m')


def check_wrench(man):
    """The fire must not cut off its remedy (#395), and F must not be a guess. Fire: the hold patch of
    fire_core::hold (deck x -3.6..-0.6, z 4.1..8.1) hurts 0.4 m beyond. F: grab.json, hand_range 2 m
    from the eye, cone half angle 25 deg."""
    a = {k: man['anchors'][k]['at'] for k in ('wrench_hook', 'wrench_hook_use', 'extinguisher_hook', 'extinguisher_use')}
    x, _, z = a['wrench_hook_use']
    if x < -0.1 or (-4.0 <= x <= -0.2 and 3.7 <= z <= 8.5):
        problem(f'wrench_hook_use ({x}, {z}) is in the hold fire or left of x -0.1')
    for mine, use, other in (('wrench_hook', 'wrench_hook_use', 'extinguisher_hook'), ('extinguisher_hook', 'extinguisher_use', 'wrench_hook')):
        eye = (a[use][0], a[use][1] + 1.65, a[use][2])
        u, v = ([a[n][i] - eye[i] for i in range(3)] for n in (mine, other))
        angle = math.degrees(math.acos(sum(p * q for p, q in zip(u, v)) / (math.hypot(*u) * math.hypot(*v))))
        if angle <= 25.0 or math.hypot(*u) > 2.0:
            problem(f'F on {mine} from {use}: {other} only {angle:.0f} deg off, {math.hypot(*u):.2f} m')
        else:
            print(f'F on {mine} from {use}: {math.hypot(*u):.2f} m, {other} {angle:.0f} deg off')


def floor_survey(boxes, man):
    """The game's hull test (starter_ship::hull::survey, floor part) on the manifest: every probe
    point of every volume has something under it, at the deck or above."""
    faults = []
    for v in man['volumes']:
        lo, hi = v['min'], v['max']
        deck = lo[1] + L.VOL_DROP
        x = lo[0] + 0.4
        while x <= hi[0] - 0.4 + 1e-9:
            z = lo[2] + 0.4
            while z <= hi[2] - 0.4 + 1e-9:
                t, _ = ray_boxes(boxes, (x, deck + 1.0, z), (0, -1, 0), tmax=deck + 1.5)
                if t is None or deck + 1.0 - t < deck - 0.08:
                    faults.append((v['name'], round(x, 2), round(z, 2)))
                z += 0.5
            x += 0.5
    return faults


def check_shaft(boxes, man):
    """The opening over the reactor (#393): railed all round, no walkable floor inside, a lane of at
    least 1.4 m on both sides, and every machine's standing spot free for a walker."""
    holes = floor_survey(boxes, man)
    for h in holes[:12]:
        problem(f'game floor survey: no floor in {h[0]} at x {h[1]} z {h[2]}')
    lanes = []
    for s in (-1, 1):
        start = L.OPEN_X + L.RAIL_OUT + 0.05          # outer face of the rail colliders
        widths = []
        for z in [L.OPEN_Z[0] + 0.05 + i * (L.OPEN_Z[1] - L.OPEN_Z[0] - 0.1) / 8 for i in range(9)]:
            for h in (0.3, 1.0, 1.8):
                t, _ = ray_boxes(boxes, (s * start, L.MAIN + h, z), (s, 0, 0))
                widths.append(t if t is not None else 99.0)
        lanes.append(round(min(widths), 2))
    print(f'shaft: {len(holes)} floor survey faults; lanes beside the railing port {lanes[0]} m, starboard {lanes[1]} m')
    if min(lanes) < 1.4:
        problem(f'lane beside the railing {min(lanes)} m < 1.4')
    # Railing: from inside the shaft every direction meets a rail collider at walking height.
    open_dirs = []
    cx, cz = L.REACTOR_AT[0], sum(L.OPEN_Z) / 2
    for k in range(72):
        a = math.radians(5 * k + 1.3)
        t, _ = ray_boxes(boxes, (cx, L.MAIN + 0.5, cz), (math.sin(a), 0, math.cos(a)), kinds=('rail',))
        if t is None or t > 2.2:
            open_dirs.append(5 * k)
    walk_in = [(round(x, 2), round(z, 2)) for x in [-1.2 + 0.1 * i for i in range(25)] for z in [-1.0 + 0.1 * j for j in range(26)]
               if L.in_opening(x, z, -0.05) and ray_boxes(boxes, (x, L.MAIN + 0.5, z), (0, -1, 0), kinds=('floor',), tmax=0.6)[0] is not None]
    print(f'shaft: railing gaps at {open_dirs} deg, walkable floor points inside the opening {len(walk_in)}')
    if open_dirs:
        problem(f'the railing is open at {open_dirs} degrees')
    if walk_in:
        problem(f'walkable floor reaches into the opening at {walk_in[:6]}')
    # Standing spots: on a floor, a walker's cylinder (r 0.35, 1.8 m) free of hull and furniture.
    solid = boxes + boxes_from_manifest({'boxes': interior_layout.manifest()['boxes']})
    for name, an in man['anchors'].items():
        if not (name.endswith('_use') or name == 'reactor_service'):
            continue
        x, y, z = an['at']
        t, b = ray_boxes(boxes, (x, y + 0.5, z), (0, -1, 0))
        if t is None or abs(y + 0.5 - t - y) > 0.02 or b['kind'] != 'floor':
            problem(f'spot {name} {an["at"]} is not on a floor')
        hits = set()
        for h in (0.05, 0.45, 0.9, 1.35, 1.8):
            for r in (0.0, 0.18, 0.35):
                for k in range(16):
                    a = math.radians(22.5 * k)
                    hit = inside_any(solid, (x + r * math.sin(a), y + h, z + r * math.cos(a)))
                    if hit and hit['kind'] != 'floor':
                        hits.add(hit['name'])
        if hits:
            problem(f'spot {name} is not free for a walker: {sorted(hits)}')
        else:
            print(f'spot {name}: on a floor, free for a walker')


# ---------------------------------------------------------------- renders

def setup_render(scene, res=(960, 540)):
    """Cycles on the CPU: the NAS has no GPU, so Workbench and Eevee cannot open a context."""
    r = scene.render
    r.engine = 'CYCLES'
    scene.cycles.device = 'CPU'
    scene.cycles.samples = 16
    scene.cycles.use_denoising = True
    scene.cycles.max_bounces = 4
    r.resolution_x, r.resolution_y = res
    r.resolution_percentage = 100
    r.image_settings.file_format = 'PNG'
    scene.view_settings.view_transform = 'AgX'
    if scene.world is None:
        w = bpy.data.worlds.new('sky')
        w.use_nodes = True
        bg = w.node_tree.nodes['Background']
        bg.inputs[0].default_value = (0.55, 0.65, 0.80, 1)
        bg.inputs[1].default_value = 0.9
        scene.world = w
        d = bpy.data.lights.new('sun', 'SUN')
        d.energy = 3.5
        d.angle = 0.2
        o = bpy.data.objects.new('sun', d)
        scene.collection.objects.link(o)
        o.rotation_euler = (math.radians(50), math.radians(-25), math.radians(-35))
        # Review-only cabin lamps (not exported): the game lights the cabin itself.
        for g in [(0, 6.6, -11.0), (0, 6.6, -5.0), (-5.0, 6.6, -5.5), (0, 6.6, 1.0), (0, 6.6, 7.0), (0, 6.6, 12.0),
                  (0, 3.6, 0.5), (-2.0, 3.6, 8.0), (2.0, 3.6, 12.0)]:
            ld = bpy.data.lights.new('cabin_lamp', 'POINT')
            ld.energy = 250
            ld.shadow_soft_size = 0.5
            lo = bpy.data.objects.new('cabin_lamp', ld)
            scene.collection.objects.link(lo)
            lo.location = L.g2b(g)


def camera(name, eye_g, target_g, lens=24, ortho=None, clip=None):
    d = bpy.data.cameras.new(name)
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    eye, tgt = Vector(L.g2b(eye_g)), Vector(L.g2b(target_g))
    o.location = eye
    o.rotation_euler = (tgt - eye).to_track_quat('-Z', 'Y').to_euler()
    d.lens = lens
    d.clip_start, d.clip_end = clip or (0.05, 500)
    if ortho:
        d.type = 'ORTHO'
        d.ortho_scale = ortho
    return o


def render(cam, path, res=(960, 540)):
    sc = bpy.context.scene
    setup_render(sc, res)
    sc.camera = cam
    sc.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print('render', path)


def ground():
    me = bpy.data.meshes.new('ground')
    s = 80
    me.from_pydata([(-s, -s, -L.MAIN), (s, -s, -L.MAIN), (s, s, -L.MAIN), (-s, s, -L.MAIN)], [], [(0, 1, 2, 3)])
    m = bpy.data.materials.new('review_ground')
    m.diffuse_color = (*srgb((0.42, 0.40, 0.34)), 1)
    me.materials.append(m)
    o = bpy.data.objects.new('review_ground', me)
    bpy.context.scene.collection.objects.link(o)
    return o


def views():
    """Review cameras (game frame). Same list for the study comparison."""
    cx = 0.0
    return {
        'plan_main': dict(eye=(cx, 40.0, 0.5), tgt=(cx, 0.0, 0.5), ortho=36, clip=(40.0 - 6.75, 80)),
        'plan_lower': dict(eye=(cx, 40.0, 0.5), tgt=(cx, 0.0, 0.5), ortho=36, clip=(40.0 - 3.80, 80)),
        'section_side': dict(eye=(-40.0, 4.0, 0.5), tgt=(0.0, 4.0, 0.5), ortho=36, clip=(40.0, 90)),
        'exterior_apron': dict(eye=(7.0, 1.7, 31.0), tgt=(0.0, 4.0, 0.0), lens=24),
        'exterior_bow': dict(eye=(-16.0, 1.7, -28.0), tgt=(0.0, 4.5, 0.0), lens=24),
        'stern_opening': dict(eye=(0.6, 1.7, 24.0), tgt=(0.0, 2.8, 12.0), lens=24),
        'top_three_quarter': dict(eye=(26.0, 22.0, 26.0), tgt=(0.0, 3.0, 0.0), lens=30),
        'cutaway_three_quarter': dict(eye=(20.0, 24.0, 22.0), tgt=(0.0, 2.5, 0.5), lens=30),
        'cargo_from_ramp': dict(eye=(-0.5, 2.9, 15.5), tgt=(0.8, 3.0, 4.0), lens=18),
        'stair_from_foot': dict(eye=(-1.5, 2.9, 12.5), tgt=(2.4, 4.6, 4.6), lens=18),
        'gallery_from_stair_top': dict(eye=(2.3, 5.8, 3.6), tgt=(-1.5, 3.0, 11.0), lens=18),
        'main_deck_forward': dict(eye=(1.0, 5.8, 3.8), tgt=(0.0, 5.3, -14.0), lens=18),
        'mess': dict(eye=(1.8, 5.8, -3.0), tgt=(-6.6, 5.2, -6.0), lens=18),
        'bridge_seat': dict(eye=(0.0, 5.3, -11.4), tgt=(0.0, 4.3, -20.0), lens=18),
        'reactor_service': dict(eye=(-1.8, 2.9, 12.0), tgt=(0.0, 2.2, 0.0), lens=20),
    }


CUTS = {   # view -> (point, normal) in Blender coordinates; the side the normal points to is removed
    'plan_main': ((0, 0, 6.75 - L.MAIN), (0, 0, 1)),
    'plan_lower': ((0, 0, 3.75 - L.MAIN), (0, 0, 1)),
    'section_side': ((0, 0.0, 0), (0, 1, 0)),      # keep game x > 0 (starboard: the stair side)
    'cutaway_three_quarter': ((0, 0, 6.75 - L.MAIN), (0, 0, 1)),
}


def render_cut(meshes, name, cam, path):
    """Render bisected copies of the meshes: plans and sections see the cut, the sun still lights them."""
    co, no = CUTS[name]
    dg = bpy.context.evaluated_depsgraph_get()
    copies = []
    for o in meshes:
        if o.type != 'MESH' or o.hide_render:
            continue
        me = bpy.data.meshes.new_from_object(o.evaluated_get(dg))
        bm = bmesh.new()
        bm.from_mesh(me)
        bm.transform(o.matrix_world)
        bmesh.ops.bisect_plane(bm, geom=list(bm.verts) + list(bm.edges) + list(bm.faces), dist=1e-5,
                               plane_co=co, plane_no=no, clear_outer=True)
        bm.to_mesh(me)
        bm.free()
        c = bpy.data.objects.new('cut ' + o.name, me)
        bpy.context.scene.collection.objects.link(c)
        copies.append(c)
    hidden = [o for o in meshes if not o.hide_render]
    for o in hidden:
        o.hide_render = True
    render(cam, path)
    for o in hidden:
        o.hide_render = False
    for c in copies:
        bpy.data.objects.remove(c)


def do_renders(objs, rdir, compare=None):
    rdir.mkdir(parents=True, exist_ok=True)
    g = ground()
    cams = {}
    for name, v in views().items():
        cams[name] = camera(name, v['eye'], v['tgt'], v.get('lens', 24), v.get('ortho'), v.get('clip'))
        cams[name].data.clip_start = 0.05
    ours = list(objs.values())
    g.hide_render = True
    for name in CUTS:
        render_cut(ours, name, cams[name], rdir / f'{name}.png')
    g.hide_render = False
    for name in views():
        if name not in CUTS:
            render(cams[name], rdir / f'{name}.png')
    render(cams['exterior_apron'], rdir / 'preview.png', res=(480, 270))
    if compare and Path(compare).exists():
        for o in ours:
            o.hide_render = True
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(compare))
        # Same convention as ours (bow +X, up +Z, main deck at z 0): no offset, the decks line up.
        study = [o for o in bpy.data.objects if o not in before]
        names = ('exterior_apron', 'top_three_quarter', 'stern_opening', 'plan_main', 'plan_lower', 'section_side', 'cutaway_three_quarter')
        for name in names:
            if name in CUTS:
                g.hide_render = True
                render_cut(study, name, cams[name], rdir / f'study_{name}.png')
                g.hide_render = False
            else:
                render(cams[name], rdir / f'study_{name}.png')
        for o in study:
            o.hide_render = True
        for o in ours:
            o.hide_render = False
        for name in names:
            side_by_side(rdir / f'study_{name}.png', rdir / f'{name}.png', rdir / f'compare_{name}.png')


def side_by_side(a, b, out):
    ia, ib = bpy.data.images.load(str(a)), bpy.data.images.load(str(b))
    w, h = ia.size
    pa, pb = list(ia.pixels), list(ib.pixels)
    img = bpy.data.images.new('cmp', 2 * w, h)
    px = [0.0] * (2 * w * h * 4)
    for y in range(h):
        px[(y * 2 * w) * 4:(y * 2 * w + w) * 4] = pa[y * w * 4:(y + 1) * w * 4]
        px[(y * 2 * w + w) * 4:(y * 2 * w + 2 * w) * 4] = pb[y * w * 4:(y + 1) * w * 4]
    img.pixels = px
    img.filepath_raw = str(out)
    img.file_format = 'PNG'
    img.save()
    print('compare', out, '(left: study revision 4, right: starter ship)')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content/ship/starter_trial'))
    ap.add_argument('--renders', default=None)
    ap.add_argument('--blend', default=None)
    ap.add_argument('--compare', default=str(ROOT / 'content/ship/starting-ship-study.glb'))
    ap.add_argument('--no-renders', action='store_true')
    a = ap.parse_args(argv)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    man = L.manifest()
    mats = make_materials()
    objs = build_objects(mats)
    glazing.glaze(objs, mats)
    print(f'seated view: {glazing.clear_view(objs) * 100:.1f} % clear of the hull')
    glb = export(objs, out)
    (out / 'geometry.json').write_text(json.dumps(man, indent=1) + '\n')
    print('wrote', out / 'geometry.json', f'({len(man["boxes"])} boxes, {len(man["volumes"])} volumes, {len(man["anchors"])} anchors)')
    rep = check(objs, man, glb)
    print('report:', json.dumps(rep))
    if a.renders and not a.no_renders:
        do_renders(objs, Path(a.renders), a.compare)
        if a.blend is None:
            a.blend = str(Path(a.renders) / 'starter_hull.blend')
    if a.blend:
        bpy.ops.wm.save_as_mainfile(filepath=a.blend)
    print(f'done: {len(PROBLEMS)} PROBLEM lines')


if __name__ == '__main__':      # coffee_machine.py imports the collider helpers
    main()
