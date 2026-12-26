"""Scatter props (#65): trees, a shrub, rocks, a ground-cover tuft and rare pieces.

This script is the only source of the props (concept repo DECISIONS.md, "Model source").
Blender units are metres; each prop stands on its origin, up is +Z (glTF +Y). Colours are
vertex colours: white parts take the biome tint in the game, darker parts stay darker
(the tint multiplies them). Goofy shapes on purpose. Triangle guide value for small props:
100-1,000 (DECISIONS.md, "Triangle budgets"); ground cover far below that, it is instanced
by the thousand.

Run headless (writes content/props/<id>.glb, renders optional):
    blender -b -P art/props/props.py -- --out content/props [--renders DIR]

The check report prints one line per prop with its triangle count, then a PROBLEM line for
each orientation problem or a prop over its triangle budget (BUDGETS). --renders writes one
three-quarter render (640x480, Workbench, vertex colours) per prop that has a budget.
"""

import argparse
import math
import os
import random
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from mesh_checks import orientation_problems  # noqa: E402

SHARP_ANGLE = math.radians(40)
WHITE = (1.0, 1.0, 1.0)


def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def colour_layer(bm):
    return bm.loops.layers.color.get("Col") or bm.loops.layers.color.new("Col")


def paint(bm, faces, rgb):
    layer = colour_layer(bm)
    for f in faces:
        for loop in f.loops:
            loop[layer] = (*rgb, 1.0)


def add_cone(bm, segments, r1, r2, depth, at, rgb, tilt=(0.0, 0.0)):
    m = Matrix.Translation(Vector(at)) @ Matrix.Rotation(tilt[0], 4, "X") @ Matrix.Rotation(tilt[1], 4, "Y") @ Matrix.Translation((0, 0, depth / 2))
    res = bmesh.ops.create_cone(bm, cap_ends=True, segments=segments, radius1=r1, radius2=r2, depth=depth, matrix=m)
    faces = {f for v in res["verts"] for f in v.link_faces}
    paint(bm, faces, rgb)
    return res["verts"]


def add_blob(bm, subdiv, radius, at, scale, rgb, jitter, rng):
    m = Matrix.Translation(Vector(at)) @ Matrix.Diagonal((*scale, 1.0))
    res = bmesh.ops.create_icosphere(bm, subdivisions=subdiv, radius=radius, matrix=m)
    for v in res["verts"]:
        v.co += (v.co - Vector(at)).normalized() * rng.uniform(-jitter, jitter) * radius
    faces = {f for v in res["verts"] for f in v.link_faces}
    paint(bm, faces, rgb)
    return res["verts"]


def finish(bm, name):
    mesh = bpy.data.meshes.new(name)
    bm.normal_update()
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    for p in mesh.polygons:
        p.use_smooth = True
    mod = obj.modifiers.new("hard edges", "EDGE_SPLIT")
    mod.split_angle = SHARP_ANGLE
    return obj


def add_cone_dir(bm, segments, r1, r2, length, at, direction, rgb, caps=True):
    """A cone from its base at `at`, pointing along `direction`."""
    rot = Vector((0, 0, 1)).rotation_difference(Vector(direction).normalized()).to_matrix().to_4x4()
    m = Matrix.Translation(Vector(at)) @ rot @ Matrix.Translation((0, 0, length / 2))
    res = bmesh.ops.create_cone(bm, cap_ends=caps, segments=segments, radius1=r1, radius2=r2, depth=length, matrix=m)
    paint(bm, {f for v in res["verts"] for f in v.link_faces}, rgb)
    return res["verts"]


def add_uvball(bm, segments, rings, radius, at, scale, rgb):
    """A UV sphere: fewer triangles than an icosphere of the same roundness."""
    m = Matrix.Translation(Vector(at)) @ Matrix.Diagonal((*scale, 1.0))
    res = bmesh.ops.create_uvsphere(bm, u_segments=segments, v_segments=rings, radius=radius, matrix=m)
    paint(bm, {f for v in res["verts"] for f in v.link_faces}, rgb)
    return res["verts"]


def add_blade(bm, layer, pts, cols):
    """A thin two-sided blade: pts are base left, base right, mid left, mid right, tip."""
    front = [bm.verts.new(p) for p in pts]
    back = [bm.verts.new(p) for p in pts]
    colour = {v: c for v, c in zip(front + back, list(cols) + list(cols))}
    for vs in [(front[0], front[1], front[3], front[2]), (front[2], front[3], front[4]),
               (back[0], back[2], back[3], back[1]), (back[2], back[4], back[3])]:
        f = bm.faces.new(vs)
        for loop in f.loops:
            loop[layer] = (*colour[loop.vert], 1.0)


def add_lathe(bm, segments, profile):
    """Revolves an (r, z) profile around Z. Points on the axis (r == 0) share one vertex.
    Returns the faces per profile segment, profile[i] to profile[i + 1]."""
    rings = []
    for r, z in profile:
        if r == 0:
            rings.append([bm.verts.new((0.0, 0.0, z))] * segments)
        else:
            rings.append([bm.verts.new((r * math.cos(a), r * math.sin(a), z))
                          for a in (k / segments * math.tau for k in range(segments))])
    per_segment = []
    for i in range(len(profile) - 1):
        faces = []
        for k in range(segments):
            k2 = (k + 1) % segments
            corners = list(dict.fromkeys([rings[i][k], rings[i][k2], rings[i + 1][k2], rings[i + 1][k]]))
            faces.append(bm.faces.new(corners))
        per_segment.append(faces)
    bmesh.ops.recalc_face_normals(bm, faces=[f for fs in per_segment for f in fs])
    return per_segment


# ------------------------------------------------------------- plants (#404)

BARK = (0.40, 0.34, 0.30)
GOLDEN = math.pi * (3 - math.sqrt(5))
UP = Vector((0, 0, 1))


