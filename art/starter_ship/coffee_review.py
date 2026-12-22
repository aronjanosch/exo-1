"""Review pictures of the pilot's mug and the brew (#400), from the exported .glb files.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/coffee_review.py -- \
      --renders <dir outside git> [--views a,b] [--preview]

"As the player sees it" pictures use the game's camera: 75 deg vertical, 1280x720; the seated view
rests 6 deg down (helm.rs PITCH_DEG) from the `pilot_eye` anchor. Lights are the game's lamps, one
warm key and a very weak fill (the game has no bounce light).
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
import coffee_machine as C  # noqa: E402
import hull_layout as H  # noqa: E402
import interior  # noqa: E402
import mug as M  # noqa: E402

CONTENT = HERE.parents[1] / 'content/ship/starter_trial'


def load(name):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(CONTENT / f'{name}.glb'))
    new = [o for o in bpy.data.objects if o not in before]
    return {o.name.split('.')[0]: o for o in new}


def under(objs, matrix, name):
    root = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(root)
    root.matrix_world = matrix
    for o in objs.values():
        if o.parent is None:
            o.parent = root
    return root


def light(at, watts, colour, radius=0.15):
    d = bpy.data.lights.new('l', 'POINT')
    d.energy, d.color, d.shadow_soft_size = watts, colour, radius
    o = bpy.data.objects.new('l', d)
    bpy.context.scene.collection.objects.link(o)
    o.location = at
    return o


def camera(eye, target=None, pitch=None, vfov=75.0):
    d = bpy.data.cameras.new('c')
    d.sensor_fit = 'VERTICAL'
    d.angle_y = math.radians(vfov)
    d.clip_start = 0.02
    o = bpy.data.objects.new('c', d)
    bpy.context.scene.collection.objects.link(o)
    o.location = eye
    if target is None:      # looking at the bow (+X), pitched
        p = math.radians(pitch)
        target = Vector(eye) + Vector((math.cos(p), 0.0, math.sin(p)))
    o.rotation_euler = (Vector(target) - Vector(eye)).to_track_quat('-Z', 'Y').to_euler()
    return o


def shoot(path, cam, size=(1280, 720)):
    sc = bpy.context.scene
    sc.camera = cam
    sc.render.resolution_x, sc.render.resolution_y = size
    sc.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print('render', path)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--renders', required=True)
    ap.add_argument('--views')
    ap.add_argument('--preview', action='store_true', help='half size, 4 samples: to judge while iterating')
    a = ap.parse_args(argv)
    out = Path(a.renders)
    out.mkdir(parents=True, exist_ok=True)
    want = a.views.split(',') if a.views else None
    bpy.ops.wm.read_factory_settings(use_empty=True)
    geo = json.loads((CONTENT / 'geometry.json').read_text())
    man = json.loads((CONTENT / 'interior_colliders.json').read_text())
    seat = Vector(H.g2b(geo['anchors']['seat']['at']))
    eye = Vector(H.g2b(geo['anchors']['pilot_eye']['at']))
    load('hull')
    load('interior')
    under(load('helm'), Matrix.Translation(seat), 'at_helm')
    hold = load('mug_holder')
    under(hold, Matrix.Translation(seat), 'at_holder')
    machine = load('coffee_machine')
    bpy.context.view_layer.update()
    mug = load('mug')
    mug_root = under(mug, hold['mug_dock'].matrix_world.copy(), 'at_mug')
    interior.setup_scene()
    sc = bpy.context.scene
    sc.cycles.samples = 4 if a.preview else 8
    sc.render.resolution_percentage = 50 if a.preview else 100
    sc.cycles.max_bounces = 2
    sc.cycles.transparent_max_bounces = 16
    bpy.data.objects['sun'].data.energy = 0.0
    bg = sc.world.node_tree.nodes['Background']
    bg.inputs[0].default_value = (0.02, 0.03, 0.08, 1)
    bg.inputs[1].default_value = 1.0
    interior.add_game_lights(man)
    warm = (1.0, 0.72, 0.45)
    light(seat + Vector((-0.2, 1.1, 2.3)), 45.0, warm)                  # warm key on the helm
    light(seat + Vector((1.0, -1.2, 1.8)), 5.0, (0.6, 0.7, 1.0))        # very weak fill
    light(Vector(H.g2b((-3.4, H.MAIN + 2.4, -4.6))), 70.0, warm)        # warm key in the mess

    # Stand-in for the console's left dial (another team's), for visibility only.
    me = bpy.data.meshes.new('dial_placeholder')
    up = Vector((math.cos(math.radians(M.DIAL_TILT)), 0.0, math.sin(math.radians(M.DIAL_TILT))))
    me.from_pydata([seat + M.DIAL + (Vector((0, math.cos(a), 0)) + up * math.sin(a)) * M.DIAL_R for a in (i * math.pi / 16 for i in range(32))], [], [tuple(range(32))])
    mat = bpy.data.materials.new('dial_placeholder')
    mat.diffuse_color = (0.05, 0.25, 0.3, 1)
    mat.use_nodes = True
    mat.node_tree.nodes['Principled BSDF'].inputs['Base Color'].default_value = (0.05, 0.25, 0.3, 1)
    me.materials.append(mat)
    sc.collection.objects.link(bpy.data.objects.new('dial_placeholder', me))

    def level(name, tilt=None):
        z = M.LEVELS.get(name)
        col, surf = mug['coffee_column'], mug['coffee_surface']
        col.hide_render = surf.hide_render = z is None
        if z is None:
            return
        col.scale = (1, 1, M.SCALES[name])
        surf.location.z = z
        surf.rotation_mode = 'QUATERNION'
        surf.rotation_quaternion = tilt or Matrix.Identity(4).to_quaternion()

    def stains(n):
        for i in range(1, 4):
            hold[f'stain_{i}'].hide_render = i > n

    def wanted(name):
        return want is None or name in want

    # Tilt 20 deg about the line from the pilot's eye to the mug: the surface line leans left-right.
    bpy.context.view_layer.update()
    dock = hold['mug_dock'].matrix_world
    axis = dock.to_quaternion().inverted() @ (eye - dock.translation).normalized()
    axis.z = 0.0
    lean = Matrix.Rotation(math.radians(20), 4, axis.normalized()).to_quaternion()
    pilot = camera(eye, pitch=-6.0)
    for name, lv, tilt, n in (('pilot_full', 'full', None, 0), ('pilot_half', 'half', None, 0), ('pilot_empty', None, None, 0),
                              ('pilot_tilt20', 'full', lean, 0), ('pilot_stain1', 'full', None, 1), ('pilot_stain3', 'half', None, 3)):
        if wanted(name):
            level(lv, tilt)
            stains(n)
            shoot(out / f'{name}.png', pilot)
    mug_at = seat + M.MUG_AT + Vector((0, 0, 0.1))
    guest = camera(seat + Vector((0.05, 1.45, 1.65)), target=mug_at + Vector((0.15, -0.1, -0.15)))
    floor = camera(seat + Vector((0.05, 1.45, 1.65)), target=seat + Vector((1.0, 0.55, 0.3)))
    if wanted('guest_floor'):
        level('half')
        stains(3)
        shoot(out / 'guest_floor.png', floor)
    for name, lv, n in (('guest_full', 'full', 0), ('guest_stain3', 'half', 3)):
        if wanted(name):
            level(lv)
            stains(n)
            shoot(out / f'{name}.png', guest)
    stains(0)
    toward = (eye - mug_at).normalized()
    for name, lv, tilt, at, vfov in (('mug_print', 'full', None, mug_at + toward * 0.5 + Vector((0, 0, 0.02)), 35.0),
                                     ('mug_half_print', 'half', None, mug_at + toward * 0.5 + Vector((0, 0, 0.1)), 35.0),
                                     ('mug_tilt20', 'full', lean, mug_at + toward * 0.5 + Vector((0, 0, 0.14)), 35.0),
                                     ('mug_empty_top', None, None, mug_at + toward * 0.2 + Vector((0, 0, 0.42)), 35.0),
                                     ('mug_side_holder', 'full', None, mug_at + Vector((-0.25, 0.75, 0.15)), 45.0)):
        if wanted(name):
            level(lv, tilt)
            shoot(out / f'{name}.png', camera(at, target=mug_at - Vector((0, 0, 0.01)), vfov=vfov), (960, 720))
    # The brew, from a standing player in the mess.
    tl = json.loads((CONTENT / 'coffee_machine.json').read_text())
    rest = {n: (o.location.copy(), o.matrix_basis.to_quaternion(), o.scale.copy()) for n, o in machine.items()}
    level('full')
    # Seated on the far (forward) mess bench, 5 m off, and standing 2 m off; both as the game sees it.
    seats = {'bench': camera(Vector(H.g2b((-4.85, H.MAIN + 1.2, -8.2))), target=Vector(H.g2b((-5.6, H.MAIN + 1.25, -3.3)))),
             'near': camera(Vector(H.g2b((-4.55, H.MAIN + 1.65, -5.05))), target=Vector(H.g2b((-5.6, H.MAIN + 1.2, -3.2))))}
    near = camera(Vector(H.g2b((-4.45, H.MAIN + 1.5, -4.35))), target=Vector(H.g2b((-5.55, H.MAIN + 1.15, -3.2))), vfov=55.0)
    moments = (('0_rest', 0.0), ('1_anticipate', 0.14), ('2_slam', 0.24), ('3_crouch', 0.55), ('4_shake', 1.90),
               ('5_pour', 3.50), ('6_bang', 4.34), ('7_mug', 5.22), ('8_done', 5.80))

    def at(when):
        C.pose(machine, rest, tl, when)
        for n in tl['hidden_at_rest']:
            machine[n].hide_render = min(machine[n].scale) < 0.05
        for o in mug.values():
            o.hide_render = when < tl['mug_shown_at']
        mug_root.matrix_world = machine['mug_drop'].matrix_world.copy()

    for seat_name, cam in seats.items():
        if wanted('brew_' + seat_name):
            for name, when in moments:
                at(when)
                shoot(out / f'brew_{seat_name}_{name}.png', cam)
            sheet(out, [f'{seat_name}_{n}' for n, _ in moments], f'brew_contact_{seat_name}.png')
    for name, when in (('machine_close', 0.0), ('machine_close_bang', 4.34)):
        if wanted(name):
            at(when)
            shoot(out / f'{name}.png', near, (1280, 720))


def sheet(out, names, file, cols=3):
    """The brew moments in reading order, one picture."""
    import numpy as np
    tiles = []
    for n in names:
        img = bpy.data.images.load(str(out / f'brew_{n}.png'))
        w, h = img.size
        px = np.empty(w * h * 4, np.float32)
        img.pixels.foreach_get(px)
        tiles.append(px.reshape(h, w, 4).copy())
        tiles[-1][:4], tiles[-1][:, :4] = (1, 1, 1, 1), (1, 1, 1, 1)
    rows = [np.concatenate(tiles[i:i + cols], axis=1) for i in range(0, len(tiles), cols)]
    full = np.concatenate(rows[::-1], axis=0)          # Blender images start at the bottom row
    img = bpy.data.images.new('sheet', full.shape[1], full.shape[0], alpha=True)
    img.pixels.foreach_set(full.ravel())
    img.filepath_raw, img.file_format = str(out / file), 'PNG'
    img.save()
    print('render', img.filepath_raw)


if __name__ == '__main__':
    main()
