"""Review renders and model stats of the starter ship's service space (#393): the exported .glb files
together, from a fixed camera list, so before and after compare one to one.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- \
      --renders <dir outside git> [--content content/ship/starter_trial] [--views a,b] [--states] [--damaged] [--stats]

It imports what is there: hull.glb and interior.glb as they are, the machine models (if present) at
their anchors from geometry.json, the reactor running. Lights are the game's from
interior_colliders.json plus a shadowless fill, so nothing is pure black. Cycles lets emissive
surfaces light their surroundings, the game does not: judge brightness on the lit surfaces themselves.
`--states` renders the reactor states (poses and glow from mx03.STATES) from the corridor,
`--damaged` one view of the damaged junction box. Nothing here is exported.
"""
import argparse
import json
import math
import struct
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402

ROOT = HERE.parents[1]
MACHINES = ('reactor', 'coolant_pump', 'junction_box_1')   # <name>.glb at anchor <name>
GLBS = ('hull', 'interior', 'door', *MACHINES)                                       # listed by --stats
EYE = 1.65
COLD = {}                 # the reactor's exported pose, once load_scene has set it running
M, L = H.MAIN + EYE, H.LOWER + EYE

VIEWS = {
    'corridor_aft': dict(eye=(-0.6, M, -6.0), tgt=(0.0, 4.9, 1.5), lens=22),
    'stair_top': dict(eye=(2.35, M, 4.3), tgt=(0.0, 5.0, -3.0), lens=18),
    'over_rail': dict(eye=(1.9, M, 2.2), tgt=(0.0, 2.5, 0.2), lens=18),
    'service_door': dict(eye=(0.2, L, 4.9), tgt=(0.0, 2.6, 0.0), lens=18),
    'console': dict(eye=(0.0, H.LOWER + 1.7, 2.78), tgt=(0.0, 2.67, 1.68), lens=15.6),
    'start_stand': dict(eye=(-2.4, L, 0.75), tgt=(-1.45, 2.25, 0.2), lens=18),
    'cells': dict(eye=(2.35, L, 1.05), tgt=(1.6, 2.2, 0.2), lens=18),
    'junction_box': dict(eye=(-1.2, L, 8.2), tgt=(-2.4, 2.1, 4.1), lens=22),
    'door_from_stair_foot': dict(eye=(1.6, L, 10.8), tgt=(-0.6, 2.2, 4.1), lens=22),
    # Two more: from the stair foot the balustrade hides the door's starboard side, and the cable ends.
    'door_from_bay': dict(eye=(-0.4, L, 7.6), tgt=(0.2, 2.3, 4.1), lens=22),
    'stern_power': dict(eye=(0.6, L, 9.0), tgt=(-0.6, 3.6, 14.0), lens=18),
    'side_port': dict(eye=(-3.1, M, 0.2), tgt=(0.0, 4.55, 0.2), lens=26),
    'side_stbd': dict(eye=(3.1, M, 0.2), tgt=(0.0, 4.55, 0.2), lens=26),
    'plan_main': dict(eye=(0.0, 40.0, -0.5), tgt=(0.0, 0.0, -0.5), ortho=22.0, cut='main'),
    'plan_lower': dict(eye=(0.0, 40.0, 2.5), tgt=(0.0, 0.0, 2.5), ortho=20.0, cut='lower'),
    'section_side': dict(eye=(-30.0, 4.0, 1.0), tgt=(0.0, 4.0, 1.0), ortho=12.0, cut='side'),
    'section_cross': dict(eye=(0.0, 4.0, 30.0), tgt=(0.0, 4.0, 0.0), ortho=9.6, cut='cross'),
}
# Bisect planes in the model frame (bow +X, port +Y, z 0 = main deck): (point, normal of the removed side).
CUTS = {
    'main': ((0, 0, 6.70 - H.MAIN), (0, 0, 1)),
    'lower': ((0, 0, 3.55 - H.MAIN), (0, 0, 1)),
    'side': ((0, 0, 0), (0, 1, 0)),                 # keep starboard: seen from port
    'cross': ((-0.2, 0, 0), (-1, 0, 0)),            # keep everything forward of the reactor axis
}


# ---------------------------------------------------------------- stats (reads the .glb itself)

