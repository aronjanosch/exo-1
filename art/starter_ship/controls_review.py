"""The controls one by one and in every pose, for service_review.py --controls: three-quarter, top and
night views of the model alone, and the view from its standing spot in the ship.
"""
import json
import math

import bpy
import numpy as np
from mathutils import Vector

import controls
import hull_layout as H
import reactor
import service_review as S

LIT = controls.LIT_GLOW
SLOT_POSES = {'empty': {'pose': {}, 'glow': {}}, 'seated': {'pose': {}, 'glow': {'lamp_slot_1': LIT}}}   # slot 1 takes the canister
# Lens from the standing spot and of the three-quarter view.
LENS = {'start_stand': (12.5, 30), 'scram': (27, 45), 'coolant_pump': (22, 38), 'slots': (28, 45)}
# model: (stand-off anchor, centre of interest in the model's frame (game axes), radius to frame, poses)
SETS = {
    'start_stand': ('start_stand_use', (0.0, 1.2, 0.0), 1.05, controls.POSES['start_stand']),
    'scram': ('scram_use', (0.0, 1.05, -0.05), 0.55, controls.POSES['scram']),
    'coolant_pump': ('coolant_pump_use', (0.05, 0.85, 0.1), 0.6, controls.POSES['coolant_pump']),
    'slots': ('canister_use', None, 0.55, SLOT_POSES),
}


def slot_centre(geo):
    a, b = geo['anchors']['canister_1']['at'], geo['anchors']['canister_2']['at']
    return [(p + q) / 2 for p, q in zip(a, b)]


def canisters(parts, on):
    objs = [o for o in bpy.data.objects if o.name.startswith('canister_antimatter')]
    for o in objs:
        o.hide_render = not on


def view(name, eye, tgt, **kw):
    return S.camera(name, dict(eye=tuple(eye), tgt=tuple(tgt), **kw))


def night(on):
    sc = bpy.context.scene
    sc.world.node_tree.nodes['Background'].inputs[1].default_value = 0.02 if on else 0.5
    for o in sc.objects:
        if o.type == 'LIGHT':
            o.hide_render = on


def run(content, rdir):
    geo, parts = S.load_scene(content)
    S.setup(content)
    for name, (use, centre, radius, poses) in SETS.items():
        model = 'reactor' if name == 'slots' else name
        objs = parts[model]
        if name == 'slots':
            tgt = slot_centre(geo)
            front = Vector((math.sin(math.radians(60)), 0.0, math.cos(math.radians(60))))
        else:
            at = geo['anchors'][model]['at']
            tgt = [at[i] + centre[i] for i in range(3)]
            front = Vector((0.0, 0.0, 1.0))
        spot = geo['anchors'][use]['at']
        eye = (spot[0], spot[1] + S.EYE, spot[2])
        # The prime column stands tall behind the desk: look a little higher there.
        eye_cam = view(f'{name}_eye', eye, (tgt[0], tgt[1] + (0.2 if name == 'start_stand' else 0.0), tgt[2]), lens=LENS[name][0])
        # The model alone for the other views.
        others = [o for o in bpy.context.scene.objects if o.type == 'MESH' and not o.hide_render
                  and o not in objs and not o.name.startswith('canister_antimatter')]
        side = Vector((front.z, 0.0, -front.x))
        d = radius * 3.0
        three = view(f'{name}_34', Vector(tgt) + front * d * 0.75 + side * d * 0.6 + Vector((0, d * 0.45, 0)), tgt, lens=LENS[name][1])
        top = view(f'{name}_top', Vector(tgt) + Vector((0, 3.0, 0)) + front * 0.01, tgt, ortho=radius * 3.6)
        files = []

        def shot(tag, cam, pose=None, alone=False):
            rest = S.pose(objs, pose) if pose else None
            canisters(parts, name == 'slots' and tag in ('seated', 'three_quarter', 'top', 'night'))
            for o in others:
                o.hide_render = alone
            path = rdir / f'{name}_{tag}.png'
            S.shoot(cam, path)
            for o in others:
                o.hide_render = False
            if rest is not None:
                S.unpose(objs, rest)
                for part in pose['glow']:
                    S.set_glow(objs, part, (0.16, 0.22, 0.25), 0.0)
            files.append(path)

        last = list(poses.values())[-1]
        shot('three_quarter', three, alone=True)
        shot('top', top, alone=True)
        night(True)
        shot('night', three, last, alone=True)
        night(False)
        shot('eye', eye_cam)
        for tag, pose in poses.items():
            shot(tag, eye_cam, pose)
        sheet(files, rdir / f'sheet_{name}.png')


def sheet(files, path, columns=2):
    """The renders of one control side by side, at half size."""
    tiles = []
    for f in files:
        img = bpy.data.images.load(str(f))
        w, h = img.size
        a = np.empty(w * h * 4, dtype=np.float32)
        img.pixels.foreach_get(a)
        tiles.append(a.reshape(h, w, 4)[::2, ::2])
        bpy.data.images.remove(img)
    h, w = tiles[0].shape[:2]
    rows = (len(tiles) + columns - 1) // columns
    out = np.zeros((rows * h, columns * w, 4), dtype=np.float32)
    out[..., 3] = 1.0
    for i, t in enumerate(tiles):
        r, c = divmod(i, columns)
        y = (rows - 1 - r) * h                      # image rows run bottom up
        out[y:y + h, c * w:(c + 1) * w] = t
    img = bpy.data.images.new('sheet', columns * w, rows * h, alpha=True)
    img.pixels.foreach_set(out.ravel())
    img.filepath_raw = str(path)
    img.file_format = 'PNG'
    img.save()
    bpy.data.images.remove(img)
    print('sheet', path)
