"""The wrench (#395): a chunky two-ended tool, item model of content/items/wrench.json.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/wrench.py -- --out content/ship/starter_trial

Run after interior.py: it checks the wrench on its hook (node `wrench_hook` of interior.glb).
wrench.glb: metres, origin at the centre of the item box's bottom face (items.rs hangs a model half
extents[1] under the box centre), length along Z with the jaw head toward -Z, inside the item's
extents 0.08 x 0.04 x 0.32. One draw (palette).
"""
import argparse
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import palette  # noqa: E402
import mesh_kit as K  # noqa: E402

EXTENTS = (0.08, 0.04, 0.32)                 # content/items/wrench.json
K.R.MATERIALS.update({
    'starter_tool_orange': ('ff8c1a', 0.6, 0.0, 0.0, 1.0),
    'starter_tool_steel': ('dfe4e8', 0.35, 0.4, 0.0, 1.0),
})
ORANGE, STEEL = 'starter_tool_orange', 'starter_tool_steel'


def arc(mesh, mat, cy, r_in, r_out, a0, a1, z0, z1, n):
    """A thick flat ring sector round (0, cy); degrees, 90 = toward the head."""
    ang = [math.radians(a0 + (a1 - a0) * i / n) for i in range(n + 1)]
    pts = [(r * math.cos(a), cy + r * math.sin(a), z) for z in (z0, z1) for r in (r_in, r_out) for a in ang]
    k = n + 1
    faces = []
    for i in range(n):
        faces += [(i, i + 1, k + i + 1, k + i),                                   # under
                  (2 * k + i, 3 * k + i, 3 * k + i + 1, 2 * k + i + 1),           # top
                  (i, 2 * k + i, 2 * k + i + 1, i + 1),                           # inner
                  (k + i, k + i + 1, 3 * k + i + 1, 3 * k + i)]                   # outer
    faces += [(0, k, 3 * k, 2 * k), (n, 2 * k + n, 3 * k + n, k + n)]             # the two ends
    K.solid(mesh, mat, pts, faces)


def build(coll):
    b = K.Mesh()
    # Open jaw at +Y (glTF -Z), closed ring at the other end, a fat orange grip between.
    arc(b, STEEL, 0.120, 0.017, 0.040, 122.0, 418.0, 0.003, 0.037, 16)
    arc(b, STEEL, -0.130, 0.012, 0.030, 0.0, 360.0, 0.003, 0.037, 16)
    b.box(STEEL, (0.036, 0.200, 0.028), (0.0, -0.008, 0.020))
    b.box(ORANGE, (0.047, 0.118, 0.040), (0.0, -0.026, 0.020))
    for y in (-0.092, 0.040):
        b.box(STEEL, (0.050, 0.010, 0.038), (0.0, y, 0.020))
    return b.finish('wrench', coll)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    out = Path(ap.parse_args(argv).out)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = bpy.data.collections.new('wrench')
    bpy.context.scene.collection.children.link(coll)
    o = build(coll)
    problems = []
    lo = [min(v.co[i] for v in o.data.vertices) for i in range(3)]
    hi = [max(v.co[i] for v in o.data.vertices) for i in range(3)]
    size = (hi[0] - lo[0], hi[2] - lo[2], hi[1] - lo[1])             # glTF x, y, z
    if any(s > e + 1e-5 for s, e in zip(size, EXTENTS)) or lo[2] < -1e-6:
        problems.append(f'wrench {tuple(round(s, 4) for s in size)} (bottom {lo[2]:.4f}) leaves its box {EXTENTS}')
    print('wrench size (x, y, z):', tuple(round(s, 3) for s in size))
    palette.export([o], out / 'wrench.glb')
    # On the hook: the pose Code places it in must not cut the hook, the board or the wall.
    before = set(bpy.data.objects)
    for f in ('interior.glb', 'hull.glb'):
        bpy.ops.import_scene.gltf(filepath=str(out / f))
    bpy.context.view_layer.update()
    new = [x for x in bpy.data.objects if x not in before]
    hook = next(x for x in new if x.name.split('.')[0] == 'wrench_hook')

    def tree(x, m):
        x.data.calc_loop_triangles()
        return BVHTree.FromPolygons([m @ v.co for v in x.data.vertices], [tuple(t.vertices) for t in x.data.loop_triangles])

    mine = tree(o, hook.matrix_world)
    hit = [x.name for x in new if x.type == 'MESH' and mine.overlap(tree(x, x.matrix_world))]
    if hit:
        problems.append(f'the wrench on its hook cuts {hit}')
    head = hook.matrix_world @ Vector((0.0, 0.12, 0.02))
    print(f'hung: origin {tuple(round(v, 3) for v in hook.matrix_world.translation)}, head at {tuple(round(v, 3) for v in head)} (Blender frame), {len(hit)} collisions')
    for p in problems:
        print('PROBLEM:', p)
    print(f'{len(problems)} problem(s)')
    sys.exit(1 if problems else 0)


if __name__ == '__main__':
    main()