def glb_json(path):
    data = path.read_bytes()
    length = struct.unpack_from('<I', data, 12)[0]
    return json.loads(data[20:20 + length])


def stats(content):
    print(f'{"glb":<20}{"triangles":>10}{"materials":>11}{"nodes":>7}{"primitives":>12}')
    total = [0, 0, 0, 0]
    for name in GLBS:
        path = content / f'{name}.glb'
        if not path.exists():
            continue
        g = glb_json(path)
        tris = prims = 0
        # Per node, not per mesh: a shared mesh is drawn once for every node that uses it.
        for node in g.get('nodes', []):
            if 'mesh' not in node:
                continue
            for p in g['meshes'][node['mesh']]['primitives']:
                acc = p['indices'] if 'indices' in p else p['attributes']['POSITION']
                tris += g['accessors'][acc]['count'] // 3
                prims += 1
        row = [tris, len(g.get('materials', [])), len(g.get('nodes', [])), prims]
        total = [a + b for a, b in zip(total, row)]
        print(f'{name:<20}{row[0]:>10}{row[1]:>11}{row[2]:>7}{row[3]:>12}')
    print(f'{"TOTAL":<20}{total[0]:>10}{total[1]:>11}{total[2]:>7}{total[3]:>12}')
    lights = json.loads((content / 'interior_colliders.json').read_text())['lights']
    print(f'lights: {len(lights)} ({sum(1 for x in lights if x["shadows"])} shadowed)')


# ---------------------------------------------------------------- scene

def import_glb(path):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    return [o for o in bpy.data.objects if o not in before]


def yaw_to(forward):
    """Model front is glTF +Z (Blender -Y); turn it onto a game-frame direction."""
    fx, _, fz = forward
    return math.atan2(-fx, -fz) - math.atan2(-1.0, 0.0)


def place(objs, name, at, forward):
    root = bpy.data.objects.new(f'at_{name}', None)
    bpy.context.scene.collection.objects.link(root)
    root.matrix_world = Matrix.Translation(H.g2b(at)) @ Matrix.Rotation(yaw_to(forward), 4, 'Z')
    for o in objs:
        if o.parent is None:
            o.parent = root
    return root


def node(objs, name):
    for o in objs:
        if o.name.split('.')[0] == name:
            return o
    return None


DARK_VIEWS = {
    'service_door': VIEWS['service_door'],
    'door_from_bay': VIEWS['door_from_bay'],          # the door with the extinguisher beside it
    'stop_3m': dict(eye=(-1.1, L, 3.6), tgt=(1.45, 2.1, 2.2), lens=35),
    'stop_side': dict(eye=(3.6, L, 2.9), tgt=(1.45, 2.1, 2.2), lens=28),
    'extinguisher_3m': dict(eye=(-1.6, L, 6.2), tgt=(0.89, 2.4, 4.35), lens=35),
}


def load_scene(content):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    geo = json.loads((content / 'geometry.json').read_text())
    parts = {}
    for name in ('hull', 'interior'):
        parts[name] = import_glb(content / f'{name}.glb')
    for name in MACHINES:
        path = content / f'{name}.glb'
        if path.exists() and name in geo['anchors']:
            a = geo['anchors'][name]
            parts[name] = import_glb(path)
            place(parts[name], name, a['at'], a.get('forward', (0, 0, 1)))
    bpy.context.view_layer.update()
    import controls
    import mx03
    if 'reactor' in parts:
        COLD.update(pose(parts['reactor'], mx03.STATES['running']))
    show(parts.get('junction_box_1', []), controls.DAMAGE_NODES + controls.HEAT_NODES + controls.SCORCH_NODES, False)
    return geo, parts


def show(objs, names, visible):
    for o in objs:
        if o.name.split('.')[0] in names:
            o.hide_render = not visible


