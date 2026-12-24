"""Rock formations a heightfield cannot make (spike 15): overhangs, leaning and balanced rock.

This script is the only source of these models. Blender units are metres; each stands on its
origin, up is +Z (glTF +Y). Vertex colours are near white: the game tints them with the rock of
the region they stand in. Every base reaches below the origin, so it can sit in uneven ground.
The arch of the set is `arch_giant` from props.py.

Run headless:
    blender -b -P art/props/formations.py -- --out content/props [--renders DIR]
"""

import math
import os
import random
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import props  # noqa: E402

LIGHT = (0.95, 0.95, 0.95)
MID = (0.80, 0.80, 0.80)
DARK = (0.62, 0.62, 0.62)


def rock(bm, rng, at, size, rgb, sides=7, turn=0.0, lean=(0.0, 0.0), taper=0.85, rough=0.12):
    """One faceted block: a prism of `sides`, `size` (half x, half y, height), standing at `at`."""
    hx, hy, h = size
    tip = Vector((lean[0], lean[1], h))
    rings = []
    for k, t in enumerate((0.0, 0.34, 0.7, 1.0)):
        shrink = 1.0 + (taper - 1.0) * t
        ring = []
        for i in range(sides):
            a = turn + math.tau * i / sides
            j = 1.0 + rng.uniform(-rough, rough)
            p = Vector((math.cos(a) * hx * shrink * j, math.sin(a) * hy * shrink * j, 0.0))
            z = 0.0 if k == 0 else rng.uniform(-0.04, 0.04) * h
            ring.append(bm.verts.new(Vector(at) + tip * t + p + Vector((0, 0, z))))
        rings.append(ring)
    faces = []
    for low, high in zip(rings, rings[1:]):
        for i in range(sides):
            n = (i + 1) % sides
            faces.append(bm.faces.new((low[i], low[n], high[n], high[i])))
    faces.append(bm.faces.new(list(reversed(rings[0]))))
    faces.append(bm.faces.new(rings[-1]))
    props.paint(bm, faces, rgb)


def rock_leaning(rng):
    """A needle that has tipped: about 40 m, leaning towards +X."""
    bm = bmesh.new()
    rock(bm, rng, (0, 0, -6), (7.5, 6.0, 20), MID, lean=(4.0, 0.5), taper=0.72)
    rock(bm, rng, (3.6, 0.4, 13), (5.2, 4.3, 17), LIGHT, turn=0.4, lean=(5.5, -0.4), taper=0.6)
    rock(bm, rng, (8.8, 0.1, 29), (2.9, 2.6, 13), MID, turn=0.9, lean=(4.4, 0.3), taper=0.3)
    rock(bm, rng, (-5.0, 3.0, -4), (3.4, 2.8, 9), DARK, sides=6, taper=0.6)
    return props.finish(bm, "rock_leaning")


def rock_overhang(rng):
    """A shelf that juts over a cliff: the origin sits on the brink, +X is out over the drop.
    The root reaches back and down into the ground."""
    bm = bmesh.new()
    rock(bm, rng, (-7, 0, -8), (9.0, 8.0, 7), DARK, sides=8, lean=(2.0, 0.0), taper=1.0)
    rock(bm, rng, (-4, 0, -2), (10.5, 9.0, 3.2), MID, sides=8, lean=(2.5, 0.0), taper=1.08)
    rock(bm, rng, (1, 0.5, 0.8), (11.5, 7.5, 2.6), LIGHT, sides=9, turn=0.3, lean=(1.5, 0.0), taper=0.92)
    rock(bm, rng, (-7, -2, 3.0), (4.0, 3.5, 3.0), MID, sides=6, taper=0.7)
    return props.finish(bm, "rock_overhang")


def rock_balanced(rng):
    """A boulder far too big for its neck: about 17 m."""
    bm = bmesh.new()
    rock(bm, rng, (0, 0, -3), (5.0, 4.6, 6), DARK, taper=0.6)
    rock(bm, rng, (0.2, 0.0, 2.6), (2.0, 1.8, 4.6), MID, sides=6, lean=(0.5, 0.2), taper=0.8)
    rock(bm, rng, (0.9, 0.3, 6.8), (6.6, 5.6, 4.0), LIGHT, sides=8, turn=0.2, taper=1.12, rough=0.18)
    rock(bm, rng, (0.6, 0.2, 10.6), (6.2, 5.2, 3.6), MID, sides=8, turn=0.6, lean=(-0.6, 0.0), taper=0.45, rough=0.18)
    return props.finish(bm, "rock_balanced")


def rock_stack(rng):
    """A pillar of worn drums, like a sea stack: about 34 m."""
    bm = bmesh.new()
    z = -5.0
    for i, (r, h) in enumerate(((7.4, 10), (5.6, 5), (6.6, 8), (4.4, 4), (5.6, 7), (3.2, 4), (4.0, 5))):
        off = (rng.uniform(-0.8, 0.8), rng.uniform(-0.8, 0.8))
        rock(bm, rng, (off[0], off[1], z), (r, r * rng.uniform(0.8, 0.95), h), (MID, DARK, LIGHT)[i % 3], sides=8, turn=rng.random(), taper=rng.uniform(0.82, 1.05))
        z += h * 0.96
    return props.finish(bm, "rock_stack")


def rock_slabs(rng):
    """Tilted slabs leaning on one another: about 14 m."""
    bm = bmesh.new()
    z = -3.0
    for i in range(5):
        r = 11.0 - i * 1.6
        rock(bm, rng, (rng.uniform(-1.5, 1.5) + i * 0.8, rng.uniform(-1.5, 1.5), z), (r, r * 0.7, 3.4), (MID, LIGHT, DARK)[i % 3], sides=6, turn=rng.random() * 2.0, lean=(1.6, 0.4), taper=0.94)
        z += 3.1
    return props.finish(bm, "rock_slabs")


PIECES = [rock_leaning, rock_overhang, rock_balanced, rock_stack, rock_slabs]
BUDGET = 600


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--out") + 1]
    renders = argv[argv.index("--renders") + 1] if "--renders" in argv else None
    os.makedirs(out, exist_ok=True)
    for make in PIECES:
        props.clear()
        obj = make(random.Random(make.__name__))
        triangles = sum(len(p.vertices) - 2 for p in obj.data.polygons)
        print(f"{obj.name}: {triangles} triangles")
        if triangles > BUDGET:
            print(f"PROBLEM {obj.name}: {triangles} triangles, budget {BUDGET}")
        for problem in props.problems_of(obj):
            print(f"PROBLEM {obj.name}: {problem}")
        path = os.path.join(out, f"{obj.name}.glb")
        obj.data.color_attributes.active_color = obj.data.color_attributes["Col"]
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=True,
                                  export_vertex_color="ACTIVE", export_materials="NONE")
        if renders:
            os.makedirs(renders, exist_ok=True)
            props.review(obj, os.path.abspath(os.path.join(renders, f"{obj.name}.png")))


if __name__ == "__main__":
    main()
