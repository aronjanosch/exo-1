"""The extinguisher (#395): the item model of content/items/extinguisher.json, taken off its bracket
with F. Red means fire.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/extinguisher.py -- --out content/ship/starter_trial

Run after hull.py and interior.py: it checks the bottle in its bracket (node `extinguisher_hook` of
interior.glb). extinguisher.glb: metres, origin at the centre of the item box's bottom face (items.rs
hangs a model half extents[1] under the box centre), +Y up, the handle toward +Z, the hose toward -Z,
inside the item's extents 0.18 x 0.52 x 0.18. One draw (palette).
"""
import argparse
import json
import sys
from pathlib import Path

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import palette  # noqa: E402
import mesh_kit as K  # noqa: E402

EXTENTS = (0.18, 0.52, 0.18)                 # content/items/extinguisher.json
K.R.MATERIALS.update({
    'starter_ext_red': ('d8321f', 0.4, 0.0, 0.0, 1.0),
    'starter_ext_white': ('dbd9c7', 0.6, 0.0, 0.0, 1.0),
    'starter_ext_dark': ('2e3138', 0.6, 0.2, 0.0, 1.0),
})
RED, WHITE, DARK = 'starter_ext_red', 'starter_ext_white', 'starter_ext_dark'
TIP = Vector((0.0, -0.075, 0.505))           # the handle's tip (Blender frame): where `extinguisher_grip` aims


def build(coll):
    b = K.Mesh()
    b.revolve(RED, [(0.0, 0.0), (0.062, 0.0), (0.078, 0.016), (0.078, 0.430), (0.056, 0.458), (0.030, 0.466), (0.0, 0.466)], seg=16)
    b.ring(WHITE, 0.0795, 0.076, 0.085, (0, 0, 0.29), seg=16)
    b.cyl(DARK, 0.029, 0.040, (0, 0, 0.482), seg=8)
    b.box(DARK, (0.030, 0.125, 0.022), (0, -0.0225, 0.509))                  # handle: z -0.04 .. 0.085 (glTF)
    K.tube(b, DARK, [(0, 0.015, 0.480), (0, 0.055, 0.485), (0, 0.072, 0.455)], 0.011, n=6)
    b.cyl(DARK, 0.017, 0.055, (0, 0.072, 0.430), seg=8)
    return b.finish('extinguisher', coll)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    out = Path(ap.parse_args(argv).out)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = bpy.data.collections.new('extinguisher')
    bpy.context.scene.collection.children.link(coll)
    o = build(coll)
    problems = []
    lo = [min(v.co[i] for v in o.data.vertices) for i in range(3)]
    hi = [max(v.co[i] for v in o.data.vertices) for i in range(3)]
    size = (hi[0] - lo[0], hi[2] - lo[2], hi[1] - lo[1])             # glTF x, y, z
    if (any(s > e + 1e-5 for s, e in zip(size, EXTENTS)) or lo[2] < -1e-6
            or any(max(-lo[i], hi[i]) > EXTENTS[0] / 2 + 1e-5 for i in (0, 1))):
        problems.append(f'extinguisher {tuple(round(s, 4) for s in size)} leaves its box {EXTENTS}')
    print('extinguisher size (x, y, z):', tuple(round(s, 3) for s in size))
    palette.export([o], out / 'extinguisher.glb')
    # In the bracket: the pose Code places it in must not cut the bracket, the ring or the wall.
    before = set(bpy.data.objects)
    for f in ('interior.glb', 'hull.glb'):
        bpy.ops.import_scene.gltf(filepath=str(out / f))
    bpy.context.view_layer.update()
    new = [x for x in bpy.data.objects if x not in before]
    hook = next(x for x in new if x.name.split('.')[0] == 'extinguisher_hook')

    def tree(x, m):
        x.data.calc_loop_triangles()
        return BVHTree.FromPolygons([m @ v.co for v in x.data.vertices], [tuple(t.vertices) for t in x.data.loop_triangles])

    mine = tree(o, hook.matrix_world)
    hit = [x.name for x in new if x.type == 'MESH' and mine.overlap(tree(x, x.matrix_world))]
    if hit:
        problems.append(f'the extinguisher in its bracket cuts {hit}')
    grip = json.loads((out / 'geometry.json').read_text())['anchors']['extinguisher_grip']['at']
    off = (hook.matrix_world @ TIP - Vector(H.g2b(grip))).length
    if off > 0.03:
        problems.append(f'the handle is {off:.3f} m off the anchor extinguisher_grip')
    print(f'in the bracket: origin {tuple(round(v, 3) for v in hook.matrix_world.translation)}, {len(hit)} collisions, handle {off:.3f} m from extinguisher_grip')
    for p in problems:
        print('PROBLEM:', p)
    print(f'{len(problems)} problem(s)')
    sys.exit(1 if problems else 0)


if __name__ == '__main__':
    main()