def setup(content, fill=True, ship=True):
    sc = bpy.context.scene
    r = sc.render
    r.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = 16
    sc.cycles.use_denoising = True
    sc.cycles.max_bounces = 4
    r.resolution_x, r.resolution_y = 960, 540
    r.resolution_percentage = 100
    r.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'AgX'
    w = bpy.data.worlds.new('dim')
    w.use_nodes = True
    bg = w.node_tree.nodes['Background']
    bg.inputs[0].default_value = (0.30, 0.34, 0.42, 1)
    bg.inputs[1].default_value = 0.5
    sc.world = w
    for l in json.loads((content / 'interior_colliders.json').read_text())['lights'] if ship else ():
        d = bpy.data.lights.new('game_' + l['name'], 'POINT')
        d.energy = l['lumens'] / 683.0 * 1.6       # same rough match as interior.py's renders
        d.color = (1.0, 0.45, 0.11) if l['colour'] == 'warm' else (0.69, 0.82, 1.0)
        d.shadow_soft_size = 0.3
        d.use_custom_distance = True
        d.cutoff_distance = l['range']
        o = bpy.data.objects.new('game_' + l['name'], d)
        sc.collection.objects.link(o)
        o.location = H.g2b(l['at'])
    # Shadowless fill from two sides and below: the game has ambient light, Cycles has none indoors.
    for name, strength, rot in (('fill_a', 0.35, (35, 20, 30)), ('fill_b', 0.25, (60, -30, 210)), ('fill_c', 0.12, (160, 0, 0))):
        if not fill:
            break
        d = bpy.data.lights.new(name, 'SUN')
        d.energy = strength
        d.use_shadow = False
        o = bpy.data.objects.new(name, d)
        sc.collection.objects.link(o)
        o.rotation_euler = tuple(math.radians(a) for a in rot)


def camera(name, v):
    d = bpy.data.cameras.new(name)
    o = bpy.data.objects.new(name, d)
    bpy.context.scene.collection.objects.link(o)
    eye, tgt = Vector(H.g2b(v['eye'])), Vector(H.g2b(v['tgt']))
    o.location = eye
    o.rotation_euler = (tgt - eye).to_track_quat('-Z', 'Y').to_euler()
    d.lens = v.get('lens', 20)
    d.clip_start, d.clip_end = 0.05, 500
    if 'ortho' in v:
        d.type = 'ORTHO'
        d.ortho_scale = v['ortho']
    return o


def shoot(cam, path):
    sc = bpy.context.scene
    sc.camera = cam
    sc.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print('render', path)


def shoot_cut(cut, cam, path):
    """Bisected copies of everything drawn, so plans and sections look into the ship."""
    co, no = CUTS[cut]
    meshes = [o for o in bpy.context.scene.objects if o.type == 'MESH' and not o.hide_render]
    copies = []
    for o in meshes:
        me = o.data.copy()
        bm = bmesh.new()
        bm.from_mesh(me)
        bm.transform(o.matrix_world)
        bmesh.ops.bisect_plane(bm, geom=list(bm.verts) + list(bm.edges) + list(bm.faces), dist=1e-5,
                               plane_co=co, plane_no=no, clear_outer=True)
        bm.to_mesh(me)
        bm.free()
        c = bpy.data.objects.new('cut', me)
        bpy.context.scene.collection.objects.link(c)
        copies.append(c)
        o.hide_render = True
    fill = bpy.data.objects['fill_a'].data
    fill.energy, was = 1.6, fill.energy
    shoot(cam, path)
    fill.energy = was
    for o in meshes:
        o.hide_render = False
    for c in copies:
        bpy.data.objects.remove(c)


# ---------------------------------------------------------------- states

def set_glow(objs, node_name, colour, strength):
    o = node(objs, node_name)
    if o is None:
        return
    # A node with a glow part (the rings) lights that part only: its other materials are shared.
    slots = [s for s in o.material_slots if 'glow' in s.material.name] or list(o.material_slots)
    for slot in slots:
        p = slot.material.node_tree.nodes.get('Principled BSDF')
        lin = tuple(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in colour)
        p.inputs['Base Color'].default_value = (*lin, 1)
        p.inputs['Emission Color'].default_value = (*lin, 1)
        p.inputs['Emission Strength'].default_value = strength


