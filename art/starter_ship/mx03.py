"""MX-03, the starter ship's reactor: a magnetic bottle through both decks with its own start stand,
console, STOP, eject lever and cartridge bay.

  nice blender -b --python-exit-code 1 -P art/starter_ship/mx03.py -- --out content/ship/starter_trial

Writes <out>/reactor.glb. Derived from art/ship/reactor.py, stretched so the core is seen from the
corridor too. Frame: metres, origin on the lower-deck floor under the axis, Blender Z up, front -Y
(glTF +Z, aft in the ship: toward the service door).

The export's rest pose is **cold**: shields shut round the core, rings parked, every control off.
STATES holds the other states as offsets from it, per node, in the node's own glTF axes (y up; rx,
ry, rz in degrees); the game drives them, the review scripts render them.
"""
import argparse
import math
import os
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import mesh_kit as K  # noqa: E402
import palette  # noqa: E402

R = K.R
Mesh = R.Mesh
ROOT = K.ROOT

TRIANGLE_BUDGET = 12000
STRETCH = 1.45                    # everything over the pylons' middle is lifted by this
RING_Z = (2.19, 3.61)             # the confinement rings while the reactor runs
RING_PARK = 0.38                  # cold they rest this far out, toward the shields' ends
SHIELD_MID, SHIELD_END = 2.725, 1.296
SHIELDS = 6                       # shells per half; the outermost stays, the others slide
SHIELD_SHUT, SHIELD_OPEN = 0.2253, 0.0213      # overlap step of a shell, shut and stacked

R.COLUMN = (1.22, 4.23)
R.RINGS = tuple(z + s * RING_PARK for z, s in zip(RING_Z, (-1, 1)))
# name: (hex colour, roughness, metallic, emission strength, alpha). Emitters are their own draw and
# the game lights them; the rest goes into the ship's palette material.
R.MATERIALS.update({
    'petrol': ('205158', 0.43, 0.35, 0.0, 1.0),
    'copper': ('bf7335', 0.37, 0.55, 0.0, 1.0),
    'graphite': ('15222a', 0.44, 0.45, 0.0, 1.0),
    'reactor_hull': ('c8c8b8', 0.52, 0.24, 0.0, 1.0),
    'mx03_amber': ('ffad36', 0.42, 0.1, 2.0, 1.0),
    'mx03_ink': ('b6f8ff', 0.5, 0.0, 1.9, 1.0),
    'core_glass': ('9edaff', 0.17, 0.0, 0.0, 0.09),
})


def rot(i, n=4, offset=0.0):
    return Matrix.Rotation(math.tau * i / n + offset, 4, 'Z')


def shield_travel(j):
    """How far shell j slides from shut to stacked."""
    return j * (SHIELD_SHUT - SHIELD_OPEN)


# ---------------------------------------------------------------- the machine

def stretch(body):
    for v in body.data.vertices:
        if v.co.z < 0.001:
            v.co.z = 0.001
        if v.co.z > 2.5:
            v.co.z += STRETCH


def raise_supply(coll):
    """The supply strip 4 cm higher, clear of the visor for an eye at 1.7 m."""
    coll.objects['screen_supply'].location.z += 0.04
    housing = foot = 0
    for v in coll.objects['reactor_body'].data.vertices:
        x, y, z = v.co
        if abs(abs(x) - 0.59) < 1e-4 and -1.42 < y < -1.25 and 1.75 < z < 1.95:
            v.co.z += 0.04
            housing += 1
        if abs(abs(x) - 0.45) < 1e-4 and -1.36 < y < -1.24 and abs(z - 1.835) < 1e-4:
            v.co.z += 0.04
            foot += 1
    assert (housing, foot) == (8, 4), (housing, foot)


