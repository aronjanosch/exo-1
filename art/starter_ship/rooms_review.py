"""Four rooms of the starter ship lit roughly as the game lights them (#390), from the exported .glb files.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/rooms_review.py -- \
      --renders <dir outside git> [--views mess,bridge] [--preview] [--content <dir>] [--states | --wrench]

--states renders only JB-1 in the hold (#395): whole with the wrench on its board, damaged, and burnt
after repair.

Direct light only, like the game: the lamps of interior_colliders.json (lumens, range, the one shadowed
light) at Bevy's default exposure, no bounce light, and the daytime ambient of daynight.json added to
every opaque surface. No sun. The camera is the game's: 75 deg vertical, eye at 1.65 m.
"""
import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import coffee_review as V  # noqa: E402  (load, under, camera, shoot)
import controls  # noqa: E402  (the junction box's states)
import hull_layout as H  # noqa: E402
import service_review as S  # noqa: E402  (the ship with its machines)

EXPOSURE = 1.0 / (2.0 ** 9.7 * 1.2)                  # Bevy Exposure::BLENDER
AMBIENT = 400.0 * EXPOSURE                           # daynight.json, sun at 30 deg
AMBIENT_SRGB = (0.55, 0.65, 0.80)
WARM, COOL = (1.0, 0.70, 0.36), (0.85, 0.92, 1.0)    # starter_ship/dressing.rs
UP, DOWN = H.MAIN + 1.65, H.LOWER + 1.65
VIEWS = {                                            # eye, target (ship frame)
    'mess': ((-2.3, UP, -5.1), (-6.4, H.MAIN + 1.05, -5.1)),
    'bridge': ((0.0, UP, -7.4), (0.0, H.MAIN + 1.1, -12.0)),
    'corridor': ((1.6, UP, 3.6), (-1.0, H.MAIN + 1.1, -8.0)),
    'hold': ((-0.8, DOWN, 13.6), (0.6, H.LOWER + 1.1, 4.0)),
}


def linear(c):
    return tuple(v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c)


def add_ambient():
    """Bevy's ambient reaches every face, so it is an added glow of the surface's own colour."""
    for m in bpy.data.materials:
        if not m.use_nodes:
            continue
        t = m.node_tree
        p = t.nodes.get('Principled BSDF')
        out = next((n for n in t.nodes if n.type == 'OUTPUT_MATERIAL'), None)
        if p is None or out is None or (not p.inputs['Alpha'].is_linked and p.inputs['Alpha'].default_value < 0.999):
            continue
        tint = t.nodes.new('ShaderNodeVectorMath')
        tint.operation = 'MULTIPLY'
        tint.inputs[1].default_value = linear(AMBIENT_SRGB)
        base = p.inputs['Base Color']
        if base.is_linked:
            t.links.new(base.links[0].from_socket, tint.inputs[0])
        else:
            tint.inputs[0].default_value = base.default_value[:3]
        glow = t.nodes.new('ShaderNodeEmission')
        glow.inputs['Strength'].default_value = AMBIENT
        t.links.new(tint.outputs[0], glow.inputs['Color'])
        both = t.nodes.new('ShaderNodeAddShader')
        t.links.new(out.inputs['Surface'].links[0].from_socket, both.inputs[0])
        t.links.new(glow.outputs[0], both.inputs[1])
        t.links.new(both.outputs[0], out.inputs['Surface'])


def lamp(l):
    """A point light with Bevy's range window (1 - (d / range)^4)^2."""
    d = bpy.data.lights.new('game_' + l['name'], 'POINT')
    d.energy = l['lumens'] * EXPOSURE
    d.color = linear(WARM if l['colour'] == 'warm' else COOL)
    d.shadow_soft_size = 0.1
    d.use_shadow = l['shadows']
    d.use_nodes = True
    t = d.node_tree
    path = t.nodes.new('ShaderNodeLightPath')

    def op(kind, a, b):
        n = t.nodes.new('ShaderNodeMath')
        n.operation = kind
        for socket, v in zip(n.inputs, (a, b)):
            if isinstance(v, float):
                socket.default_value = v
            else:
                t.links.new(v, socket)
        return n.outputs[0]

    q = op('POWER', op('DIVIDE', path.outputs['Ray Length'], float(l['range'])), 4.0)
    window = op('POWER', op('MAXIMUM', op('SUBTRACT', 1.0, q), 0.0), 2.0)
    emission = next(n for n in t.nodes if n.type == 'EMISSION')
    t.links.new(window, emission.inputs['Strength'])
    o = bpy.data.objects.new('game_' + l['name'], d)
    bpy.context.scene.collection.objects.link(o)
    o.location = H.g2b(l['at'])


