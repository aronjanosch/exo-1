"""Floating islands (spike 17, piece 5): a torn-out piece of ground.

This script is the only source of the island models. Blender units are metres, up is +Z
(glTF +Y). The origin lies on the level landing place on top, at its height.

Each island is written twice: `<id>.glb` to look at, and `<id>.col.json`, a coarser closed
mesh in glTF axes that the game uses for collision and for the height of the ground on top.
Both come from the same functions; the script checks that the tops agree within 0.5 m.

Run headless:
    blender -b -P art/islands/island.py -- --out content/islands [--renders DIR]
"""

import json
import math
import os
import random
import sys

import bmesh
import bpy
from mathutils import Vector, noise
from mathutils.bvhtree import BVHTree

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "props"))
import props  # noqa: E402

GRASS = (0.30, 0.40, 0.17)
SOIL = (0.36, 0.27, 0.18)
ROCK = (0.46, 0.41, 0.36)
ROCK_DARK = (0.30, 0.26, 0.24)
ROCK_PALE = (0.58, 0.52, 0.44)

# id: radius, depth of the underside, half width of the level place, seed.
ISLANDS = {"island_main": {"radius": 150.0, "depth": 130.0, "level": 32.0, "seed": 11}}


class Shape:
    def __init__(self, radius, depth, level, seed):
        self.radius, self.depth, self.level, self.seed = radius, depth, level, seed
        self.off = Vector((seed * 17.3, seed * 5.1, seed * 9.7))

    def n(self, x, y, z, scale):
        return noise.noise(Vector((x, y, z)) / scale + self.off)

    def rim(self, a):
        """Radius of the edge at angle `a`: lobes, bites and a fine break."""
        c, s = math.cos(a), math.sin(a)
        return self.radius * (1.0 + 0.20 * self.n(c, s, 0.0, 0.55) + 0.09 * self.n(c, s, 3.0, 0.2) + 0.04 * self.n(c, s, 7.0, 0.07))

    def top(self, x, y, t):
        """Height of the top at (x, y), `t` of the way to the edge: gently rolling, level in
        the middle, falling a little towards the edge."""
        h = 7.0 * self.n(x, y, 0.0, 70.0) + 2.0 * self.n(x, y, 5.0, 28.0) + 2.0
        h -= 5.0 * max(0.0, (t - 0.8) / 0.2) ** 2
        out = max(abs(x), abs(y)) - self.level
        w = min(1.0, max(0.0, out / 28.0))
        return h * w * w * (3.0 - 2.0 * w)

    def under(self, x, y, t):
        """Height of the underside: a downward ridge along x, rough."""
        ridge = 0.5 + 0.5 * math.exp(-(y / (0.42 * self.radius)) ** 2)
        hang = (1.0 - t ** 1.7) * ridge
        rough = 0.30 * self.n(x, y, 11.0, 45.0) + 0.16 * self.n(x, y, 13.0, 17.0)
        return -14.0 - self.depth * hang * (1.0 + rough) - 8.0 * self.n(x, y, 17.0, 22.0)


def band(z):
    """Rock layers, so that the sides read as cut ground."""
    k = math.floor((z + 2.0 * math.sin(z * 0.13)) / 9.0) % 3
    return (ROCK, ROCK_DARK, ROCK_PALE)[k]


def body(shape, angles, top_rings, under_rings):
    """The closed body: top, broken edge, underside. Returns (verts, [(tri, colour, is_top)])."""
    verts, faces = [], []

    def add(p):
        verts.append(Vector(p))
        return len(verts) - 1

    dirs = [(math.cos(math.tau * i / angles), math.sin(math.tau * i / angles)) for i in range(angles)]
    rims = [shape.rim(math.tau * i / angles) for i in range(angles)]

    def ring(t, z_of, jitter=0.0, rng=None):
        out = []
        for (c, s), r in zip(dirs, rims):
            rr = r * t * (1.0 + (rng.uniform(-jitter, jitter) if rng else 0.0))
            x, y = c * rr, s * rr
            out.append(add((x, y, z_of(x, y, t))))
        return out

    def join(low, high, colour, is_top):
        for i in range(angles):
            j = (i + 1) % angles
            for tri in ((low[i], low[j], high[j]), (low[i], high[j], high[i])):
                z = sum(verts[v].z for v in tri) / 3.0
                faces.append((tri, colour(z), is_top))

    rng = random.Random(shape.seed)
    centre = add((0.0, 0.0, shape.top(0.0, 0.0, 0.0)))
    tops = [ring(((k + 1) / top_rings) ** 0.8, shape.top) for k in range(top_rings)]
    for i in range(angles):
        faces.append(((centre, tops[0][i], tops[0][(i + 1) % angles]), GRASS, True))
    for k, (inner, outer) in enumerate(zip(tops, tops[1:])):
        join(outer, inner, lambda _z, k=k: SOIL if k == len(tops) - 2 else GRASS, True)
    # The torn edge: a soil lip and a ragged face down to the underside.
    edge = tops[-1]
    lip = ring(0.985, lambda x, y, t: shape.top(x, y, 1.0) - 5.0, 0.015, rng)
    face = ring(0.955, lambda x, y, t: -13.0 + 4.0 * shape.n(x, y, 23.0, 14.0), 0.045, rng)
    join(lip, edge, lambda _z: SOIL, False)
    join(face, lip, band, False)
    low = face
    for k in range(under_rings):
        t = 0.93 * (1.0 - (k + 1) / (under_rings + 1))
        nxt = ring(t, shape.under, 0.06, rng)
        join(nxt, low, band, False)
        low = nxt
    bottom = add((0.0, 0.0, shape.under(0.0, 0.0, 0.0) - 6.0))
    for i in range(angles):
        faces.append(((bottom, low[(i + 1) % angles], low[i]), ROCK_DARK, False))
    return verts, faces