def build_rails(coll):
    """Outer armour, conduits and the service hatch over the plain machine."""
    m = Mesh()
    for z in (1.18, 4.27):
        m.ring('petrol', 0.699, 0.595, 0.102, (0, 0, z), seg=16)
        m.ring('trim_glow', 0.706, 0.695, 0.016, (0, 0, z), seg=16)
    for i in range(4):
        t = rot(i, 4, math.pi / 4)
        m.box('petrol', (0.045, 0.206, 2.65), (1.231, 0, 2.827), m=t)
        m.box('graphite', (0.024, 0.092, 2.43), (1.265, 0, 2.827), m=t)
        # The eject niche sits in the front port pylon: its lowest band moves up out of the way.
        for z in (1.72 + (0.23 if i == 2 else 0.0), 3.82, 4.03):
            m.box('hazard_yellow', (0.055, 0.237, 0.069), (1.253, 0, z), m=t)
        for j in (-1, 1):
            m.cyl('copper', 0.024, 2.78, (1.145, 0.176 * j, 2.86), seg=8, m=t)
        for z in (1.55 + (0.23 if i == 2 else 0.0), 4.15):
            m.box('reactor_dark', (0.344, 0.416, 0.121), (1.064, 0, z), m=t)
        m.box('petrol', (0.245, 0.31, 0.195), (0.86, 0, 4.832), m=rot(i))
    for i in range(12):
        t = rot(i, 12)
        m.box('petrol', (0.058, 0.43, 0.112), (1.265, 0, 4.518), m=t)
        m.box('hazard_yellow', (0.024, 0.16, 0.048), (1.303, 0, 4.518), m=t)
        m.box('reactor_dark', (0.054, 0.31, 0.074), (1.32, 0, 0.738), m=t)
    for s in (-1, 1):
        m.box('petrol', (0.13, 0.04, 0.665), (0.707 * s, -1.792, 0.49))
    m.box('graphite', (1.16, 0.067, 0.49), (0, -1.855, 0.47))
    m.box('petrol', (1.13, 0.024, 0.455), (0, -1.895, 0.47))
    for s in (-1, 1):
        for z in (0.284, 0.656):
            m.cyl('reactor_steel', 0.019, 0.018, (s * 0.516, -1.91, z), axis='Y', seg=6)
        for j in range(6):
            m.box('graphite', (0.029, 0.022, 0.158), (s * (0.297 + j * 0.04), -1.913, 0.462))
    for j in range(3):
        m.box('hazard_yellow', (0.065, 0.015, 0.023), (-0.09 + j * 0.09, -1.914, 0.361))
    return m.finish('rails', coll)


def build_shields(coll):
    """Telescoping shells between the glass and the rings' emitters, shut in the rest pose."""
    still = []
    paint = ('reactor_steel', 'petrol', 'graphite', 'reactor_dark', 'petrol', 'graphite')
    for half, s in (('low', -1), ('high', 1)):
        for j in range(SHIELDS):
            r = 0.473 + 0.017 * j
            m = Mesh()
            m.revolve(paint[j], [(r, -s * 0.169), (r + 0.008, -s * 0.169), (r + 0.008, -s * 0.15), (r + 0.008, s * 0.169), (r, s * 0.169)], seg=16, loop=True)
            o = m.finish(f'shield_{half}_{j}', coll, Matrix.Translation((0, 0, SHIELD_MID + s * (SHIELD_END - j * SHIELD_SHUT))))
            o.data.materials.append(R.material('copper'))       # the bright lip
            for f in o.data.polygons:
                if -0.169 < s * f.center.z < -0.15:
                    f.material_index = 1
            if j == 0:
                still.append(o)
    return still


def paint_faces(o, mat, test):
    o.data.materials.append(R.material(mat))
    for p in o.data.polygons:
        if test(p):
            p.material_index = len(o.data.materials) - 1