def sky():
    """What shows through the windows; it lights nothing."""
    w = bpy.data.worlds.new('outside')
    w.use_nodes = True
    t = w.node_tree
    bg = t.nodes['Background']
    bg.inputs[0].default_value = (0.16, 0.22, 0.32, 1.0)
    path = t.nodes.new('ShaderNodeLightPath')
    t.links.new(path.outputs['Is Camera Ray'], bg.inputs[1])
    bpy.context.scene.world = w


def states(parts, out):
    """JB-1 from a few metres in the hold, as whole, damaged and burnt-then-repaired."""
    jb = {o.name.split('.')[0]: o for o in parts['junction_box_1']}
    door = jb['door']
    door.rotation_mode = 'QUATERNION'
    rest = door.rotation_quaternion.copy()
    ry, rz = (math.radians(controls.DAMAGED['pose']['door'][k]) for k in ('ry', 'rz'))
    cam = V.camera(Vector(H.g2b((-0.5, DOWN, 8.2))), target=Vector(H.g2b((-1.8, H.LOWER + 1.05, 4.1))))
    for name, damaged, burnt in (('jb_whole', False, False), ('jb_damaged', True, False), ('jb_repaired_burnt', False, True)):
        for nodes, on in ((controls.DAMAGE_NODES, damaged), (controls.SCORCH_NODES, burnt), (controls.HEAT_NODES, False)):
            for n in nodes:
                jb[n].hide_render = not on
        door.rotation_quaternion = rest @ (Matrix.Rotation(ry, 4, 'Z') @ Matrix.Rotation(rz, 4, (0, -1, 0))).to_quaternion() if damaged else rest
        V.shoot(out / f'{name}.png', cam, (640, 360))


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--renders', required=True)
    ap.add_argument('--views')
    ap.add_argument('--preview', action='store_true')
    ap.add_argument('--states', action='store_true')
    ap.add_argument('--wrench', action='store_true', help='one view: the wrench board from beside JB-1')
    ap.add_argument('--content', default=str(V.CONTENT))
    a = ap.parse_args(argv)
    content, out = Path(a.content), Path(a.renders)
    out.mkdir(parents=True, exist_ok=True)
    geo, parts = S.load_scene(content)
    V.CONTENT = content
    V.under(V.load('helm'), Matrix.Translation(Vector(H.g2b(geo['anchors']['seat']['at']))), 'at_helm')
    tl = json.loads((content / 'coffee_machine.json').read_text())
    for name, o in V.load('coffee_machine').items():
        o.hide_render = name in tl['hidden_at_rest']
    for item in ('wrench', 'extinguisher'):           # the items on their hooks
        hook = bpy.data.objects.get(f'{item}_hook')
        if hook and (content / f'{item}.glb').exists():
            V.under(V.load(item), hook.matrix_world.copy(), f'at_{item}')
    add_ambient()
    for l in json.loads((content / 'interior_colliders.json').read_text())['lights']:
        lamp(l)
    sky()
    sc = bpy.context.scene
    r, c = sc.render, sc.cycles
    r.engine = 'CYCLES'
    r.image_settings.file_format = 'PNG'
    c.device = 'CPU'
    c.samples = 8 if a.preview else 24
    c.use_denoising = False
    c.max_bounces = 0
    c.transparent_max_bounces = 16
    sc.view_settings.view_transform = 'AgX'
    if a.wrench:
        cam = V.camera(Vector(H.g2b((-2.4, DOWN, 6.4))), target=Vector(H.g2b((1.1, H.LOWER + 1.2, 5.2))))
        V.shoot(out / 'wrench_board.png', cam, (640, 360))
        return
    if a.states:
        states(parts, out)
        return
    for name, (eye, target) in VIEWS.items():
        if a.views and name not in a.views.split(','):
            continue
        cam = V.camera(Vector(H.g2b(eye)), target=Vector(H.g2b(target)))
        V.shoot(out / f'{name}.png', cam, (480, 270) if a.preview else (960, 540))


if __name__ == '__main__':
    main()
