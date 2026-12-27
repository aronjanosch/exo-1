"""Floating islands (spike 17, piece 5): a torn-out piece of ground. Rock and soil only: the
plants, stones and colours come from the planet at run time.

This script is the only source of the island models. Blender units are metres, up is +Z
(glTF +Y). The origin lies on the level landing place on top, at its height.

Each island is written three times: `<id>.glb` to look at, `<id>_far.glb` (at most 5,000
triangles) for far off, and `<id>.col`, the seen mesh again (binary, glTF axes), which the game
uses for collision and for the height of the ground on top: what is seen is what is solid.

A vertex colour marks what the game cannot tell from the shape: red the soil under the turf,
green a dark crack in the rock.

Run headless:
    blender -b -P art/islands/island.py -- --out content/islands [--renders DIR]
"""

import math
import os
import random
import struct
import sys

import bmesh
import bpy
from mathutils import Vector, kdtree, noise

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "props"))
import props  # noqa: E402

# Per model: radius, depth of the keel under the top, half width of the level place, seed, how
# much longer than wide, and the voxel widths (m) of the remesh: seen and far. The game turns
# and scales them by 0.8 to 1.25. `level` is what the landing places need at the smallest scale
# (60 x 60 m on the main one at 0.8, 40 x 40 m on the two middle ones).
ISLANDS = {
    "island_main": {"radius": 160.0, "depth": 195.0, "level": 38.0, "seed": 11, "long": 1.0, "voxel": (3.6, 13.0)},
    "island_mid_a": {"radius": 80.0, "depth": 100.0, "level": 26.0, "seed": 23, "long": 1.0, "voxel": (2.8, 7.0)},
    "island_mid_b": {"radius": 74.0, "depth": 92.0, "level": 26.0, "seed": 37, "long": 1.0, "voxel": (2.8, 7.0)},
    "island_small": {"radius": 36.0, "depth": 58.0, "level": 6.0, "seed": 41, "long": 1.3, "voxel": (2.0, 4.0)},
}
ANGLES = 192


class Shape:
    def __init__(self, radius, depth, level, seed, long, voxel):
        self.radius, self.depth, self.level, self.seed = radius, depth, level, seed
        self.long, self.voxel = long, dict(zip(("seen", "far"), voxel))
        # Lengths below are written for the main island; `k` brings them to this one's size, and
        # `deep` those down the keel.
        self.k, self.deep = radius / 160.0, depth / 195.0
        self.off = Vector((seed * 17.3, seed * 5.1, seed * 9.7))
        # The keel's tip, off centre.
        self.tip = Vector((0.26 * radius, -0.16 * radius, -depth))

    def n(self, x, y, z, scale):
        return noise.noise(Vector((x, y, z)) / scale + self.off)

    def rim(self, a):
        """Radius of the edge at angle `a`: lobes, bites and a fine break."""
        c, s = math.cos(a), math.sin(a)
        oval = 1.0 / math.hypot(c / math.sqrt(self.long), s * math.sqrt(self.long))
        return oval * self.radius * (1.0 + 0.20 * self.n(c, s, 0.0, 0.55) + 0.09 * self.n(c, s, 3.0, 0.2) + 0.04 * self.n(c, s, 7.0, 0.07) + 0.028 * self.n(c, s, 9.0, 0.025))

    def top(self, x, y):
        """Height of the top: rolling, one rise and one hollow, level in the middle. It runs
        out to the edge without falling off, so that the break is sudden."""
        k = self.k
        rise = 7.5 * k * math.exp(-((x + 78.0 * k) ** 2 + (y - 62.0 * k) ** 2) / (48.0 * k) ** 2)
        hollow = -5.5 * k * math.exp(-((x - 72.0 * k) ** 2 + (y + 58.0 * k) ** 2) / (40.0 * k) ** 2)
        h = rise + hollow + 3.2 * k * self.n(x, y, 0.0, 70.0 * k) + 0.8 * self.n(x, y, 5.0, 26.0)
        out = max(abs(x), abs(y)) - self.level
        w = min(1.0, max(0.0, out / (30.0 * k)))
        return h * w * w * (3.0 - 2.0 * w)