def pose(objs, state):
    """One reactor state: offsets from the rest pose in the node's own glTF axes (mx03.STATES)."""
    rest = {}
    for name, move in state['pose'].items():
        o = node(objs, name)
        o.rotation_mode = 'QUATERNION'
        rest[name] = (o.location.copy(), o.rotation_quaternion.copy(), o.scale.copy())
        if 'scale' in move:
            o.scale = o.scale * move['scale']
        if 'y' in move:                                   # glTF +Y = Blender +Z
            o.location = o.location + Vector((0, 0, move['y']))
        for axis, key in (((1, 0, 0), 'rx'), ((0, 0, 1), 'ry'), ((0, -1, 0), 'rz')):
            if key in move:
                o.rotation_quaternion = o.rotation_quaternion @ Matrix.Rotation(math.radians(move[key]), 4, Vector(axis)).to_quaternion()
    for name, (colour, strength) in state['glow'].items():
        set_glow(objs, name, colour, strength)
    return rest


def unpose(objs, rest):
    for name, (loc, rot, scale) in rest.items():
        o = node(objs, name)
        o.location, o.rotation_quaternion, o.scale = loc, rot, scale


def dark(content, parts, rdir, names):
    """Lights out: no ship lights, no fill, black world, ceiling lamp faces off, reactor off."""
    import mx03
    setup(content, fill=False, ship=False)
    sc = bpy.context.scene
    sc.world.node_tree.nodes['Background'].inputs[1].default_value = 0.0
    sc.cycles.samples = 64
    for m in bpy.data.materials:
        if m.name.startswith(('starter_int_lamp_warm', 'starter_int_lamp_cool')):
            m.node_tree.nodes['Principled BSDF'].inputs['Emission Strength'].default_value = 0.0
    unpose(parts['reactor'], COLD)
    pose(parts['reactor'], mx03.STATES['off'])
    for name in names:
        shoot(camera(name, DARK_VIEWS[name]), rdir / f'dark_{name}.png')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--content', default=str(ROOT / 'content/ship/starter_trial'))
    ap.add_argument('--renders', default=None)
    ap.add_argument('--views', default=None)
    ap.add_argument('--states', action='store_true')
    ap.add_argument('--damaged', action='store_true')
    ap.add_argument('--stats', action='store_true')
    ap.add_argument('--controls', action='store_true')
    ap.add_argument('--no-fill', action='store_true', help="only the ship's own lights and glows")
    ap.add_argument('--dark', action='store_true', help='lights out: only self-lit marks')
    a = ap.parse_args(argv)
    content = Path(a.content)
    if a.stats:
        stats(content)
    if not a.renders:
        return
    rdir = Path(a.renders)
    rdir.mkdir(parents=True, exist_ok=True)
    if a.controls:
        import controls_review
        controls_review.run(content, rdir)
        return
    geo, parts = load_scene(content)
    if a.dark:
        dark(content, parts, rdir, a.views.split(',') if a.views else list(DARK_VIEWS))
        return
    setup(content, fill=not a.no_fill)
    if a.no_fill:
        bpy.context.scene.world.node_tree.nodes['Background'].inputs[1].default_value = 0.15
    names = a.views.split(',') if a.views else ([] if (a.states or a.damaged) else list(VIEWS))
    for name in names:
        v = VIEWS[name]
        cam = camera(name, v)
        if 'cut' in v:
            shoot_cut(v['cut'], cam, rdir / f'{name}.png')
        else:
            shoot(cam, rdir / f'{name}.png')
    if a.states and 'reactor' in parts:
        import mx03
        (rdir / 'states').mkdir(exist_ok=True)
        cam = camera('state_cam', VIEWS['corridor_aft'])
        for name, state in mx03.STATES.items():
            unpose(parts['reactor'], COLD)
            pose(parts['reactor'], state)
            shoot(cam, rdir / 'states' / f'{name}.png')
    if a.damaged and 'junction_box_1' in parts:
        import controls
        jb = parts['junction_box_1']
        cams = {v: camera(f'jb_{v}', VIEWS[v]) for v in ('junction_box', 'door_from_stair_foot')}
        shoot(cams['door_from_stair_foot'], rdir / 'door_from_stair_foot_healthy.png')
        show(jb, controls.DAMAGE_NODES, True)
        pose(jb, controls.DAMAGED)
        for v, cam in cams.items():
            shoot(cam, rdir / f'{v}_damaged.png')
        show(jb, controls.HEAT_NODES, True)
        for part, (colour, strength) in controls.OVERHEATED['glow'].items():
            set_glow(jb, part, colour, strength)
        for v, cam in cams.items():
            shoot(cam, rdir / f'{v}_overheated.png')


if __name__ == '__main__':
    main()
