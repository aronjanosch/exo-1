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
ISLANDS = {"island_main": {"radius": 160.0, "depth": 130.0, "level": 32.0, "seed": 11}}


class Shape:
    def __init__(self, radius, depth, level, seed):
        self.radius, self.depth, self.level, self.seed = radius, depth, level, seed
        self.off = Vector((seed * 17.3, seed * 5.1, seed * 9.7))

    def n(self, x, y, z, scale):
        return noise.noise(Vector((x, y, z)) / scale + self.off)

    def rim(self, a):
        """Radius of the edge at angle `a`: lobes, bites and a fine break."""
        c, s = math.cos(a), math.sin(a)
        return self.radius * (1.0 + 0.20 * self.n(c, s, 0.0, 0.55) + 0.09 * self.n(c, s, 3.0, 0.2) + 0.04 * self.n(c, s, 7.0, 0.07) + 0.022 * self.n(c, s, 9.0, 0.024))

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
        rough = 0.75 * self.n(x, y, 11.0, 75.0) + 0.35 * self.n(x, y, 13.0, 28.0) + 0.12 * self.n(x, y, 15.0, 11.0)
        return -14.0 - self.depth * hang * (1.0 + rough) - 8.0 * self.n(x, y, 17.0, 22.0)


def band(z):
    """Rock layers, so that the sides read as cut ground."""
    k = math.floor((z + 2.0 * math.sin(z * 0.13)) / 17.0) % 3
    return (ROCK, ROCK_DARK, ROCK_PALE)[k]


def ground_colour(shape, x, y):
    """The top's cover: two greens with bare soil and pale rock showing through."""
    if max(abs(x), abs(y)) < shape.level:
        return GRASS
    # The soil is washed off towards the brink: bare broken rock there.
    edge = math.hypot(x, y) / shape.rim(math.atan2(y, x))
    if edge + 0.06 * shape.n(x, y, 39.0, 6.0) > 0.955:
        return ROCK_PALE if shape.n(x, y, 41.0, 5.0) > 0.0 else SOIL
    if shape.n(x, y, 31.0, 22.0) > 0.28:
        return ROCK_PALE if shape.n(x, y, 33.0, 9.0) > 0.0 else SOIL
    return (0.38, 0.45, 0.19) if shape.n(x, y, 35.0, 40.0) > 0.1 else GRASS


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
                c = sum((verts[v] for v in tri), Vector()) / 3.0
                if is_top:
                    faces.append((tri, ground_colour(shape, c.x, c.y), True))
                else:
                    # The layers, shaken so that no band runs round the whole body.
                    faces.append((tri, colour(c.z + 14.0 * shape.n(c.x, c.y, 37.0, 35.0)), False))

    rng = random.Random(shape.seed)
    centre = add((0.0, 0.0, shape.top(0.0, 0.0, 0.0)))
    tops = [ring(((k + 1) / top_rings) ** 0.8, shape.top) for k in range(top_rings)]
    for i in range(angles):
        faces.append(((centre, tops[0][i], tops[0][(i + 1) % angles]), GRASS, True))
    for k, (inner, outer) in enumerate(zip(tops, tops[1:])):
        join(outer, inner, lambda _z: GRASS, True)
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


def ribs(shape, verts, faces, count=22):
    """Hanging rock from inside the underside: a few great masses, then ribs."""
    rng = random.Random(shape.seed + 1)
    for k in range(count):
        a, t = rng.uniform(0.0, math.tau), math.sqrt(rng.uniform(0.0, 0.55))
        r = shape.rim(a) * t
        x, y = math.cos(a) * r, math.sin(a) * r
        root = shape.under(x, y, t) + 16.0
        great = k < 6
        length = rng.uniform(55.0, 90.0) * (1.0 - 0.4 * t) if great else rng.uniform(22.0, 55.0) * (1.0 - 0.4 * t)
        wide = rng.uniform(24.0, 40.0) if great else rng.uniform(6.0, 14.0)
        thin = wide * rng.uniform(0.45, 0.75)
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


def block(verts, faces, rng, at, size, colour):
    """A broken block of rock, closed: a squashed icosphere with its corners knocked about."""
    bm = bmesh.new()
    props.add_blob(bm, 1, 1.0, at, size, colour, 0.34, rng)
    bm.verts.ensure_lookup_table()
    bm.verts.index_update()
    base = len(verts)
    verts.extend(v.co.copy() for v in bm.verts)
    for f in bm.faces:
        faces.append((tuple(base + v.index for v in f.verts), colour, False))
    bm.free()


def rubble(shape, verts, faces):
    """Blocks breaking out of the edge below the lip, so that no straight face is left."""
    rng = random.Random(shape.seed + 3)
    for k in range(150):
        a = math.tau * (k + rng.uniform(-0.4, 0.4)) / 150
        r = shape.rim(a) * rng.uniform(0.95, 1.0)
        x, y = math.cos(a) * r, math.sin(a) * r
        w = rng.uniform(3.0, 9.0)
        h = w * rng.uniform(0.5, 1.1)
        z = shape.top(x, y, 1.0) - 2.0 - h * 1.35 - rng.uniform(0.0, 9.0)
        block(verts, faces, rng, (x, y, z), (w, w, h), (ROCK, ROCK_DARK, ROCK_PALE, SOIL)[rng.randrange(4)])