def closed(rings, bottom_point=None, top_point=None):
    """A closed solid from rings of equal length, given from the top down."""
    verts, faces = [], []
    n = len(rings[0])
    for ring in rings:
        verts.extend(Vector(p) for p in ring)
    for k in range(len(rings) - 1):
        a, b = k * n, (k + 1) * n
        for i in range(n):
            j = (i + 1) % n
            faces.append((b + i, b + j, a + j, a + i))
    if top_point is None:
        faces.append(tuple(range(n)))
    else:
        verts.append(Vector(top_point))
        faces.extend((len(verts) - 1, i, (i + 1) % n) for i in range(n))
    last = (len(rings) - 1) * n
    if bottom_point is None:
        faces.append(tuple(last + i for i in reversed(range(n))))
    else:
        verts.append(Vector(bottom_point))
        faces.extend((len(verts) - 1, last + (i + 1) % n, last + i) for i in range(n))
    return verts, faces


def slab(shape):
    """The torn-off plate: the top, a lip a few metres thick, the face receding under it."""
    angles = [math.tau * i / ANGLES for i in range(ANGLES)]
    rims = [shape.rim(a) for a in angles]

    def ring(share, z, inset=lambda _a: 0.0):
        out = []
        for a, r in zip(angles, rims):
            rr = r * share - inset(a)
            x, y = math.cos(a) * rr, math.sin(a) * rr
            out.append((x, y, z(x, y)))
        return out

    def over(a):
        # How far the face stands back under the lip.
        return (4.0 + 7.0 * max(0.0, shape.n(math.cos(a), math.sin(a), 11.0, 0.12) + 0.35)) * max(0.5, shape.k)

    rings = [ring(k / 14.0, shape.top) for k in range(1, 15)]
    rings.reverse()
    rings = [rings[0]] + [
        ring(1.0, lambda x, y: shape.top(x, y) - 4.0),
        ring(1.0, lambda x, y: shape.top(x, y) - max(6.0, 9.0 * shape.deep), over),
        ring(0.93, lambda x, y: (-24.0 + 8.0 * shape.n(x, y, 23.0, 40.0)) * max(0.45, shape.deep), over),
        ring(0.72, lambda x, y: (-44.0 + 12.0 * shape.n(x, y, 29.0, 50.0)) * max(0.45, shape.deep)),
    ]
    verts, faces = closed(rings, bottom_point=(0.0, 0.0, -56.0 * max(0.45, shape.deep)))
    # The top is its own grid inside the outer ring.
    n = ANGLES
    faces = [f for f in faces if f != tuple(range(n))]
    inner = [ring(k / 14.0, shape.top) for k in range(1, 14)]
    start = len(verts)
    for r in inner:
        verts.extend(Vector(p) for p in r)
    verts.append(Vector((0.0, 0.0, shape.top(0.0, 0.0))))
    centre = len(verts) - 1
    faces.extend((centre, start + i, start + (i + 1) % n) for i in range(n))
    for k in range(12):
        a, b = start + k * n, start + (k + 1) * n
        for i in range(n):
            j = (i + 1) % n
            faces.append((a + i, b + i, b + j, a + j))
    a = start + 12 * n
    for i in range(n):
        j = (i + 1) % n
        faces.append((a + i, i, j, a + j))
    return verts, faces