def ribs(shape, verts, faces, count=26):
    """Hanging ribs: tapered prisms from inside the underside, pointing down."""
    rng = random.Random(shape.seed + 1)
    for k in range(count):
        a, t = rng.uniform(0.0, math.tau), math.sqrt(rng.uniform(0.0, 0.55))
        r = shape.rim(a) * t
        x, y = math.cos(a) * r, math.sin(a) * r
        root = shape.under(x, y, t) + 16.0
        length = rng.uniform(34.0, 72.0) * (1.0 - 0.5 * t)
        wide, thin = rng.uniform(7.0, 15.0), rng.uniform(4.0, 8.0)
        turn = a + rng.uniform(-0.4, 0.4)
        lean = (rng.uniform(-6.0, 6.0), rng.uniform(-6.0, 6.0))
        rings = []
        for depth, shrink in ((0.0, 1.0), (0.45, 0.72), (1.0, 0.16)):
            ring = []
            for i in range(5):
                b = math.tau * i / 5 + rng.uniform(-0.2, 0.2)
                px, py = math.cos(b) * wide * shrink, math.sin(b) * thin * shrink
                verts.append(Vector((x + lean[0] * depth + px * math.cos(turn) - py * math.sin(turn), y + lean[1] * depth + px * math.sin(turn) + py * math.cos(turn), root - length * depth)))
                ring.append(len(verts) - 1)
            rings.append(ring)
        colour = (ROCK, ROCK_DARK, ROCK_PALE)[k % 3]
        for upper, lower in zip(rings, rings[1:]):
            for i in range(5):
                j = (i + 1) % 5
                faces.append(((lower[i], lower[j], upper[j]), colour, False))
                faces.append(((lower[i], upper[j], upper[i]), colour, False))
        for i in range(1, 4):
            faces.append(((rings[0][0], rings[0][i], rings[0][i + 1]), colour, False))
            faces.append(((rings[-1][0], rings[-1][i + 1], rings[-1][i]), colour, False))


def build(shape, angles, top_rings, under_rings):
    verts, faces = body(shape, angles, top_rings, under_rings)
    ribs(shape, verts, faces)
    return verts, faces


def to_object(name, verts, faces):
    bm = bmesh.new()
    made = [bm.verts.new(v) for v in verts]
    for tri, colour, _ in faces:
        props.paint(bm, [bm.faces.new([made[i] for i in tri])], colour)
    return props.finish(bm, name)


def disagreement(seen, col):
    """Largest height difference between the two tops, over points of the seen one."""
    verts, faces = col
    tree = BVHTree.FromPolygons(verts, [tri for tri, _, top in faces if top])
    worst = 0.0
    for tri, _, top in seen[1]:
        if not top:
            continue
        for w in ((1 / 3, 1 / 3, 1 / 3), (0.5, 0.5, 0.0), (0.0, 0.5, 0.5)):
            p = sum((seen[0][v] * k for v, k in zip(tri, w)), Vector())
            hit = tree.ray_cast(Vector((p.x, p.y, 500.0)), Vector((0, 0, -1)))[0]
            # Just past the coarser edge there is nothing to compare with.
            if hit is not None:
                worst = max(worst, abs(hit.z - p.z))
    return worst


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--out") + 1]
    renders = argv[argv.index("--renders") + 1] if "--renders" in argv else None
    os.makedirs(out, exist_ok=True)
    for name, spec in ISLANDS.items():
        props.clear()
        shape = Shape(**spec)
        seen = build(shape, 128, 26, 9)
        col = build(shape, 128, 16, 4)
        obj = to_object(name, *seen)
        off = disagreement(seen, col)
        print(f"{name}: {len(seen[1])} triangles, collision {len(col[1])}, tops differ by at most {off:.2f} m")
        if off > 0.5:
            print(f"PROBLEM {name}: tops differ by {off:.2f} m")
        for problem in props.problems_of(obj):
            print(f"PROBLEM {name}: {problem}")
        obj.data.color_attributes.active_color = obj.data.color_attributes["Col"]
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.export_scene.gltf(filepath=os.path.join(out, f"{name}.glb"), export_format="GLB", use_selection=True, export_apply=True,
                                  export_vertex_color="ACTIVE", export_materials="NONE")
        # glTF axes: Blender (x, y, z) is (x, z, -y).
        flat = {
            "verts": [[round(v.x, 3), round(v.z, 3), round(-v.y, 3)] for v in col[0]],
            "tris": [list(tri) for tri, _, _ in col[1]],
            "top": sum(1 for _, _, top in col[1] if top),
        }
        # The top's triangles come first.
        flat["tris"] = [list(t) for t, _, top in col[1] if top] + [list(t) for t, _, top in col[1] if not top]
        with open(os.path.join(out, f"{name}.col.json"), "w") as f:
            json.dump(flat, f, separators=(",", ":"))
        if renders:
            os.makedirs(renders, exist_ok=True)
            props.review(obj, os.path.abspath(os.path.join(renders, f"{name}.png")))


if __name__ == "__main__":
    main()