def litter(shape, verts, faces):
    """Stones and tufts on the top, outside the landing place: something for the eye to measure
    by. Small enough to need no collision."""
    rng = random.Random(shape.seed + 4)
    placed = 0
    # Loose stones along the brink, where one stands to look down.
    for k in range(700):
        a = rng.uniform(0.0, math.tau)
        t = rng.uniform(0.955, 0.992)
        r = shape.rim(a) * t
        x, y = math.cos(a) * r, math.sin(a) * r
        w = rng.uniform(0.12, 0.55)
        block(verts, faces, rng, (x, y, shape.top(x, y, t) + w * 0.1), (w, w * rng.uniform(0.6, 1.0), w * 0.55), (ROCK_PALE, ROCK, ROCK_DARK)[k % 3])
    while placed < 2600:
        a, t = rng.uniform(0.0, math.tau), math.sqrt(rng.random())
        r = shape.rim(a) * t * 0.97
        x, y = math.cos(a) * r, math.sin(a) * r
        if max(abs(x), abs(y)) < shape.level + 2.0:
            continue
        placed += 1
        z = shape.top(x, y, t * 0.97)
        if placed % 12 == 0:
            w = rng.uniform(0.3, 1.1)
            block(verts, faces, rng, (x, y, z + w * 0.15), (w, w * rng.uniform(0.6, 1.0), w * 0.55), ROCK_PALE if placed % 2 else ROCK)
            continue
        green = rng.choice(((0.42, 0.50, 0.20), (0.24, 0.34, 0.14), (0.52, 0.48, 0.24)))
        base = len(verts)
        for k in range(3):
            b = k * math.tau / 3 + rng.random()
            tip = (x + math.cos(b) * 0.3, y + math.sin(b) * 0.3, z + rng.uniform(0.35, 0.75))
            verts.extend((Vector((x + math.cos(b + 1.6) * 0.14, y + math.sin(b + 1.6) * 0.14, z - 0.05)), Vector((x + math.cos(b - 1.6) * 0.14, y + math.sin(b - 1.6) * 0.14, z - 0.05)), Vector(tip)))
            # A blade is seen from both sides: its back has its own corners.
            verts.extend([v.copy() for v in verts[-3:]])
            i = base + 6 * k
            faces.append(((i, i + 1, i + 2), green, False))
            faces.append(((i + 4, i + 3, i + 5), green, False))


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


def trees(shape, verts, faces, count):
    """Groves on the top, part of the model: a leaning trunk and two flat layers of leaf. None
    on the landing place or on the outermost ground. They have no collision."""
    rng = random.Random(shape.seed + 2)
    bm = bmesh.new()
    placed = 0
    while placed < count:
        a, t = rng.uniform(0.0, math.tau), math.sqrt(rng.random())
        r = shape.rim(a) * t * 0.93
        x, y = math.cos(a) * r, math.sin(a) * r
        if max(abs(x), abs(y)) < shape.level + 14.0 or shape.n(x, y, 29.0, 55.0) < 0.02 + 0.25 * rng.random():
            continue
        placed += 1
        z = shape.top(x, y, t * 0.93) - 0.3
        height = rng.uniform(5.0, 10.0)
        lean = (rng.uniform(-0.1, 0.1) * height, rng.uniform(-0.1, 0.1) * height)
        props.add_cone_dir(bm, 4, 0.45, 0.25, height * 0.75, (x, y, z), (lean[0], lean[1], height), SOIL, caps=False)
        green = rng.choice(((0.17, 0.30, 0.13), (0.23, 0.36, 0.14), (0.30, 0.39, 0.17)))
        for k, (up, wide) in enumerate(((0.72, 0.42), (0.95, 0.30))):
            props.add_blob(bm, 1, height * wide, (x + lean[0] * up, y + lean[1] * up, z + height * up), (1.0, 1.0, 0.38), green, 0.22, rng)
    layer = props.colour_layer(bm)
    bm.verts.ensure_lookup_table()
    bm.verts.index_update()
    base = len(verts)
    verts.extend(v.co.copy() for v in bm.verts)
    for f in bm.faces:
        colour = tuple(f.loops[0][layer])[:3]
        ids = [base + v.index for v in f.verts]
        for k in range(1, len(ids) - 1):
            faces.append(((ids[0], ids[k], ids[k + 1]), colour, False))
    bm.free()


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
        seen = build(shape, 256, 26, 9)
        col = build(shape, 256, 16, 4)
        off = disagreement(seen, col)
        ground = len(seen[1])
        rubble(shape, *seen)
        for problem in props.problems_of(to_object(f"{name}_body", *seen)):
            print(f"PROBLEM {name}: {problem}")
        litter(shape, *seen)
        trees(shape, *seen, 190)
        obj = to_object(name, *seen)
        print(f"{name}: {ground} triangles of ground, {len(seen[1])} with trees, collision {len(col[1])}, tops differ by at most {off:.2f} m")
        if off > 0.5:
            print(f"PROBLEM {name}: tops differ by {off:.2f} m")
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