def keel(shape, sides=32):
    """One great mass hanging off centre, narrowing in steps to its tip."""
    levels = [(-16.0, 0.70), (-48.0, 0.56), (-66.0, 0.52), (-78.0, 0.38), (-112.0, 0.30), (-124.0, 0.21), (-160.0, 0.15), (-187.0, 0.075)]
    rings = []
    for z, wide in levels:
        z *= shape.deep
        down = min(1.0, -z / shape.depth)
        centre = Vector((shape.tip.x * down, shape.tip.y * down, 0.0))
        ring = []
        for i in range(sides):
            a = math.tau * i / sides
            r = shape.radius * wide * (1.0 + 0.36 * shape.n(math.cos(a), math.sin(a), z * 0.006, 0.6) + 0.14 * shape.n(math.cos(a), math.sin(a), z * 0.02, 0.25))
            ring.append((centre.x + math.cos(a) * r, centre.y + math.sin(a) * r, z + 9.0 * shape.deep * shape.n(math.cos(a), math.sin(a), z * 0.03, 0.5)))
        rings.append(ring)
    return closed(rings, bottom_point=(shape.tip.x * 1.04, shape.tip.y * 1.04, shape.tip.z))


def rib(shape, angle, reach, low, wide, sides=12):
    """A ridge that runs from under the edge down into the keel."""
    wide *= shape.k
    start = Vector((math.cos(angle), math.sin(angle), 0.0)) * (shape.rim(angle) * reach) + Vector((0.0, 0.0, -26.0 * shape.deep))
    end = Vector((shape.tip.x * low, shape.tip.y * low, -shape.depth * low))
    bend = start.lerp(end, 0.45) + Vector((0.0, 0.0, -18.0 * shape.deep))
    path = [start, start.lerp(bend, 0.5), bend, bend.lerp(end, 0.5), end]
    thick = [0.4, 0.8, 1.0, 1.0, 0.8]
    across = (end - start).cross(Vector((0.0, 0.0, 1.0))).normalized()
    rings = []
    for k, (p, t) in enumerate(zip(path, thick)):
        down = (path[min(k + 1, len(path) - 1)] - path[max(k - 1, 0)]).normalized()
        other = down.cross(across).normalized()
        ring = []
        for i in range(sides):
            a = math.tau * i / sides
            r = wide * t * (1.0 + 0.3 * shape.n(math.cos(a), math.sin(a), angle * 3.0 + k, 0.7))
            ring.append(p + across * (math.cos(a) * r) + other * (math.sin(a) * r * 1.35))
        rings.append(ring)
    return closed(rings)


def solids(shape):
    return [slab(shape), keel(shape),
            rib(shape, 2.55, 0.86, 0.62, 25.0), rib(shape, 4.35, 0.78, 0.50, 21.0), rib(shape, 0.85, 0.74, 0.42, 18.0)]


def mesh_object(name, verts, faces):
    bm = bmesh.new()
    made = [bm.verts.new(v) for v in verts]
    for f in faces:
        bm.faces.new([made[i] for i in f])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    return obj


def remesh(obj, voxel):
    """The union of everything in `obj`, in faces of even size."""
    mod = obj.modifiers.new("remesh", "REMESH")
    mod.mode = "VOXEL"
    mod.voxel_size = voxel
    mod.adaptivity = 0.0
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    obj.modifiers.remove(mod)
    obj.data = mesh