def text(coll, words, mat, size, m):
    """Flat lettering in a frame's x-z plane, readable from -Y, as a mesh."""
    font = bpy.data.curves.new('ink', 'FONT')
    font.body, font.size, font.align_x, font.align_y = words, size, 'CENTER', 'CENTER'
    font.resolution_u = 2
    tmp = bpy.data.objects.new('ink', font)
    bpy.context.scene.collection.objects.link(tmp)
    mesh = bpy.data.meshes.new_from_object(tmp.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(tmp)
    mesh.materials.clear()
    mesh.materials.append(R.material(mat))
    o = bpy.data.objects.new('ink', mesh)
    coll.objects.link(o)
    o.matrix_world = m @ Matrix.Rotation(math.pi / 2, 4, 'X')
    return o


def build_labels(coll):
    """(lettering, the part it belongs to): None for the machine itself."""
    bpy.context.view_layer.update()
    at = lambda name, x=0.0, h=0.0, d=0.009: coll.objects[name].matrix_world @ Matrix.Translation((x, -d, h))  # noqa: E731
    out = [(text(coll, 'MX  —  03', 'reactor_hull', 0.1, Matrix.Translation((0, -1.922, 0.49))), None)]
    for name, words, size, d, h in (('label_startup', 'COLD START', 0.024, 0.009, 0), ('label_scram', 'SCRAM', 0.021, 0.012, 0.009),
                                    ('label_eject', 'CORE EJECT', 0.024, 0.009, 0), ('label_slot_1', 'CELL   1', 0.024, 0.009, 0), ('label_slot_2', 'CELL   2', 0.024, 0.009, 0)):
        out.append((text(coll, words, 'mx03_ink', size, at(name, 0, h, d)), None))
    for i, words in enumerate(('BUS', 'TRAP', 'INJECT')):
        out.append((text(coll, words, 'mx03_ink', 0.025, at('label_boot', (i - 1) * 0.15, 0.008, 0.005)), None))
    for i, words in enumerate(('OFF', 'PRIME', 'RUN')):
        out.append((text(coll, words, 'mx03_amber' if i == 1 else 'mx03_ink', 0.026, at('label_start', 0, (1 - i) * 0.11, 0.005)), None))
    for name, words, d, h, size in (('cover_scram', 'STOP', 0.072, -0.09, 0.046), ('cover_eject', 'EJECT', 0.032, -0.23, 0.043)):
        out.append((text(coll, words, 'graphite', size, at(name, 0, h, d)), name))
    return out


def join(target, parts):
    bpy.ops.object.select_all(action='DESELECT')
    for o in parts:
        o.select_set(True)
    target.select_set(True)
    bpy.context.view_layer.objects.active = target
    bpy.ops.object.join()


def build_cartridge(coll, i):
    """A canister for good in its slot: aboard this ship the fuel does not run down yet."""
    o = R.build_canister(coll, coll.objects[f'slot_{i}'].matrix_world.copy(), f'canister_{i}')
    for v in o.data.vertices:              # clearance in the 83 mm port
        if math.hypot(v.co.x, v.co.y) > 0.082 and v.co.z < 0.3:
            v.co.x *= 0.958
            v.co.y *= 0.958
    o.location.x += 0.002


def build():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = R.fresh_collection('reactor')
    body = R.build_body(coll)
    stretch(body)
    R.build_core(coll)
    R.build_rings(coll)
    R.build_controls(coll)
    raise_supply(coll)
    O = coll.objects
    bpy.data.objects.remove(O['label_reactor'])
    still = [build_rails(coll), *build_shields(coll)]
    for i in (1, 2):
        paint_faces(O[f'ring_{i}'], 'mx03_amber', lambda p: abs(p.center.z) > 0.061)
    # STOP moves in from the desk's edge; lids and lever stand clear of what is under them.
    bpy.context.view_layer.update()
    for n in ('scram_base', 'button_scram', 'cover_scram', 'label_scram'):
        O[n].location.x -= 0.095
    O['cover_eject'].location += O['cover_eject'].matrix_world.to_quaternion() @ Vector((0, -0.005, 0))
    O['lever_start'].location += O['label_start'].matrix_world.to_quaternion() @ Vector((0, -0.036, 0))
    # Bare metal where hands go.
    for i in range(1, 4):
        paint_faces(O[f'toggle_boot_{i}'], 'reactor_steel', lambda p: p.center.y < -0.104)
    paint_faces(O['lever_start'], 'reactor_steel', lambda p: p.center.y < -0.333)
    paint_faces(O['lever_eject'], 'reactor_steel', lambda p: p.center.z > 0.27)
    for n in ('cover_scram', 'cover_eject'):
        paint_faces(O[n], 'reactor_steel', lambda p: abs(p.normal.z) > 0.99 and p.center.z < -0.1 and p.area < 0.003)
    for o in list(O):
        if o.name.startswith('label_'):
            o.data.materials[0] = R.material('graphite')
    for i in (1, 2):
        build_cartridge(coll, i)
    letters = build_labels(coll)
    for name in ('cover_scram', 'cover_eject'):
        join(O[name], [o for o, part in letters if part == name])
    join(body, still + [o for o, part in letters if part is None] + [O[n] for n in ('scram_base', 'lever_start_gate')]
         + [o for o in O if o.name.startswith('label_')])
    return coll


# ---------------------------------------------------------------- states

BLUE, HOT = (0.33, 0.80, 1.0), (1.0, 0.34, 0.09)


def _state(open_, core, on=1.0, spin=0.0, lever=0, toggles=False, cover=0.0):
    """`open_` 0 shut .. 1 running: shields, rings; `core` (colour, strength); `on`: trims and letters."""
    pose = {}
    for half, s in (('low', -1), ('high', 1)):
        pose |= {f'shield_{half}_{j}': {'y': s * shield_travel(j) * open_} for j in range(1, SHIELDS)}
    pose['ring_1'] = {'y': RING_PARK * open_, 'ry': -spin}
    pose['ring_2'] = {'y': -RING_PARK * open_, 'ry': spin}
    pose |= {f'toggle_boot_{i}': {'rx': -40.0 if toggles else 0.0} for i in (1, 2, 3)}
    pose['lever_start'] = {'rx': 35.0 * lever}
    pose['cover_scram'] = {'rx': cover}
    colour, strength = core
    return {'pose': pose, 'glow': {'core_glow': core, 'ring_1': (colour, strength * 0.6), 'ring_2': (colour, strength * 0.6),
                                   'reactor_body': (BLUE, 1.9 * on)}}


STATES = {
    'off': _state(0.0, (BLUE, 0.0), on=0.0),
    'starting': _state(0.35, (BLUE, 1.2), spin=40.0, lever=1, toggles=True),
    'running': _state(1.0, (BLUE, 4.0), spin=70.0, lever=2, toggles=True),
    'hot': _state(1.0, (HOT, 5.0), spin=200.0, lever=2, toggles=True),
    'scram': _state(0.0, (BLUE, 0.0), cover=-110.0),
}

# The part behind each of hull_layout.AIMS and the grip in the part's own frame.
GRIPS = {'start_lever_grip': ('lever_start', (0, -0.30, 0)), 'scram_button': ('button_scram', (0, -0.05, 0)),
         **{f'toggle_boot_{i}': (f'toggle_boot_{i}', (0, -0.09, 0)) for i in (1, 2, 3)}}
# The screens' centres, for the game's displays: node, hull_layout constant.
SCREENS = {'screen_main': H.SCREEN_MAIN, 'screen_supply': H.SCREEN_SUPPLY}

REQUIRED = ['reactor_body', 'core', 'core_glow', 'core_glass', 'ring_1', 'ring_2', 'screen_main', 'screen_supply', 'lever_start', 'button_scram', 'cover_scram',
            'lever_eject', 'cover_eject', 'slot_1', 'slot_2', 'lamp_slot_1', 'lamp_slot_2', 'canister_1', 'canister_2'] \
    + [f'toggle_boot_{i}' for i in (1, 2, 3)] + [f'lamp_prime_{i}' for i in range(1, 6)] + [f'shield_{h}_{j}' for h in ('low', 'high') for j in range(1, SHIELDS)]


def check(coll):
    tris = R.triangles(coll)          # prints a PROBLEM line for every inside-out or broken part
    print(f'reactor: {len(coll.objects)} objects, {tris} triangles (budget {TRIANGLE_BUDGET})')
    if tris > TRIANGLE_BUDGET:
        print(f'PROBLEM: reactor over the triangle budget ({tris} > {TRIANGLE_BUDGET})')
    for need in REQUIRED:
        if need not in coll.objects:
            print(f'PROBLEM: reactor node {need} missing')
    bpy.context.view_layer.update()
    game = lambda p: Vector((p.x, p.z, -p.y))  # noqa: E731
    for aim, (part, local) in GRIPS.items():
        p = game(coll.objects[part].matrix_world @ Vector(local))
        if (p - Vector(H.AIMS[aim][1])).length > 0.01:
            print(f'PROBLEM: aim {aim} is off its grip ({p.x:.3f}, {p.y:.3f}, {p.z:.3f})')
    for name, (at, tilt) in SCREENS.items():
        m = coll.objects[name].matrix_world
        p, n = game(m.translation), game(m.to_quaternion() @ Vector((0, -1, 0)))
        lean = math.degrees(math.atan2(n.y, n.z))
        if (p - Vector(at)).length > 0.002 or abs(lean - tilt) > 0.1:
            print(f'PROBLEM: {name} is at ({p.x:.4f}, {p.y:.4f}, {p.z:.4f}), leaning {lean:.3f}')
    pts = [o.matrix_world @ v.co for o in coll.objects if o.type == 'MESH' for v in o.data.vertices]
    print('reactor: extent', [(round(min(k), 3), round(max(k), 3)) for k in zip(*pts)])
    # What passes the deck opening must clear its edge (the prisms through it end below and above).
    shaft = [p for p in pts if 2.0 < p.z < 4.35]
    gap = min(min(H.OPEN_X - abs(p.x), H.OPEN_X - abs(p.y), (2 * H.OPEN_X - H.OPEN_CHAMFER - abs(p.x) - abs(p.y)) / math.sqrt(2)) for p in shaft)
    print(f'reactor: {gap:.3f} m to the deck opening')
    if gap < 0.10:
        print('PROBLEM: reactor too close to the deck opening')


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content/ship/starter_trial'))
    ap.add_argument('--blend', help='also save the scene here (review only)')
    a = ap.parse_args(argv)
    os.makedirs(a.out, exist_ok=True)
    coll = build()
    check(coll)
    if a.blend:
        bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(a.blend))
    palette.export(list(coll.objects), os.path.join(a.out, 'reactor.glb'))


if __name__ == '__main__':
    main()
