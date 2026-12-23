"""The green "go for the light" sign over the extinguisher (#393): a battery lamp with a bottle on its
lens and a fat arrow pointing down. It burns with the mains off, so the game keeps the glow on.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/extinguisher_lamp.py -- --out content/ship/starter_trial

Run after hull.py and interior.py: the stem is as long as the wall is far. extinguisher_lamp.glb:
metres, origin at the mount point (anchor `extinguisher` + UP), front +Z (glTF), +Y up. One node, two
draws (palette and the emissive `starter_extinguisher_glow`).
"""
import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import palette  # noqa: E402
import reactor as K  # noqa: E402

UP = 1.95   # m over the anchor: LAMP_UP of the Machines lane's hold_fire_view.rs, which mounts it
K.R.MATERIALS.update({
    'starter_extlamp_case': ('2e3138', 0.8, 0.0, 0.0, 1.0),
    'starter_extlamp_cream': ('dbd9c7', 0.6, 0.0, 0.0, 1.0),
    'starter_extinguisher_glow': ('2cff6a', 0.4, 0.0, 3.0, 1.0),
})
CASE, CREAM, GLOW = 'starter_extlamp_case', 'starter_extlamp_cream', 'starter_extinguisher_glow'
FRONT = Matrix.Rotation(math.pi / 2, 4, 'Z')   # turns extrude_x to run front to back


def plate(b, mat, outline, front, back):
    """A flat shape from an (x, z) outline, between two depths (front is the smaller y)."""
    b.extrude_x(mat, [(-x, z) for x, z in outline], front, back, m=FRONT)


def octagon(w, h, c):
    x, z = w / 2, h / 2
    return [(-x + c, -z), (x - c, -z), (x, -z + c), (x, z - c), (x - c, z), (-x + c, z), (-x, z - c), (-x, -z + c)]


def arrow(grow=0.0):
    s, h, g = 0.052 + grow, 0.125 + grow * 1.6, grow
    return [(-s, -0.095), (s, -0.095), (s, -0.170 + g), (h, -0.170 + g), (0.0, -0.285 - g * 1.6), (-h, -0.170 + g), (-s, -0.170 + g)]


def build(coll, wall):
    """`wall`: distance from the mount point back to the bulkhead."""
    b = K.Mesh()
    plate(b, CASE, octagon(0.38, 0.22, 0.045), -0.055, 0.0)                 # housing
    plate(b, GLOW, octagon(0.32, 0.165, 0.035), -0.072, -0.050)             # lens
    b.box(CASE, (0.42, 0.095, 0.022), (0, -0.045, 0.118))                   # hood
    b.box(CASE, (0.16, 0.06, 0.055), (-0.07, -0.03, 0.155))                 # its own battery
    b.box(CREAM, (0.028, 0.064, 0.059), (-0.07, -0.03, 0.155))              # taped on
    # A bottle on the lens: body, neck, handle and hose, dark on green.
    plate(b, CASE, [(-0.028, -0.062), (0.028, -0.062), (0.028, 0.022), (0.014, 0.038), (-0.014, 0.038), (-0.028, 0.022)], -0.078, -0.070)
    b.box(CASE, (0.018, 0.008, 0.022), (0, -0.074, 0.046))
    b.box(CASE, (0.062, 0.008, 0.013), (0.012, -0.074, 0.060))
    plate(b, CASE, [(-0.010, 0.050), (-0.052, 0.030), (-0.058, -0.012), (-0.046, -0.012), (-0.041, 0.022), (-0.008, 0.038)], -0.078, -0.070)
    plate(b, CASE, arrow(0.016), -0.040, -0.006)
    plate(b, GLOW, arrow(), -0.064, -0.035)
    if wall > 0.004:
        for x in (-0.11, 0.11):
            b.box(CASE, (0.05, wall - 0.002, 0.08), (x, (wall - 0.002) / 2, 0))
    return b.finish('extinguisher_lamp', coll)


def tree(o, m):
    o.data.calc_loop_triangles()
    return BVHTree.FromPolygons([m @ v.co for v in o.data.vertices], [tuple(t.vertices) for t in o.data.loop_triangles])


def main():
    argv = sys.argv[sys.argv.index('--') + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', required=True)
    out = Path(ap.parse_args(argv).out)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    coll = bpy.context.scene.collection
    anchor = json.loads((out / 'geometry.json').read_text())['anchors']['extinguisher']
    at = Vector(anchor['at']) + Vector((0, UP, 0))
    mount = Vector(H.g2b(at))
    fwd = (Vector(H.g2b(at + Vector(anchor['forward']))) - mount).normalized()
    for f in ('interior.glb', 'hull.glb'):
        bpy.ops.import_scene.gltf(filepath=str(out / f))
    bpy.context.view_layer.update()
    ship = [(o, tree(o, o.matrix_world)) for o in bpy.data.objects if o.type == 'MESH']
    side = Vector((0, 0, 1)).cross(fwd)
    hits = []
    for x in (-0.11, 0.11):
        start = mount + side * x + fwd * 0.3
        ds = [h[3] for h in (t.ray_cast(start, -fwd, 1.0) for _, t in ship) if h[0] is not None]
        hits.append(min(ds) - 0.3 if ds else 0.0)
    wall = max(0.0, min(hits))
    o = build(coll, wall)
    palette.export([o], out / 'extinguisher_lamp.glb')
    # Blender front is -y; turn it onto the anchor's forward.
    place = Matrix.Translation(mount) @ Vector((0, -1, 0)).rotation_difference(fwd).to_matrix().to_4x4()
    mine = tree(o, place)
    cut = [x.name for x, t in ship if mine.overlap(t)]
    tris = sum(len(p.vertices) - 2 for p in o.data.polygons)
    print(f'extinguisher_lamp: {tris} triangles, {len(o.data.materials)} draws, wall {wall:.3f} m behind the mount (rays {[round(h, 3) for h in hits]}), cuts {cut}')
    if cut:
        print(f'PROBLEM: the lamp cuts {cut}')
    print(f'{int(bool(cut))} problem(s)')
    sys.exit(1 if cut else 0)


if __name__ == '__main__':
    main()