def ledges(shape, obj):
    """Cuts the underside into beds: each stands out or back as a whole, with a break between."""
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.normal_update()
    moves = []
    for v in bm.verts:
        p = v.co
        depth = shape.top(p.x, p.y) - p.z
        # The face right under the lip breaks too, less deeply.
        under = 0.6 * min(1.0, max(0.0, (depth - 1.5) / 3.0)) + 0.4 * min(1.0, max(0.0, (depth - 10.0) / 15.0))
        if under <= 0.0:
            continue
        # Bed number by height, the beds tilted and uneven.
        size = max(0.5, shape.k)
        z = p.z + 0.10 * p.x - 0.06 * p.y + 9.0 * size * shape.n(p.x, p.y, 41.0, 90.0 * size)
        bed = math.floor(z / (19.0 * size))
        inside = z / (19.0 * size) - bed
        out = 10.0 * shape.n(bed * 3.1, math.atan2(p.y, p.x) * 3.5, 43.0, 1.0)
        out -= 6.0 * max(0.0, 1.0 - inside / 0.3)
        out += 7.0 * shape.n(p.x, p.y, p.z, 46.0 * size) + 2.0 * shape.n(p.x, p.y, p.z + 47.0, 13.0)
        out *= size
        flat = Vector((v.normal.x, v.normal.y, v.normal.z * 0.35))
        moves.append((v, flat * out * under))
    for v, d in moves:
        v.co += d
    for v in bm.verts:
        p = v.co
        # Hard shelves: under each the rock stands back at once, deeper on one flank than the other.
        for level, deep, turn in ((-0.20, 11.0, 0.4), (-0.42, 9.0, 2.9), (-0.66, 8.0, 5.0)):
            z0 = level * shape.depth + 0.07 * p.x - 0.05 * p.y
            below = z0 - p.z
            deep *= max(0.5, shape.k)
            if 0.0 < below < 16.0 * max(0.5, shape.k):
                side = 0.5 + 0.5 * math.cos(math.atan2(p.y - shape.tip.y * -level, p.x - shape.tip.x * -level) - turn)
                flat = Vector((v.normal.x, v.normal.y, 0.0))
                p -= flat * (deep * side * (1.0 - below / (16.0 * max(0.5, shape.k))))
        # The keel ends in a break, not in a knob.
        floor = max(-0.90 * shape.depth + 0.55 * (p.x - shape.tip.x), -0.93 * shape.depth - 0.45 * (p.y - shape.tip.y))
        if p.z < floor:
            p.z = floor + 2.5 * shape.n(p.x, p.y, 61.0, 7.0)
    bm.to_mesh(obj.data)
    bm.free()


def snap_top(shape, obj, voxel):
    """Puts the top back onto its exact heights: the remesh rounds by about a voxel."""
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.normal_update()
    for v in bm.verts:
        h = shape.top(v.co.x, v.co.y)
        if v.co.z > h - 0.8 * voxel and v.normal.z > 0.45:
            v.co.z = h
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(obj.data)
    bm.free()


def build(shape, kind):
    voxel = shape.voxel[kind]
    verts, faces = [], []
    for part_v, part_f in solids(shape):
        base = len(verts)
        verts.extend(part_v)
        faces.extend(tuple(base + i for i in f) for f in part_f)
    obj = mesh_object(kind, verts, faces)
    remesh(obj, voxel)
    ledges(shape, obj)
    remesh(obj, voxel)
    snap_top(shape, obj, voxel)
    if kind == "seen":
        refine_brink(shape, obj)
        ragged(shape, obj)
    break_brink(shape, obj)
    if kind == "seen":
        notch(shape, obj)
    return obj


def is_top(shape, mesh, poly):
    return poly.normal.z > 0.5 and all(mesh.vertices[i].co.z > shape.top(mesh.vertices[i].co.x, mesh.vertices[i].co.y) - 1.2 for i in poly.vertices)


def brink_points(shape, obj):
    """The vertices where the ground breaks off: on a ground face and on one that is not."""
    mesh = obj.data
    ground, other = set(), set()
    for p in mesh.polygons:
        (ground if is_top(shape, mesh, p) else other).update(p.vertices)
    return ground & other


def refine_brink(shape, obj):
    """Finer faces within a few metres of the break."""
    brink = brink_points(shape, obj)
    near = kdtree.KDTree(len(brink))
    for i in brink:
        near.insert(obj.data.vertices[i].co, i)
    near.balance()
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    edges = [e for e in bm.edges if near.find((e.verts[0].co + e.verts[1].co) / 2.0)[2] < 7.0]
    bmesh.ops.subdivide_edges(bm, edges=edges, cuts=2, use_grid_fill=True)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(obj.data)
    bm.free()