class Plant:
    """A plant of tapered wood and thin leaf blades.

    Vertex alpha tells the game what a vertex is: 1 wood, 0.3 to 0.8 leaf (more = further
    out in the crown, so more light); 0 is the game's mark for rock. Leaves are single
    sided sheets (the game draws both sides) with normals that point out of the crown, so a
    crown is lit as one volume instead of as confetti.

    Far trees retain a stratified sample of blades. Shrubs keep every n-th blade.
    """

    def __init__(self, seed, crown, reach, thin=1):
        self.rng = random.Random(seed)
        self.far_tree = thin > 1 and seed in ("umbrella-7", "spire-3", "crooked-9", "fountain-4")
        self.leaves = []
        self.bm = bmesh.new()
        self.col = self.bm.loops.layers.color.new("Col")
        self.nrm = self.bm.verts.layers.float_vector.new("leaf_normal")
        self.crown, self.reach, self.thin = Vector(crown), reach, thin
        self.cards = seed in ("umbrella-7", "spire-3", "shrub-2")
        self.uv = self.bm.loops.layers.uv.new("Canopy") if self.cards else None
        self.count = 0

    def grow(self, at, direction, length, steps, pull=(0, 0, 0), wobble=0.12):
        """Points of a stem that starts along `direction` and is bent by `pull` on its way."""
        p, d, pull = Vector(at), Vector(direction).normalized(), Vector(pull)
        pts = [p.copy()]
        for _ in range(steps):
            r = Vector([self.rng.uniform(-1, 1) for _ in range(3)])
            d = (d + pull / steps + r * wobble).normalized()
            p = p + d * length / steps
            pts.append(p.copy())
        return pts

    def stem(self, pts, r1, r2, sides=5, rgb=BARK, taper=0.8):
        if self.far_tree:
            if r1 < 0.152:
                return
            pts, sides = [pts[0], pts[-1]], 3
        elif self.thin > 1:
            if r1 < 0.09 or len(pts) < 4:
                return
            pts, sides = pts[::2] + ([pts[-1]] if len(pts) % 2 == 0 else []), 3
        rings = []
        n = len(pts) - 1
        for i, p in enumerate(pts):
            t = (pts[min(i + 1, n)] - pts[max(i - 1, 0)]).normalized()
            q = UP.rotation_difference(t)
            r = r1 + (r2 - r1) * (i / n) ** taper
            rings.append([self.bm.verts.new(p + q @ Vector((math.cos(a) * r, math.sin(a) * r, 0)))
                          for a in (k / sides * math.tau for k in range(sides))])
        for i in range(n):
            shade = 1.0 - (0.60 if self.cards else 0.38) * (1.0 - min(1.0, pts[i + 1].z / 1.5))
            for k in range(sides):
                f = self.bm.faces.new((rings[i][k], rings[i][(k + 1) % sides], rings[i + 1][(k + 1) % sides], rings[i + 1][k]))
                for loop, (u, v) in zip(f.loops, ((k, i), (k+1, i), (k+1, i+1), (k, i+1))):
                    if self.cards:
                        loop[self.uv].uv = (0.52 + 0.46 * u / sides, 0.02 + 0.79 * v / n)
                    loop[self.col] = (*(c * shade * (1.6 if self.cards else 1.0) for c in rgb), 1.0)

    def blade(self, at, direction, length, width, droop=0.15, tone=1.0, rgb=None, mid=0.42, alpha=None):
        """One leaf: a kite of two triangles, its tip hanging by `droop` of its length."""
        self.count += 1
        jitter = self.rng.uniform(0.78, 1.08)
        warm = self.rng.uniform(-0.07, 0.07)
        roll = self.rng.uniform(-0.6, 0.6)
        if not self.far_tree and self.count % self.thin:
            return
        if self.thin > 1 and not self.far_tree:
            grow = self.thin ** 0.5
            length, width = length * min(grow, 1.7), width * grow * 1.15
        d = Vector(direction).normalized()
        side = d.cross(UP)
        side = side.normalized() if side.length > 0.05 else Vector((1, 0, 0))
        side = Matrix.Rotation(roll, 3, d) @ side
        at = Vector(at)
        middle = at + d * length * mid
        tip = at + d * length - UP * droop * length
        pts = [at, middle + side * width / 2, tip, middle - side * width / 2]
        if self.cards:
            span = side * max(width * 0.88, length * 0.37)
            end = tip + d * (0.18 * length)
            pts = [at - span, at + span, end + span, end - span]
        vs = [self.bm.verts.new(p) for p in pts]
        base = rgb or tuple(min(1.0, tone * jitter * (0.92 + w)) for w in (warm, 0.0, -warm))
        f = self.bm.faces.new(vs)
        if self.far_tree:
            self.leaves.append(f)
        if self.cards:
            for loop, uv in zip(f.loops, ((0, 0), (0.49, 0), (0.49, 1), (0, 1))):
                loop[self.uv].uv = uv
        shades = (0.85, 0.85, 1.0, 1.0) if self.cards else (0.62, 0.9, 1.0, 0.9)
        for v, loop, tint in zip(vs, f.loops, shades):
            out = v.co - self.crown
            open_ = max(0.0, min(1.0, out.length / self.reach + 0.25 * out.z / self.reach))
            v[self.nrm] = (out.normalized() + UP * 0.35 + d * (0.58 if self.cards and self.reach > 2.0 else 0.25)).normalized()
            loop[self.col] = (*(c * tint for c in base), 0.3 + 0.5 * open_ if alpha is None else alpha)

    def spray(self, at, direction, n, length, width, spread=0.9, lift=0.0, droop=0.15, tone=1.0, trail=0.0):
        """A bunch of blades that fan out around `direction`, the outer ones up to `trail` (m)
        further back on the twig."""
        d = Vector(direction).normalized()
        q = UP.rotation_difference(d)
        for i in range(n):
            a = i * GOLDEN + self.rng.uniform(-0.4, 0.4)
            open_ = spread * math.sqrt((i + 0.5) / n)
            v = q @ Vector((math.cos(a) * math.sin(open_), math.sin(a) * math.sin(open_), math.cos(open_)))
            self.blade(Vector(at) - d * trail * (i / n), v + UP * lift, length * self.rng.uniform(0.7, 1.15), width, droop, tone)

    def frond(self, at, direction, length, pairs, leaf, width, droop, tone=1.0):
        """An arching rib with leaflets on both sides, shorter towards its tip."""
        pts = [Vector(at)]
        d = Vector(direction).normalized()
        for _ in range(pairs + 1):
            d = (d - UP * droop / (pairs + 1)).normalized()
            pts.append(pts[-1] + d * length / (pairs + 1))
        if self.cards and self.thin == 1:
            # A tapered rib connects the hanging sprays to the mast.
            side = (pts[-1] - pts[0]).cross(UP).normalized() * 0.025
            verts = [self.bm.verts.new(v) for v in (pts[0]-side, pts[0]+side, pts[-1]+side*0.2, pts[-1]-side*0.2)]
            for loop in self.bm.faces.new(verts).loops:
                loop[self.col] = (*BARK, 1.0)
                loop[self.uv].uv = (0.75, 0.94)
        for i in range(1, pairs + 1):
            along = (pts[i + 1] - pts[i - 1]).normalized()
            side = along.cross(UP).normalized()
            size = leaf * (1.0 - 0.6 * (i / (pairs + 1)) ** 1.5) * (0.65 if i == 1 and pairs > 3 else 1.0)
            for s in (-1, 1):
                self.blade(pts[i], side * s + along * 0.75, size, width, droop=0.22, tone=tone, mid=0.35)
        self.blade(pts[-2], pts[-1] - pts[-2], leaf * 0.9, width, droop=0.15, tone=tone)

    def simplify_crown(self, name):
        # Stratify in growth order so every limb or tier gets a chance.
        rng = random.Random(name)
        leaves = self.leaves
        wood = len(self.bm.faces) - len(leaves)
        count = 30 - wood
        n = len(leaves)
        chosen = [rng.choice(leaves[i*n//count:(i+1)*n//count]) for i in range(count)]
        area = sum(f.calc_area() for f in leaves)
        scale = math.sqrt(area / sum(f.calc_area() for f in chosen))
        keep = set(chosen)
        discard = [v for f in leaves if f not in keep for v in f.verts]
        bmesh.ops.delete(self.bm, geom=discard, context="VERTS")
        for f in chosen:
            centre = f.calc_center_median()
            for v in f.verts:
                v.co = centre + (v.co - centre) * scale
        print(f"{name} leaf area {area:.2f} -> {sum(f.calc_area() for f in chosen):.2f}")

    def finish(self, name):
        if self.far_tree:
            self.simplify_crown(name)
        bm = self.bm
        bm.normal_update()
        leaf = self.nrm
        normals = [Vector(v[leaf]) if Vector(v[leaf]).length > 0.5 else v.normal.copy() for v in bm.verts]
        bm.verts.layers.float_vector.remove(leaf)
        mesh = bpy.data.meshes.new(name)
        bm.to_mesh(mesh)
        bm.free()
        for p in mesh.polygons:
            p.use_smooth = True
        mesh.normals_split_custom_set_from_vertices(normals)
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


def around(a, out, up):
    return Vector((math.cos(a) * out, math.sin(a) * out, up))


def umbrella(name, thin):
    """The common tree: a leaning trunk that opens into flat, wind-combed layers of leaf."""
    p = Plant("umbrella-7", (0.5, 0.0, 3.6), 2.9, thin)
    rng = p.rng
    trunk = p.grow((0, 0, -0.2), (0.28, 0.05, 1), 4.3, 6, pull=(-0.25, 0.1, 0.3), wobble=0.16)
    p.stem(trunk, 0.21, 0.065, 5)
    for i in range(3):  # roots
        p.stem([trunk[1] + Vector((0, 0, -0.25)), around(i * 2.1 + 0.4, 0.42, 0.0), around(i * 2.1 + 0.5, 0.75, -0.2)], 0.12, 0.03, 3)
    for i in range(8):
        a = i * GOLDEN + 0.6
        k = (3, 4, 3, 5, 4, 5, 6, 6)[i]
        lee = 0.5 + 0.5 * math.cos(a)  # 1 = downwind (+X)
        limb = p.grow(trunk[k], around(a, 1.0, 0.22 + 0.12 * i), 1.68 + 1.18 * lee + rng.uniform(-0.2, 0.3), 3, pull=(0.55, 0, -0.15), wobble=0.14)
        p.stem(limb, 0.085, 0.025, 3)
        ends = [limb[3], limb[2]]
        for s in (-1, 1):
            d = (limb[2] - limb[1]).normalized()
            twig = p.grow(limb[2] if s > 0 else limb[1], d + d.cross(UP) * 1.15 * s + UP * (0.42 + 0.52 * s), 1.18, 2, wobble=0.1)
            p.stem([twig[0], twig[-1]], 0.044, 0.012, 3)
            ends.append(twig[-1])
        for e in ends:
            p.spray(e, UP * 0.35 + Vector((0.5, 0, 0)) + (e - trunk[-1]) * 0.35, 9, 0.84, 0.39, spread=2.28, droop=0.29, trail=0.32, tone=0.92 + 0.12 * math.sin(a))
        # Overlapping skirts close the crown around the forks. Keep gaps between limbs.
        p.spray(limb[1], around(a, 0.85, 0.32), 4, 1.04, 0.54, spread=1.64, droop=0.53, tone=0.78)
    return p.finish(name)


def tree_lolly(rng):
    return umbrella("tree_lolly", 1)


def tree_lolly_far(rng):
    return umbrella("tree_lolly_far", 4)


def spire(name, thin):
    """The conifer: a thin mast with tiers of hanging fronds, torn open by the wind."""
    p = Plant("spire-3", (0.0, 0.0, 2.2), 2.3, thin)
    rng = p.rng
    mast = p.grow((0, 0, -0.2), (0.05, 0, 1), 5.6, 8, pull=(0.12, 0.0, 0.1), wobble=0.05)
    p.stem(mast, 0.17, 0.02, 5)
    tiers = 12
    for t in range(tiers):
        h = 0.2 + 0.78 * (t / (tiers - 1)) ** 0.92
        x = h * 8
        i = min(int(x), 7)
        at = mast[i].lerp(mast[i + 1], x - i)
        size = 1.95 * (1 - h) ** 0.8 + 0.22
        for k in range(5 if t < 9 else 4):
            a = k * math.tau / 5 + t * 1.1 + rng.uniform(-0.3, 0.3)
            torn = rng.uniform(0.78, 1.2) * (0.95 + 0.18 * math.cos(a))
            p.frond(at, around(a, 1.0, 0.35 + 0.5 * h), size * torn, 3, 0.42 + 0.34 * size, 0.34, 0.55 + 0.32 * h, tone=0.82 + 0.18 * h)
    p.spray(mast[-1], UP, 3, 0.4, 0.07, spread=0.3, droop=0.0, tone=0.95)
    return p.finish(name)


def tree_stack(rng):
    return spire("tree_stack", 1)


def tree_stack_far(rng):
    return spire("tree_stack_far", 5)


def shrub(name, thin):
    """A low bush: stems from one root, blades at their ends, the wood showing between."""
    p = Plant("shrub-2", (0.0, 0.0, 0.1), 0.85, thin)
    for i in range(9):
        a = i * GOLDEN
        s = p.grow((0, 0, -0.05), around(a, 0.28 + 0.17 * i, 1.0), 0.82 - 0.035 * i, 2, pull=(0.25, 0, 0), wobble=0.15)
        p.stem(s, 0.028, 0.01, 3)
        p.spray(s[-1], (s[-1] - s[0]) + UP * 0.2, 6, 0.41, 0.19, spread=1.88, droop=0.45, trail=0.31)
    return p.finish(name)


def shrub_blob(rng):
    return shrub("shrub_blob", 1)


def shrub_blob_far(rng):
    return shrub("shrub_blob_far", 4)


def outcrop(rng, name, rx, ry, height, tilt):
    """A split bed with a recessed seam and a fan of broken fragments."""
    bm = bmesh.new()
    count = 9
    rim = [around((i + rng.uniform(-0.23, 0.23)) * math.tau / count,
                  rng.uniform(0.83, 1.12), rng.uniform(-0.09, 0.09)) for i in range(count)]
    previous = []
    split = rng.uniform(0.34, 0.59)
    # A joint dies out against the intact shoulder on the opposite side.
    strike = around(rng.uniform(0, math.tau), 1, 0)
    cut = [max(0.0, min(1.0, v.dot(strike) + 0.33)) for v in rim]
    for z, radius, tone in [(-0.24, 0.89, 0.54), (0.18, 1, 0.73), (split, 0.96, 0.75),
                            (split + 0.045, 0.96, 0.74), (split + 0.09, 0.94, 0.71),
                            (0.84, 0.81, 0.81), (1, 0.63, 0.86)]:
        ring = []
        seam = z == split + 0.045
        for v, depth in zip(rim, cut):
            r = radius * rng.uniform(0.94, 1.04)
            if seam:
                r -= 0.16 * depth
            x = rx * (r * v.x - z * 0.12)
            rise = v.z + 0.12 * v.y
            if split <= z <= split + 0.09:
                rise += 0.15 * v.x - 0.08 * v.y
            ring.append(bm.verts.new((x, ry * r * v.y, height * (z + rise) - x * tilt)))
        if previous:
            for i in range(count):
                face = bm.faces.new([previous[i-1], previous[i], ring[i], ring[i-1]])
                shade = tone * rng.uniform(0.84, 1.06)
                if seam:
                    shade *= 1.0 - 0.23 * (cut[i-1] + cut[i])
                paint(bm, [face], (shade, shade, shade * 0.98))
        else:
            paint(bm, [bm.faces.new(ring[::-1])], (0.45,) * 3)
        previous = ring
    paint(bm, [bm.faces.new(previous)], (0.83,) * 3)
    # Keep debris embedded in the foot of the same mesh even on tilted ground.
    for i in range(5):
        a = i * GOLDEN if i < 2 else rng.uniform(-0.65, 0.92)
        radius = rx * rng.uniform(0.07, 0.23)
        offset = rng.uniform(1.03, 1.39)
        at = (rx * math.cos(a) * offset, ry * math.sin(a) * offset, radius * 0.14)
        add_blob(bm, 1, radius, at, (1.1, 0.78, 0.69), (rng.uniform(0.61, 0.91),) * 3, 0.18, rng)
    return finish(bm, name)


def rock_round(rng):
    return outcrop(rng, "rock_round", 1.22, 1.05, 1.09, -0.09)


def rock_slab(rng):
    return outcrop(rng, "rock_slab", 0.94, 0.61, 0.54, 0.18)


def distant_stone(name, rng, rx, ry, height, tilt):
    bm = bmesh.new()
    vs = add_blob(bm, 1, 1.0, (0, 0, 0.4 * height), (rx, ry, height * 0.61), (0.73,) * 3, 0.045, rng)
    for v in vs:
        v.co.z -= tilt * v.co.x
    return finish(bm, name)


def rock_round_far(rng):
    return distant_stone("rock_round_far", rng, 1.27, 1.08, 1.09, -0.09)


def rock_slab_far(rng):
    return distant_stone("rock_slab_far", rng, 0.98, 0.65, 0.54, 0.18)


def bent_blade(p, at, direction, length, width, bend, tone):
    """A long grass blade in two pieces: up, then over."""
    d = Vector(direction).normalized()
    side = d.cross(UP)
    side = side.normalized() if side.length > 0.05 else Vector((1, 0, 0))
    mid = Vector(at) + d * length * 0.55
    tip = mid + (d + Vector((d.x, d.y, 0)).normalized() * bend - UP * bend * 0.6).normalized() * length * 0.45
    vs = [p.bm.verts.new(v) for v in (Vector(at) - side * width * 0.2, Vector(at) + side * width * 0.2,
                                      mid + side * width / 2, mid - side * width / 2, tip)]
    for ids in ((0, 1, 2, 3), (3, 2, 4)):
        f = p.bm.faces.new([vs[i] for i in ids])
        for loop, i in zip(f.loops, ids):
            up = 0.0 if i < 2 else 0.6 if i < 4 else 1.0
            loop[p.col] = (*(tone * (0.45 + 0.5 * up) * c for c in (1.0, 0.98, 0.9)), 0.3 + 0.5 * up)
    for v in vs:
        v[p.nrm] = (UP + d * 0.4).normalized()


def tuft(rng):
    """Ground cover: a tussock of arching blades, all combed a little one way."""
    p = Plant("sedge", (0, 0, 0), 0.45)
    # Spend a single triangle on each blade. Bright tips read as a
    # continuous sunlit canopy while the roots disappear into the ground.
    for j in range(5):
        root = around(j * GOLDEN, 0.14 * j, -0.055)
        for i in range(8):
            a = i * GOLDEN + j
            height = p.rng.uniform(0.16, 0.53) * (1.0 - 0.09 * j)
            base = root + around(a, 0.09, 0)
            side = around(a + math.pi / 2, p.rng.uniform(0.014, 0.036), 0)
            tip = base + around(a, height * (0.16 + 0.095 * i), height) + Vector((0.10, 0, 0))
            vs = [p.bm.verts.new(v) for v in (base - side, base + side, tip)]
            f = p.bm.faces.new(vs)
            for k, loop in enumerate(f.loops):
                loop.vert[p.nrm] = around(a, 0.22, 1).normalized()
                loop[p.col] = (1.0, 1.0, 0.76, 0.8) if k == 2 else (0.69, 0.77, 0.52, 0.52)
    return p.finish("tuft")


def mushroom_giant(rng):
    """Rare: a mushroom taller than a house. A bent stem, a tattered bell of a cap that lets
    the sun through, and strips of veil hanging from its rim."""
    p = Plant("giant-3", (0.5, 0.0, 5.4), 3.3)
    stem = p.grow((0, 0, -0.3), (0.12, 0.04, 1), 6.2, 8, pull=(0.05, 0.1, 0.2), wobble=0.07)
    p.stem(stem, 0.62, 0.24, 8, rgb=(0.78, 0.72, 0.64), taper=0.55)
    top, sides = stem[-1], 18
    # (radius, height under the top) of the cap, crown to rim; the inside follows it closer in.
    outside = [(0.0, 0.55), (0.8, 0.42), (1.75, -0.1), (2.55, -0.95), (3.0, -1.9)]
    inside = [(0.24, -0.15), (1.6, -0.35), (2.5, -1.05), (3.0, -1.9)]
    tear = [p.rng.uniform(-0.45, 0.35) - (0.5 if k % 5 == 0 else 0.0) for k in range(sides)]
    wave = [p.rng.uniform(0.92, 1.08) for _ in range(sides)]

    def ring(r, z, share):
        return [p.bm.verts.new(top + around(k / sides * math.tau, r * (1 + (wave[k] - 1) * share), z - tear[k] * share ** 3)) for k in range(sides)]

    for profile, face, tones in ((outside, 1, (1.0, 0.96, 0.86, 0.72, 0.9)), (inside, -1, (0.5, 0.55, 0.62, 0.8))):
        rings = [ring(r, z, i / (len(profile) - 1)) for i, (r, z) in enumerate(profile)]
        for i, (r, _) in enumerate(profile):
            for k, v in enumerate(rings[i]):
                v[p.nrm] = (around(k / sides * math.tau, r / 3.0, 0.9 - 0.25 * r) * face).normalized()
        for i in range(len(rings) - 1):
            for k in range(sides):
                k2 = (k + 1) % sides
                f = p.bm.faces.new((rings[i][k], rings[i][k2], rings[i + 1][k2], rings[i + 1][k])[::-face])
                ray = 0.86 if k % 2 else 1.0  # ribs outside, gills inside
                for loop, at in zip(f.loops, ((i, 0), (i, 0), (i + 1, 0), (i + 1, 0))[::-face]):
                    tone = tones[at[0]] * ray
                    loop[p.col] = (tone, tone, tone, 0.75 if face > 0 else 0.42)
    for k in range(0, sides, 2):
        rim = top + around(k / sides * math.tau, 2.9 * wave[k], -1.8 - tear[k])
        p.blade(rim, around(k * 1.7, 0.12, -1.0), p.rng.uniform(0.7, 1.9), 0.2, droop=0.0, tone=0.8)
    return p.finish("mushroom_giant")


def crystal(rng):
    """Rock variant: a cluster of leaning crystals."""
    bm = bmesh.new()
    for at, h, r, t in [((0, 0, 0), 2.2, 0.35, (0.0, 0.0)), ((0.45, 0.1, 0), 1.4, 0.25, (0.0, 0.5)), ((-0.3, 0.35, 0), 1.1, 0.22, (-0.45, -0.2))]:
        add_cone(bm, 6, r, r * 0.9, h * 0.75, at, WHITE, tilt=t)
        m = Matrix.Translation(Vector(at)) @ Matrix.Rotation(t[0], 4, "X") @ Matrix.Rotation(t[1], 4, "Y") @ Matrix.Translation((0, 0, h * 0.75 + h * 0.125))
        res = bmesh.ops.create_cone(bm, cap_ends=True, segments=6, radius1=r * 0.9, radius2=0.0, depth=h * 0.25, matrix=m)
        paint(bm, {f for v in res["verts"] for f in v.link_faces}, WHITE)
    return finish(bm, "crystal")


# ------------------------------------------------------------- site kits (#70)

def hull_broken(rng):
    """Crash site: the front half of a stubby hull, nose down, torn open at the back."""
    bm = bmesh.new()
    m = Matrix.Rotation(math.radians(-14), 4, "X") @ Matrix.Translation((0, 0, 1.4)) @ Matrix.Rotation(math.radians(90), 4, "X")
    res = bmesh.ops.create_cone(bm, cap_ends=False, segments=10, radius1=1.9, radius2=1.4, depth=5.5, matrix=m)
    paint(bm, {f for v in res["verts"] for f in v.link_faces}, (0.82, 0.80, 0.76))
    for v in res["verts"]:
        if v.co.y < -1.0:
            v.co += Vector((rng.uniform(-0.4, 0.4), rng.uniform(-0.6, 0.2), rng.uniform(-0.3, 0.3)))
    nose = add_blob(bm, 2, 1.45, (0.0, 2.9, 0.75), (1.0, 1.1, 0.9), (0.82, 0.80, 0.76), 0.04, rng)
    fin = add_cone(bm, 4, 0.9, 0.1, 1.8, (0.0, -1.2, 2.6), (0.95, 0.45, 0.12), tilt=(0.5, 0.0))
    return finish(bm, "hull_broken")


def debris_panel(rng):
    """A bent hull panel."""
    bm = bmesh.new()
    m = Matrix.Rotation(0.3, 4, "Y") @ Matrix.Translation((0, 0, 0.1)) @ Matrix.Diagonal((1.4, 0.9, 0.08, 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    bmesh.ops.subdivide_edges(bm, edges=bm.edges[:], cuts=1, use_grid_fill=True)
    for v in bm.verts:
        v.co.z += 0.25 * (v.co.x / 0.7) ** 2
    paint(bm, bm.faces, (0.80, 0.78, 0.74))
    return finish(bm, "debris_panel")


def debris_strut(rng):
    """A snapped strut."""
    bm = bmesh.new()
    add_cone(bm, 5, 0.12, 0.09, 2.4, (0, 0, 0), (0.55, 0.55, 0.58), tilt=(1.35, 0.2))
    return finish(bm, "debris_strut")


def wall_broken(rng):
    """Ruin: a wall piece with a ragged top."""
    bm = bmesh.new()
    m = Matrix.Translation((0, 0, 1.1)) @ Matrix.Diagonal((3.0, 0.45, 2.2, 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    bmesh.ops.subdivide_edges(bm, edges=bm.edges[:], cuts=3, use_grid_fill=True)
    for v in bm.verts:
        if v.co.z > 1.5:
            v.co.z -= rng.uniform(0.0, 1.1) * (0.5 + 0.5 * math.sin(v.co.x * 2.1))
        v.co.x += rng.uniform(-0.03, 0.03)
    paint(bm, bm.faces, (0.78, 0.74, 0.66))
    return finish(bm, "wall_broken")


def pillar_stub(rng):
    """Ruin: a broken round pillar."""
    bm = bmesh.new()
    vs = add_cone(bm, 8, 0.45, 0.4, 2.0, (0, 0, 0), (0.80, 0.76, 0.68))
    for v in vs:
        if v.co.z > 1.0:
            v.co.z -= rng.uniform(0.0, 0.6)
    return finish(bm, "pillar_stub")


def mast(rng):
    """Lookout: a tall mast with a lamp box on top and three stays."""
    bm = bmesh.new()
    add_cone(bm, 6, 0.18, 0.1, 9.0, (0, 0, 0), (0.62, 0.62, 0.66))
    m = Matrix.Translation((0, 0, 9.3)) @ Matrix.Diagonal((0.7, 0.7, 0.5, 1.0))
    res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    paint(bm, {f for v in res["verts"] for f in v.link_faces}, (1.0, 0.75, 0.2))
    for i in range(3):
        a = i / 3 * math.tau
        add_cone(bm, 3, 0.04, 0.04, 6.3, (math.cos(a) * 3.0, math.sin(a) * 3.0, 0.0), (0.5, 0.5, 0.5), tilt=(math.sin(a) * -0.45, math.cos(a) * 0.45))
    return finish(bm, "mast")


def arch_giant(rng):
    """Landmark: a natural arch about 45 m tall, lumpy."""
    bm = bmesh.new()
    segs = 14
    for i in range(segs):
        a0 = math.pi * i / segs
        a1 = math.pi * (i + 1) / segs
        p0 = Vector((math.cos(a0) * 24.0, 0.0, math.sin(a0) * 40.0))
        p1 = Vector((math.cos(a1) * 24.0, 0.0, math.sin(a1) * 40.0))
        mid = (p0 + p1) * 0.5
        d = (p1 - p0)
        r = 5.5 - 2.0 * math.sin((a0 + a1) * 0.5)
        rot = Vector((0, 0, 1)).rotation_difference(d.normalized()).to_matrix().to_4x4()
        m = Matrix.Translation(mid - d * 0.5) @ rot @ Matrix.Translation((0, 0, d.length * 0.55))
        res = bmesh.ops.create_cone(bm, cap_ends=True, segments=7, radius1=r * 1.1, radius2=r, depth=d.length * 1.2, matrix=m)
        for v in res["verts"]:
            v.co += Vector((rng.uniform(-0.6, 0.6), rng.uniform(-0.6, 0.6), rng.uniform(-0.6, 0.6)))
        paint(bm, {f for v in res["verts"] for f in v.link_faces}, (0.82, 0.70, 0.60))
    # feet sink into the ground
    for v in bm.verts:
        v.co.z = max(v.co.z, -3.0)
    return finish(bm, "arch_giant")


# ------------------------------------------------------- field and town kit (#219)

def grass_stalk(rng):
    """Ground cover: tall thin blades with two feathery seed heads."""
    p = Plant("grass-1", (0, 0, 0), 0.8)
    for i in range(7):
        a = i * GOLDEN
        bent_blade(p, around(a, 0.025 * i, -0.045), around(a, 0.10 + 0.10 * i, 1.0) + Vector((0.15, 0, 0)), p.rng.uniform(0.29, 0.86), 0.042, p.rng.uniform(0.3, 0.9), p.rng.uniform(0.75, 1.0))
    for i in range(2):
        s = p.grow((0, 0, 0), around(i * 2.4, 0.2, 1.0), 0.8, 2, pull=(0.4, 0, 0), wobble=0.05)
        p.blade((0, 0, 0), s[-1], s[-1].length, 0.022, droop=0.0, tone=0.8, mid=0.85)
        p.blade(s[-1] - s[-1].normalized() * 0.03, s[-1] - s[-2], 0.2, 0.035, droop=0.15, rgb=(0.95, 0.85, 0.66))
    return p.finish("grass_stalk")


def flower_bud(rng):
    """A bowed stem with a hanging bell of narrow petals and a few leaves at the foot."""
    p = Plant("flower-5", (0, 0, 0), 0.5)
    s = p.grow((0, 0, -0.03), (0.1, 0, 1), 0.62, 4, pull=(0.9, 0.1, -0.6), wobble=0.05)
    p.stem(s, 0.012, 0.006, 3, rgb=(0.35, 0.42, 0.3))
    for i in range(6):
        p.blade(s[-1], around(i * math.tau / 6, 0.55, -1.0), 0.17, 0.06, droop=0.0, rgb=(1.0, 0.42, 0.5), alpha=1.0)
    for i in range(6):
        p.blade((0, 0, 0), around(i * GOLDEN, 1.0, 0.55), 0.26, 0.055, droop=0.2, tone=0.85)
    return p.finish("flower_bud")


def spikes(name, thin):
    """Dry-ground rosette: stiff swords, the oldest ones dead and lying down."""
    p = Plant("spiky-6", (0, 0, -0.1), 0.8, thin)
    n = 30
    for i in range(n):
        k = i / (n - 1)  # 0 = heart, 1 = oldest
        dead = (0.52, 0.42, 0.32) if k > 0.8 else None
        p.blade(around(i * GOLDEN, 0.04 + 0.06 * k, 0.05), around(i * GOLDEN, 0.15 + 1.5 * k, 1.05 - 0.85 * k),
                p.rng.uniform(0.6, 0.85) * (0.8 + 0.3 * k), 0.085, droop=0.05 + 0.2 * k, tone=1.0 - 0.3 * k, rgb=dead, mid=0.3)
    return p.finish(name)


def shrub_spiky(rng):
    return spikes("shrub_spiky", 1)


def shrub_spiky_far(rng):
    return spikes("shrub_spiky_far", 4)


def wrack_pile(rng):
    """Beach wrack: flat dried ribbons thrown over each other."""
    p = Plant("wrack-8", (0, 0, -0.5), 1.2)
    for i in range(46):
        a, r = p.rng.uniform(0, math.tau), math.sqrt(p.rng.random()) * 0.6
        turn = a + p.rng.uniform(-1.2, 1.2)
        tone = p.rng.uniform(0.6, 1.0)
        p.blade(around(a, r, 0.16 * (1 - r) + p.rng.uniform(0.0, 0.06)), around(turn, 1.0, p.rng.uniform(-0.05, 0.22)),
                p.rng.uniform(0.4, 0.8), 0.09, droop=0.12, rgb=(0.42 * tone, 0.36 * tone, 0.25 * tone))
    return p.finish("wrack_pile")


def crooked(name, thin):
    """Cold-ground tree: wood first, forked and twisted, with sparse brushes at the ends."""
    p = Plant("crooked-9", (0.3, 0.0, 5.2), 3.4, thin)
    rng = p.rng
    trunk = p.grow((0, 0, -0.3), (0.35, 0.1, 1), 4.4, 6, pull=(-0.7, 0.2, 0.5), wobble=0.22)
    p.stem(trunk, 0.36, 0.17, 6)
    starts = [(trunk[-1], 0.2, 0.15, 3.4), (trunk[-1], 2.4, 0.15, 3.0), (trunk[-2], 4.3, 0.13, 2.9), (trunk[3], 1.2, 0.1, 2.3), (trunk[4], 5.4, 0.1, 2.0)]
    for at, a, r, length in starts:
        limb = p.grow(at, around(a, 0.9, 0.95), length, 5, pull=(0.5, 0, 0.35), wobble=0.27)
        p.stem(limb, r, 0.04, 4)
        tips = [(limb[-1], limb[-1] - limb[-2])]
        for j in (2, 3, 4):
            d = (limb[j] - limb[j - 1]).normalized()
            twig = p.grow(limb[j], d + d.cross(UP) * (1.0 if j % 2 else -1.0) + UP * 0.3, rng.uniform(0.7, 1.15), 2, pull=(0.3, 0, 0.3), wobble=0.2)
            p.stem(twig, 0.05, 0.015, 3)
            tips.append((twig[-1], twig[-1] - twig[-2]))
        for t, d in tips:
            p.spray(t, d.normalized() + UP * 0.5, 13, 0.66, 0.11, spread=1.25, droop=0.05, tone=0.95)
    return p.finish(name)


def tree_crooked(rng):
    return crooked("tree_crooked", 1)


def tree_crooked_far(rng):
    return crooked("tree_crooked_far", 6)


def fountain(name, thin):
    """The violet wood's tree: a few bare stems of uneven height, each a fountain of fronds."""
    p = Plant("fountain-4", (0.2, 0.0, 4.6), 3.4, thin)
    rng = p.rng
    for a, lean, h, size in [(0.3, 0.16, 7.0, 2.5), (2.6, 0.34, 5.3, 2.1), (4.5, 0.42, 3.7, 1.7)]:
        s = p.grow(around(a, 0.18, -0.2), around(a, lean, 1.0), h, 6, pull=(0.12, 0, 0.35), wobble=0.07)
        p.stem(s, 0.17 * h / 7.0 + 0.04, 0.07, 4, rgb=(0.46, 0.38, 0.42))
        for i in range(12):
            k = i / 11
            p.frond(s[-1], around(i * GOLDEN + a, 1.0, 1.3 - 1.25 * k), size * rng.uniform(0.8, 1.1), 5, 0.24 * size, 0.15, 1.5 - 0.3 * k, tone=1.0 - 0.3 * k)
    return p.finish(name)


def tree_round(rng):
    return fountain("tree_round", 1)


def tree_round_far(rng):
    return fountain("tree_round_far", 6)


def landing_pad(rng):
    """Settlement landing pad: a 20 m disc with a raised rim, a darker ring, an orange H and four lights."""
    bm = bmesh.new()
    profile = [(0.0, 0.0), (10.0, 0.0), (10.0, 0.9), (9.4, 0.9), (9.4, 0.4), (7.6, 0.4), (6.6, 0.4), (0.0, 0.4)]
    paints = [(0.7, 0.7, 0.7), WHITE, WHITE, WHITE, WHITE, (0.55, 0.55, 0.6), WHITE]
    for faces, rgb in zip(add_lathe(bm, 48, profile), paints):
        paint(bm, faces, rgb)
    glyph = (1.0, 0.55, 0.18)
    turn = Matrix.Rotation(0.2, 4, "Z")
    for at, size in [((-1.25, 0.0, 0.415), (0.42, 3.0, 0.04)), ((1.25, 0.0, 0.415), (0.42, 3.0, 0.04)),
                     ((0.0, 0.0, 0.415), (2.5, 0.42, 0.04))]:
        # the glyph turns as one piece: bar centres turned about the pad centre, each bar turned too
        m = Matrix.Translation(turn.to_3x3() @ Vector(at)) @ turn @ Matrix.Diagonal((*size, 1.0))
        res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
        paint(bm, {f for v in res["verts"] for f in v.link_faces}, glyph)
    for k in range(4):
        a = k / 4 * math.tau
        x, y = 9.7 * math.cos(a), 9.7 * math.sin(a)
        add_cone(bm, 6, 0.12, 0.08, 1.2, (x, y, 0.8), (0.5, 0.5, 0.55))
        add_uvball(bm, 6, 4, 0.22, (x, y, 2.1), (1.0, 1.0, 1.0), (1.0, 0.9, 0.35))
    return finish(bm, "landing_pad")


PROPS = [tree_lolly, tree_lolly_far, tree_stack, tree_stack_far, shrub_blob, shrub_blob_far, rock_round, rock_slab, rock_round_far, rock_slab_far, tuft,
         mushroom_giant, crystal, hull_broken, debris_panel, debris_strut, wall_broken, pillar_stub, mast, arch_giant,
         grass_stalk, flower_bud, shrub_spiky, shrub_spiky_far, wrack_pile, tree_crooked, tree_crooked_far,
         tree_round, tree_round_far, landing_pad]

# Full trees are only drawn near the camera. Distant crowns also cast their own shadows.
BUDGETS = {"rock_round_far": 40, "rock_slab_far": 40,
           "grass_stalk": 40, "flower_bud": 80, "tuft": 40, "shrub_spiky": 150, "wrack_pile": 150, "shrub_blob": 220,
           "tree_lolly": 1000, "tree_stack": 1000, "tree_crooked": 1000, "tree_round": 1000,
           "tree_lolly_far": 60, "tree_stack_far": 60, "tree_crooked_far": 60, "tree_round_far": 60,
           "mushroom_giant": 500, "shrub_blob_far": 50, "shrub_spiky_far": 50, "landing_pad": 1500}


def problems_of(obj):
    bm = bmesh.new()
    try:
        bm.from_mesh(obj.data)
        return orientation_problems(bm)
    finally:
        bm.free()


def review(obj, path):
    """A three-quarter render of one prop, lit by Workbench, showing the vertex colours."""
    scene = bpy.context.scene
    obj.data.color_attributes.active_color = obj.data.color_attributes["Col"]
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.color_type = "VERTEX"
    scene.render.resolution_x, scene.render.resolution_y = 640, 480
    scene.render.filepath = path
    world = bpy.data.worlds.new("Backdrop")
    world.color = (0.36, 0.40, 0.46)
    scene.world = world
    corners = [obj.matrix_world @ Vector(c) for c in obj.bound_box]
    lo = Vector(tuple(min(c[i] for c in corners) for i in range(3)))
    hi = Vector(tuple(max(c[i] for c in corners) for i in range(3)))
    centre = (lo + hi) / 2
    size = max(hi[i] - lo[i] for i in range(3))
    location = centre + Vector((0.75, -1.0, 0.55)).normalized() * (size * 1.7 + 1.5)
    bpy.ops.object.camera_add(location=location)
    cam = bpy.context.active_object
    cam.rotation_euler = (centre - location).to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam
    bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(cam)


def canopy_atlas(path):
    """Linear RGBA8 mip chain. A leafy twig on the left, bark and a white swatch on the right."""
    rng = random.Random("silverleaf")
    size = 256
    pixels = [(219, 231, 179, 0)] * size * size
    for y in range(size):
        for x in range(128, size):
            grain = x + 2 * math.sin(y * 0.07 + x * 0.13) + 4 * math.sin(y * 0.021)
            groove = abs(math.sin(grain * 0.41) + 0.4 * math.sin(grain * 0.83))
            v = int(123 + 85 * min(1, groove) + rng.uniform(-18, 18))
            pixels[y * size + x] = (v, v, v, 255) if y > 40 else (255,) * 4

    def leaf(x, y, dx, dy, width, light):
        length = math.hypot(dx, dy)
        for j in range(max(0, int(min(y, y + dy) - width)), min(256, int(max(y, y + dy) + width + 1))):
            for i in range(max(0, int(min(x, x + dx) - width)), min(126, int(max(x, x + dx) + width + 1))):
                t = ((i - x) * dx + (j - y) * dy) / length ** 2
                if not 0 < t < 1:
                    continue
                side = ((i - x) * dy - (j - y) * dx) / length
                # A curved midrib and a toothed margin on broad leaves.
                if width > 3:
                    side += width * 0.22 * math.sin(t * math.pi)
                edge = 1.0 if width <= 3 else 0.96 + 0.07 * math.sin(39 * t + abs(side))
                if abs(side) < width * edge * math.sin(math.pi * t) ** 0.72:
                    c = min(255, int(light * (0.64 + 0.28 * t + (0.18 if side > 0 else 0.0) + 0.17 * (abs(side) < 0.75))))
                    # Sunlit tips are warmer than the shaded base.
                    pixels[j * size + i] = (int(c * (0.78 + 0.22 * t)), c, int(c * (0.94 - 0.26 * t)), 255)

    # Stagger short shoots along the stem. The tips break up the silhouette
    # while overlapping inner leaves preserve cover at a distance.
    leaf(64, 261, 0, -241, 3.0, 165)
    for k in range(13):
        side = (-1) ** k
        y = 238 - 15 * k + rng.uniform(-5, 5)
        dx = side * rng.uniform(29, 38) * min(1, y / 105)
        dy = -rng.uniform(26, 42)
        leaf(64, y, dx, dy, 1.8, 170)
        for j in range(6):
            t = (j + 1) / 7
            x0, y0 = 64 + dx * t, y + dy * t
            angle = rng.uniform(0.55, 1.36) - (1.42 if j % 2 else 0)
            length = rng.uniform(22, 34)
            leaf(x0, y0, side * length * math.sin(angle), -length * math.cos(angle),
                 rng.uniform(3.8, 7.4), rng.randrange(127, 256))
    leaf(64, 54, 5, -49, 9, 255)
    with open(path, "wb") as out:
        while size >= 4:
            out.write(bytes(c for p in pixels for c in p))
            reduced = []
            for y in range(0, size, 2):
                for x in range(0, size, 2):
                    i = y * size + x
                    samples = (pixels[i], pixels[i+1], pixels[i+size], pixels[i+size+1])
                    reduced.append(tuple(sum(ch) // 4 for ch in zip(*samples)))
            pixels, size = reduced, size // 2


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="content/props")
    ap.add_argument("--renders", help="directory for one review render per prop with a budget")
    ap.add_argument("--only", help="comma-separated prop ids")
    args = ap.parse_args(argv)
    only = args.only.split(",") if args.only else None
    if not only or any(k.startswith(("tree_lolly", "tree_stack", "shrub_blob")) for k in only):
        canopy_atlas(f"{args.out}/canopy.rgba")
    for make in PROPS:
        if only and make.__name__ not in only:
            continue
        clear()
        rng = random.Random(make.__name__)
        obj = make(rng)
        bpy.context.view_layer.objects.active = obj
        obj.select_set(True)
        dg = bpy.context.evaluated_depsgraph_get()
        tris = sum(len(p.vertices) - 2 for p in obj.evaluated_get(dg).data.polygons)
        problems = problems_of(obj)
        if obj.name in BUDGETS and tris > BUDGETS[obj.name]:
            problems.append(f"{tris} triangles, over the budget of {BUDGETS[obj.name]}")
        path = f"{args.out}/{obj.name}.glb"
        bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_apply=True,
                                  export_vertex_color="ACTIVE", export_materials="NONE")
        print(f"prop {obj.name}: {tris} triangles -> {path}")
        for p in problems:
            print(f"  PROBLEM {obj.name}: {p}")
        if args.renders and obj.name in BUDGETS:
            os.makedirs(args.renders, exist_ok=True)
            review(obj, f"{args.renders.rstrip('/')}/{obj.name}.png")


if __name__ == "__main__":
    main()