def ragged(shape, obj):
    """Pushes the break in and out by some metres, the ground with it."""
    mesh = obj.data
    brink = brink_points(shape, obj)
    near = kdtree.KDTree(len(brink))
    for i in brink:
        near.insert(mesh.vertices[i].co, i)
    near.balance()
    moves = []
    for v in mesh.vertices:
        p = v.co
        below = shape.top(p.x, p.y) - p.z
        if below > 14.0:
            continue
        d = near.find(p)[2]
        if d > 9.0:
            continue
        # Outwards from the island's middle: two sizes of bite, a few metres each.
        push = 4.6 * shape.n(p.x, p.y, 71.0, 6.5) + 2.2 * shape.n(p.x, p.y, 73.0, 2.8)
        fade = (1.0 - d / 9.0) * (1.0 - max(0.0, below - 4.0) / 10.0)
        out = Vector((p.x, p.y, 0.0)).normalized()
        moves.append((v.index, out * (max(-4.0, min(4.0, push)) * fade)))
    for i, d in moves:
        mesh.vertices[i].co += d
    mesh.update()


def straight_runs(shape, obj):
    """The stretches of the break that stay within 0.6 m of a straight line, as (length, its
    middle vertex), and the break's whole length."""
    mesh = obj.data
    ground = [p for p in mesh.polygons if is_top(shape, mesh, p)]
    count = {}
    for p in ground:
        for a, b in p.edge_keys:
            count[(a, b)] = count.get((a, b), 0) + 1
    links = {}
    for (a, b), n in count.items():
        if n == 1:
            links.setdefault(a, []).append(b)
            links.setdefault(b, []).append(a)
    # Every stretch along those edges, walked without jumps.
    seen, runs, total = set(), [], 0.0
    for start in sorted(links, key=lambda v: len(links[v])):
        if start in seen:
            continue
        walk, at = [start], start
        seen.add(start)
        while True:
            step = [n for n in links[at] if n not in seen]
            if not step:
                break
            at = step[0]
            seen.add(at)
            walk.append(at)
        pts = [mesh.vertices[i].co.xy for i in walk]
        total += sum((b - a).length for a, b in zip(pts, pts[1:]))
        for i in range(len(pts)):
            for j in range(i + 1, len(pts)):
                a, b = pts[i], pts[j]
                line = b - a
                if line.length < 1e-6:
                    break
                if any(abs(line.cross(pts[k] - a)) / line.length > 0.6 for k in range(i + 1, j)):
                    break
                runs.append((line.length, walk[(i + j) // 2]))
    return runs, total


def longest_straight(shape, obj):
    runs, total = straight_runs(shape, obj)
    return max(length for length, _ in runs), total


def notch(shape, obj, longest=7.5):
    """Bites or bulges the middle of every run of the break that is still too straight."""
    mesh = obj.data
    for _ in range(8):
        runs = sorted((r for r in straight_runs(shape, obj)[0] if r[0] > longest), reverse=True)
        if not runs:
            return
        done = []
        for _, middle in runs:
            at = mesh.vertices[middle].co.copy()
            if any((at - d).length < 5.0 for d in done):
                continue
            done.append(at)
            out = Vector((at.x, at.y, 0.0)).normalized() * (1.7 if shape.n(at.x, at.y, 79.0, 3.0) > 0.0 else -1.7)
            for v in mesh.vertices:
                d = (v.co - at).length
                if d < 3.2:
                    v.co += out * (1.0 - d / 3.2)
        mesh.update()


def break_brink(shape, obj):
    """Lets the outermost ground sag, unevenly: from where one stands, a short broken edge
    shows before the depth."""
    mesh = obj.data
    for i in brink_points(shape, obj):
        v = mesh.vertices[i].co
        v.z -= max(0.1, 0.5 + 1.0 * shape.n(v.x, v.y, 53.0, 6.0))
    mesh.update()


def mark(shape, obj):
    """Vertex colours (red soil, green crack) and sharp edges where the rock breaks."""
    mesh = obj.data
    brink = brink_points(shape, obj)
    near = kdtree.KDTree(len(brink))
    for i in brink:
        near.insert(mesh.vertices[i].co, i)
    near.balance()
    layer = mesh.color_attributes.new("Col", "FLOAT_COLOR", "POINT")
    for i, v in enumerate(mesh.vertices):
        p = v.co
        below = shape.top(p.x, p.y) - p.z
        soil = 1.0 if 0.4 < below < 3.8 + 1.5 * shape.n(p.x, p.y, 51.0, 11.0) else 0.0
        # The turf stops short of the break, raggedly.
        if below < 3.8 and near.find(p)[2] < 0.5:
            soil = 0.45 + 0.55 * max(0.0, shape.n(p.x, p.y, 57.0, 9.0))
        # Cracks: the thin zero lines of a noise stretched downwards.
        line = abs(noise.noise(Vector((p.x / 34.0, p.y / 34.0, p.z / 90.0)) + shape.off))
        crack = max(0.0, 1.0 - line / 0.07) if below > 6.0 else 0.0
        layer.data[i].color = (soil, crack, 0.0, 1.0)
    mesh.color_attributes.active_color = layer
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    mesh.set_sharp_from_angle(angle=math.radians(24.0))


def export(obj, path):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=True,
                              export_vertex_color="ACTIVE", export_materials="NONE")


def slivers(mesh):
    """Triangles longer than six times their height."""
    n = 0
    for p in mesh.polygons:
        a, b, c = (mesh.vertices[i].co for i in p.vertices)
        longest = max((a - b).length, (b - c).length, (c - a).length)
        area = (b - a).cross(c - a).length / 2.0
        n += area < 1e-6 or longest * longest / (2.0 * area) > 6.0
    return n


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--out") + 1]
    renders = argv[argv.index("--renders") + 1] if "--renders" in argv else None
    os.makedirs(out, exist_ok=True)
    only = argv[argv.index("--only") + 1] if "--only" in argv else None
    for name, spec in ISLANDS.items():
        if only and name != only:
            continue
        props.clear()
        shape = Shape(**spec)
        seen, far = build(shape, "seen"), build(shape, "far")
        for obj in (seen, far):
            mark(shape, obj)
        mesh = seen.data
        tris = [(list(p.vertices), is_top(shape, mesh, p)) for p in mesh.polygons]
        lowest = min(v.co.z for v in seen.data.vertices)
        wide = max(v.co.x for v in seen.data.vertices) - min(v.co.x for v in seen.data.vertices)
        print(f"{name}: seen {len(seen.data.polygons)} triangles ({slivers(seen.data)} slivers), far {len(far.data.polygons)}, "
              f"{sum(1 for _, top in tris if top)} of them ground; longest straight brink {longest_straight(shape, seen)[0]:.1f} m of {longest_straight(shape, seen)[1]:.0f} m; {wide:.0f} m wide, keel {-lowest:.0f} m ({-lowest / wide:.2f} of the width)")
        if len(far.data.polygons) > 5000:
            print(f"PROBLEM {name}: far mesh has {len(far.data.polygons)} triangles")
        if longest_straight(shape, seen)[0] > 8.0:
            print(f"PROBLEM {name}: the brink runs straight for {longest_straight(shape, seen)[0]:.1f} m")
        export(seen, os.path.join(out, f"{name}.glb"))
        export(far, os.path.join(out, f"{name}_far.glb"))
        # glTF axes: Blender (x, y, z) is (x, z, -y). The top's triangles come first.
        # Little endian: vertex, triangle and ground triangle counts, then three f32 per vertex
        # and three u32 per triangle.
        ordered = [t for t, top in tris if top] + [t for t, top in tris if not top]
        with open(os.path.join(out, f"{name}.col"), "wb") as f:
            f.write(struct.pack("<3I", len(mesh.vertices), len(ordered), sum(1 for _, top in tris if top)))
            for v in mesh.vertices:
                f.write(struct.pack("<3f", v.co.x, v.co.z, -v.co.y))
            for t in ordered:
                f.write(struct.pack("<3I", *t))
        if renders:
            os.makedirs(renders, exist_ok=True)
            seen.data.materials.clear()
            props.review(seen, os.path.abspath(os.path.join(renders, f"{name}.png")))


if __name__ == "__main__":
    main()
