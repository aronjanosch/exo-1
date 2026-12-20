"""Walk study for the starting ship (#355, design proof for #266). Metres; bow +X, up +Z; Blender Z-up.

Reads the study, never changes it: `starting_ship.py` stays the only source of the hull, and the committed
`content/ship/starting-ship-study.glb` is imported as it ships. Nothing here writes into `content/`.

Stages (one Blender process each, one at a time on this machine):
  --stage rebuild   build the script's ship, export it to --out as a scratch .glb, write its stats
  --stage walk      import a ship (--layout study: the committed .glb; --layout alt: a clean-sheet box blockout),
                    mark stations, trace the routes on a 0.1 m walkability grid, write results_<layout>.json,
                    and with --render the review images into --renders (outside the repo)

  blender -b -P art/ship/study_walk.py -- --stage rebuild --out <scratch>
  blender -b -P art/ship/study_walk.py -- --stage walk --layout study --out <scratch> --renders <dir> --render

How the walk is judged (all numbers come from the geometry, not from the script's design coordinates):
  * A node is a floor spot: an up-facing hit (<= 50 degrees, the walker's floor angle) with 1.8 m of headroom
    that is not inside a solid. Neighbours connect when the floor height differs by at most STEP.
  * Clearance of a node is the distance to the nearest missing neighbour (wall, drop, low ceiling).
  * Hands full: the case hangs in front of the body, its top at eye height and its near face HOLD_GAP from the
    body axis (grab.rs: Reach::Hands). The straight-line passage must fit max(capsule, case) and every pose on
    the path is swept with the case box.
"""
import argparse
import heapq
import json
import math
import sys
from collections import deque
from pathlib import Path

import bpy
import bmesh
from mathutils import Vector
from mathutils.bvhtree import BVHTree

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))

# ---- walker and carry values, read from the game's tuning so the study follows it --------------------------------
WALKER = json.loads((ROOT / 'content/tuning/walker.json').read_text())
GRAB = json.loads((ROOT / 'content/tuning/grab.json').read_text())
RADIUS = WALKER['radius']           # 0.35 m capsule radius
HEIGHT = WALKER['height']           # 1.8 m
WALK = WALKER['walk_speed']         # 5.0 m/s (spike value, not designed)
FLOOR_ANGLE = math.radians(WALKER['floor_max_angle_deg'])
EYE = 1.7                           # crates/exo_app/src/walker.rs EYE_HEIGHT
HOLD_GAP = GRAB['hold_gap']         # distance from the body axis to the near face of a carried case
SEATED_EYE = 1.2                    # above the bridge deck, as in starting_ship.pilot_eye_z
# A capsule rides over a ledge only while the contact normal stays inside the floor angle:
# h <= r (1 - cos angle). walker_core has no step-up code, so this is the physical limit.
LEDGE_LIMIT = RADIUS * (1 - math.cos(FLOOR_ANGLE))
STEP = 0.20                         # analysis step limit; risers between LEDGE_LIMIT and STEP are reported
GRID = 0.1
HEAD_START = .07                    # above cleats and thresholds (<= 5 cm) so they do not read as walls
LADDER_SPEED = 0.8                  # m/s, ASSUMPTION: the game has no ladder yet
LADDER_EXTRA = 1.0                  # s to grab on and let go
TWO_CREW = 2 * (2 * RADIUS)         # width where two bodies pass, no case
UP, DOWN = Vector((0, 0, 1)), Vector((0, 0, -1))
FOOT_EXCLUDE = ('Ladder', 'Coaming', 'Pilot', 'Ramp handrail')   # thin props: never a floor to stand on


# ---- scene helpers -----------------------------------------------------------------------------------------------
def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def mat_color(name, color, emit=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    out = nt.nodes.new('ShaderNodeOutputMaterial')
    if emit:
        e = nt.nodes.new('ShaderNodeEmission')
        e.inputs['Color'].default_value = (*color, 1)
        e.inputs['Strength'].default_value = emit
        nt.links.new(e.outputs[0], out.inputs[0])
    else:
        p = nt.nodes.new('ShaderNodeBsdfPrincipled')
        p.inputs['Base Color'].default_value = (*color, 1)
        p.inputs['Roughness'].default_value = .7
        nt.links.new(p.outputs[0], out.inputs[0])
    m.diffuse_color = (*color, 1)
    return m


def glass_mat():
    m = bpy.data.materials.new('walk glass')
    m.use_nodes = True
    nt = m.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    out = nt.nodes.new('ShaderNodeOutputMaterial')
    mix = nt.nodes.new('ShaderNodeMixShader')
    mix.inputs[0].default_value = 0.0     # pure see-through: no reflection of the fill light in the helm views
    tr = nt.nodes.new('ShaderNodeBsdfTransparent')
    gl = nt.nodes.new('ShaderNodeBsdfGlossy')
    gl.inputs['Roughness'].default_value = .05
    nt.links.new(tr.outputs[0], mix.inputs[1])
    nt.links.new(gl.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], out.inputs[0])
    return m


def new_box(name, x0, x1, y0, y1, z0, z1, mat, coll=None):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    for v in bm.verts:
        v.co = ((x0 + x1) / 2 + v.co.x * (x1 - x0), (y0 + y1) / 2 + v.co.y * (y1 - y0), (z0 + z1) / 2 + v.co.z * (z1 - z0))
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    d = bpy.data.meshes.new(name)
    bm.to_mesh(d)
    bm.free()
    d.materials.append(mat)
    o = bpy.data.objects.new(name, d)
    (coll or bpy.context.scene.collection).objects.link(o)
    return o


def new_cyl(name, x, y, z0, z1, r, mat, n=16, coll=None):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=n, radius1=r, radius2=r, depth=z1 - z0)
    for v in bm.verts:
        v.co = (x + v.co.x, y + v.co.y, (z0 + z1) / 2 + v.co.z)
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    d = bpy.data.meshes.new(name)
    bm.to_mesh(d)
    bm.free()
    d.materials.append(mat)
    o = bpy.data.objects.new(name, d)
    (coll or bpy.context.scene.collection).objects.link(o)
    return o


def mesh_objects(objs):
    return [o for o in objs if o.type == 'MESH']


def bbox(o):
    ws = [o.matrix_world @ Vector(c) for c in o.bound_box]
    return (min(w.x for w in ws), max(w.x for w in ws), min(w.y for w in ws), max(w.y for w in ws),
            min(w.z for w in ws), max(w.z for w in ws))


class World:
    """Triangles of a ship plus a ground plane, as three BVHs: everything that collides, what may be stood on,
    and what blocks sight (no glass, no ground)."""

    def __init__(self, objs, ground_z):
        self.objs = objs
        verts, tris = [], []
        self.parts = []                          # (triangle index range, object, is_glass, is_prop)
        for o in objs:
            me = o.data
            me.calc_loop_triangles()
            base = len(verts)
            verts.extend(o.matrix_world @ v.co for v in me.vertices)
            t0 = len(tris)
            tris.extend((base + t.vertices[0], base + t.vertices[1], base + t.vertices[2]) for t in me.loop_triangles)
            glass = any(s.material and ('glazing' in s.material.name or 'glass' in s.material.name.lower()) for s in o.material_slots)
            prop = o.name.startswith(FOOT_EXCLUDE)
            self.parts.append((t0, len(tris), o, glass, prop))
        self.verts, self.tris = verts, tris
        self.ground_z = ground_z
        gv = [Vector(p) for p in ((-120, -120, ground_z), (120, -120, ground_z), (120, 120, ground_z), (-120, 120, ground_z))]
        n = len(verts)
        gt = [(n, n + 1, n + 2), (n, n + 2, n + 3)]
        allv = verts + gv
        self.col = BVHTree.FromPolygons(allv, tris + gt)
        flo_tris = [t for (a, b, o, g, p) in self.parts if not p for t in tris[a:b]]
        self.flo = BVHTree.FromPolygons(allv, flo_tris + gt)
        opq_tris = [t for (a, b, o, g, p) in self.parts if not g for t in tris[a:b]]
        self.opq = BVHTree.FromPolygons(verts, opq_tris)

    def floor_z(self, x, y, zfrom=.45):
        loc, n, _, _ = self.flo.ray_cast(Vector((x, y, zfrom)), DOWN)
        return None if loc is None else loc.z

    def scan(self, p, d, maxd=6.0, bvh=None):
        loc, n, _, dist = (bvh or self.col).ray_cast(Vector(p), Vector(d).normalized(), maxd)
        return None if loc is None else dist


class Walk:
    """Walkability grid with several floors per column."""

    def __init__(self, world, x0, x1, y0, y1, ztop=.45):
        self.w, self.h = world, GRID
        # Odd offsets keep the sample rays off the design grid: a ray down a block edge hits a side face and loses the floor.
        x0, y0 = x0 + .0371, y0 + .0213
        self.x0, self.y0 = x0, y0
        self.nx, self.ny = int((x1 - x0) / GRID) + 1, int((y1 - y0) / GRID) + 1
        self.pos = []                            # node -> (x, y, z)
        self.cell = []                           # node -> (i, j)
        self.col = {}                            # (i, j) -> [node]
        cos = math.cos(FLOOR_ANGLE)
        flo, colb = world.flo, world.col
        zlow = world.ground_z - .5
        for i in range(self.nx):
            x = x0 + i * GRID
            for j in range(self.ny):
                y = y0 + j * GRID
                z, last = ztop, None
                while z > zlow:
                    loc, nrm, _, _ = flo.ray_cast(Vector((x, y, z)), DOWN)
                    if loc is None:
                        break
                    z = loc.z - .03
                    if nrm.z < cos or (last is not None and last - loc.z < .06):
                        continue
                    last = loc.z
                    # Headroom, and not inside a solid: a hit from inside shows an up-facing normal on the way up.
                    hl, hn, _, hd = colb.ray_cast(Vector((x, y, loc.z + HEAD_START)), UP)
                    if hl is not None and (hd < HEIGHT - .02 or hn.z > 0):
                        continue
                    n = len(self.pos)
                    self.pos.append((x, y, loc.z))
                    self.cell.append((i, j))
                    self.col.setdefault((i, j), []).append(n)
        self.build_graph()

    def near(self, x, y, z=None, within=.6):
        """Node nearest to a spot, preferring the floor closest to z."""
        i, j = round((x - self.x0) / GRID), round((y - self.y0) / GRID)
        best, bd = None, 1e9
        r = int(within / GRID) + 1
        for di in range(-r, r + 1):
            for dj in range(-r, r + 1):
                for n in self.col.get((i + di, j + dj), ()):
                    px, py, pz = self.pos[n]
                    d = math.hypot(px - x, py - y) + (0 if z is None else 3 * abs(pz - z))
                    if d < bd and (z is None or abs(pz - z) < .5):
                        best, bd = n, d
        return best

    def build_graph(self):
        N = len(self.pos)
        self.adj = [[] for _ in range(N)]
        self.missing = [0] * N
        self.diag_missing = [0] * N
        dirs = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]
        for n in range(N):
            i, j = self.cell[n]
            z = self.pos[n][2]
            for k, (di, dj) in enumerate(dirs):
                best, bd = None, STEP + 1e-9
                for m in self.col.get((i + di, j + dj), ()):
                    dz = abs(self.pos[m][2] - z)
                    if dz <= bd:
                        best, bd = m, dz
                if best is None:
                    if k < 4:
                        self.missing[n] += 1
                    else:
                        self.diag_missing[n] += 1
                else:
                    d = math.hypot(GRID * math.hypot(di, dj), self.pos[best][2] - z)
                    self.adj[n].append((best, d))
        # Each node picked its nearest floor per direction; make every edge two-way so a ramp walks back as well.
        have = [{m for m, _ in a} for a in self.adj]
        for n in range(N):
            for m, d in list(self.adj[n]):
                if n not in have[m]:
                    have[m].add(n)
                    self.adj[m].append((n, d))
        # Clearance by propagation from the nodes that touch an obstacle or a drop.
        self.c = [1e9] * N
        heap = []
        for n in range(N):
            if self.missing[n]:
                self.c[n] = .5 * GRID
            elif self.diag_missing[n]:
                self.c[n] = .71 * GRID
            else:
                continue
            heap.append((self.c[n], n))
        heapq.heapify(heap)
        while heap:
            c, n = heapq.heappop(heap)
            if c > self.c[n]:
                continue
            for m, d in self.adj[n]:
                nc = c + math.hypot(d, 0)
                if nc < self.c[m]:
                    self.c[m] = nc
                    heapq.heappush(heap, (nc, m))
        self.extra = {}                          # node -> [(node, length, seconds)]  hands-free links

    def add_link(self, a, b, length, seconds):
        self.extra.setdefault(a, []).append((b, length, seconds))
        self.extra.setdefault(b, []).append((a, length, seconds))

    def edges(self, n, r, hands_free, blocked=None):
        for m, d in self.adj[n]:
            if self.c[m] >= r and (blocked is None or m not in blocked):
                yield m, d, d, d / WALK
        if hands_free:
            for m, d, t in self.extra.get(n, ()):
                if self.c[m] >= r and (blocked is None or m not in blocked):
                    yield m, d, d, t

    def comfort_path(self, a, b, r, hands_free=True, blocked=None):
        """Shortest path among nodes with clearance >= r, with a mild cost near walls so the line runs where a
        person would walk. Returns the node list or None."""
        if self.c[a] < r or self.c[b] < r:
            return None
        dist, prev, heap = {a: 0.0}, {}, [(0.0, a)]
        while heap:
            d, n = heapq.heappop(heap)
            if n == b:
                break
            if d > dist[n]:
                continue
            for m, length, _, _ in self.edges(n, r, hands_free, blocked):
                w = length * (1 + 2.0 * max(0.0, .8 - self.c[m]))
                if d + w < dist.get(m, 1e18):
                    dist[m] = d + w
                    prev[m] = n
                    heapq.heappush(heap, (d + w, m))
        if b not in prev and a != b:
            return None
        path = [b]
        while path[-1] != a:
            path.append(prev[path[-1]])
        return path[::-1]

    def widest(self, a, b, hands_free=True):
        """Best achievable tightest passage between a and b: (clearance, node where it pinches)."""
        best, prev, heap = {a: self.c[a]}, {}, [(-self.c[a], a)]
        while heap:
            w, n = heapq.heappop(heap)
            w = -w
            if n == b:
                break
            if w < best[n]:
                continue
            for m, _, _, _ in self.edges(n, 0.0, hands_free):
                nw = min(w, self.c[m])
                if nw > best.get(m, -1):
                    best[m] = nw
                    prev[m] = n
                    heapq.heappush(heap, (-nw, m))
        if b not in best:
            return None, None
        path = [b]
        while path[-1] != a:
            path.append(prev[path[-1]])
        pinch = min(path, key=lambda n: self.c[n])
        return best[b], pinch

    def reachable(self, a, b, r, hands_free=True, blocked=None):
        if a in (blocked or ()) or b in (blocked or ()):
            return False
        seen, dq = {a}, deque([a])
        while dq:
            n = dq.popleft()
            if n == b:
                return True
            for m, _, _, _ in self.edges(n, r, hands_free, blocked):
                if m not in seen:
                    seen.add(m)
                    dq.append(m)
        return False

    def disc_at(self, x, y, z, radius):
        i, j = round((x - self.x0) / GRID), round((y - self.y0) / GRID)
        k = int(radius / GRID) + 1
        return [m for di in range(-k, k + 1) for dj in range(-k, k + 1) for m in self.col.get((i + di, j + dj), ())
                if abs(self.pos[m][2] - z) < .6 and math.hypot(self.pos[m][0] - x, self.pos[m][1] - y) <= radius]

    def disc(self, n, radius):
        """Nodes within radius (horizontal) of node n and within 1 m in height: a person or crate standing there."""
        px, py, pz = self.pos[n]
        i, j = self.cell[n]
        k = int(radius / GRID) + 1
        out = set()
        for di in range(-k, k + 1):
            for dj in range(-k, k + 1):
                for m in self.col.get((i + di, j + dj), ()):
                    q = self.pos[m]
                    if math.hypot(q[0] - px, q[1] - py) <= radius and abs(q[2] - pz) < 1.0:
                        out.add(m)
        return out


# ---- route measurement -----------------------------------------------------------------------------------------
def path_stats(walk, path, hands_free=True):
    pts = [walk.pos[n] for n in path]
    length, seconds, ladder = 0.0, 0.0, 0.0
    maxrise = 0.0
    for a, b in zip(path, path[1:]):
        d = math.dist(walk.pos[a], walk.pos[b])
        link = next(((L, t) for m, L, t in walk.extra.get(a, ()) if m == b), None)
        if link and d > .5:
            length += link[0]
            seconds += link[1]
            ladder += link[0]
        else:
            length += d
            seconds += d / WALK
            maxrise = max(maxrise, abs(walk.pos[b][2] - walk.pos[a][2]))
    return pts, length, seconds, ladder, maxrise


def swept_case(walk, path, s):
    """Poses along the path whose carried case box (s x s, centre HOLD_GAP + s/2 ahead of the axis) leaves free
    floor. Returns (failures, first failing spot)."""
    pts = [walk.pos[n] for n in path]
    fails, first = 0, None
    steps = [round(k * GRID, 3) for k in range(int(s / GRID) + 1)]
    for k in range(0, len(pts), 2):
        if math.dist(pts[k], pts[-1]) < HOLD_GAP + s:      # the last pose puts the case down where it belongs
            continue
        a, b = pts[max(0, k - 4)], pts[min(len(pts) - 1, k + 4)]
        if math.hypot(b[0] - a[0], b[1] - a[1]) < .2:
            continue
        th = math.atan2(b[1] - a[1], b[0] - a[0])
        ct, st = math.cos(th), math.sin(th)
        bad = False
        for u in steps:
            for v in steps:
                fu, fv = HOLD_GAP + u, v - s / 2
                x, y = pts[k][0] + ct * fu - st * fv, pts[k][1] + st * fu + ct * fv
                i, j = round((x - walk.x0) / GRID), round((y - walk.y0) / GRID)
                if not any(abs(walk.pos[m][2] - pts[k][2]) <= .7 for m in walk.col.get((i, j), ())):
                    bad = True
        if bad:
            fails += 1
            first = first or pts[k]
    return fails, first


def nearest_feature(features, p, within=2.0):
    best, bd = None, within
    for name, x, y, z in features:
        d = math.hypot(x - p[0], y - p[1]) + 2 * abs(z - p[2])
        if d < bd:
            best, bd = name, d
    return best or 'open floor'


def single_points(walk, path, a, b, r, hands_free, features):
    """Places where one person or crate (0.6 m radius) standing on the route makes b unreachable from a."""
    cuts = []
    pts = [walk.pos[n] for n in path]
    acc, marks = 0.0, [0]
    for k in range(1, len(path)):
        acc += math.dist(pts[k - 1], pts[k])
        if acc >= 1.0 or any(walk.extra.get(path[k - 1]) and m == path[k] for m, _, _ in walk.extra.get(path[k - 1], ())):
            marks.append(k)
            acc = 0.0
    for k in marks:
        if math.dist(pts[k], pts[0]) < 1.5 or math.dist(pts[k], pts[-1]) < 1.5:
            continue
        blocked = walk.disc(path[k], .6)
        if not walk.reachable(a, b, r, hands_free, blocked):
            cuts.append((round(pts[k][0], 1), round(pts[k][1], 1), round(pts[k][2], 2), nearest_feature(features, pts[k])))
    # merge neighbours that name the same feature
    merged = []
    for c in cuts:
        if merged and merged[-1][3] == c[3]:
            continue
        merged.append(c)
    return merged


def measure_route(walk, name, a, b, case, features, hands=None):
    """One row of the route table. case: carried case size in m, or None for free hands."""
    free = case is None
    r = RADIUS if free else max(RADIUS, case / 2)
    row = {'route': name, 'case_m': case, 'hands': 0 if free else 2}
    path = walk.comfort_path(a, b, r, free)
    if path is None:
        wd, pinch = walk.widest(a, b, free)
        row.update(ok=False, why='no route at clearance %.2f m (start %.2f, end %.2f)' % (r, walk.c[a], walk.c[b]), best_width_m=None if wd is None else round(2 * wd, 2))
        return row
    pts, length, seconds, ladder, rise = path_stats(walk, path, free)
    need = TWO_CREW if free else case + 2 * RADIUS
    feats = []
    for name_f, fx, fy, fz in features:
        if not any(abs(q[2] - fz) < .6 and math.hypot(q[0] - fx, q[1] - fy) < .9 for q in pts):
            continue
        cs = [walk.c[m] for m in walk.disc_at(fx, fy, fz, .15)]
        if cs:
            feats.append((round(2 * max(cs), 2), name_f))
    feats.sort()
    # The ladder takes one person at a time by nature.
    single = [f'{n} ({w} m)' for w, n in feats if w < need] + (['ladder'] if ladder else [])
    row.update(ok=True, length_m=round(length, 1), seconds=round(seconds, 1), ladder_m=round(ladder, 1),
               narrowest=feats[:3], single_file_at=single, pass_width_needed_m=round(need, 2),
               max_riser_m=round(rise, 3), z_start=round(pts[0][2], 2), z_end=round(pts[-1][2], 2),
               _pts=pts)
    if not free:
        f, first = swept_case(walk, path, case)
        row.update(swept_fail_poses=f, swept_first=None if first is None else [round(v, 1) for v in first])
    row['single_points'] = single_points(walk, path, a, b, r, free, features)
    return row


# ---- the shipped study -------------------------------------------------------------------------------------------
def export_rebuild(out):
    import starting_ship as S
    res = S.build()
    scene = res['exterior']
    rep = S.check_geometry(scene)
    bpy.context.window.scene = scene
    bpy.ops.object.select_all(action='DESELECT')
    for k, c in S.collections.items():
        if k not in S.REVIEW_ONLY:
            for o in c.objects:
                if o.type == 'MESH':
                    o.select_set(True)
    dest = Path(out)
    dest.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(filepath=str(dest / 'rebuilt-study.glb'), use_selection=True, use_active_scene=True,
                              export_apply=True, export_yup=True)
    keep = {k: rep[k] for k in ('status', 'extent_m', 'footprint_factor', 'door_widths_m', 'cargo_bay_m', 'reactor_hall_m',
                                'reactor_floor_levels_z', 'landing', 'ceiling_m', 'opaque_geometry_sha256', 'room_floor_area_m2')}
    (dest / 'rebuilt-stats.json').write_text(json.dumps(keep, indent=1))
    print('REBUILD', json.dumps(keep['extent_m']), keep['status'])


def import_glb(path):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    bpy.context.view_layer.update()
    return mesh_objects([o for o in bpy.data.objects if o not in before])


def vertex_set(objs):
    s = set()
    for o in objs:
        for v in o.data.vertices:
            w = o.matrix_world @ v.co
            s.add((round(w.x, 2), round(w.y, 2), round(w.z, 2)))
    return s


def extent(objs):
    bs = [bbox(o) for o in objs]
    return [round(min(b[0] for b in bs), 3), round(max(b[1] for b in bs), 3), round(min(b[2] for b in bs), 3),
            round(max(b[3] for b in bs), 3), round(min(b[4] for b in bs), 3), round(max(b[5] for b in bs), 3)]


def study_features(S):
    f = []
    F = S.FOOT
    for r1, r2, p, w in S.DOORS:
        f.append((f'door {r1}/{r2}', p[0] * F, p[1] * F, 0.0))
    f += [('cargo doorway', S.RX0 * F, 0.0, S.FLOOR_A), ('ramp head (exit)', S.HINGE[0] * F, 0.0, S.FLOOR_A),
          ('reactor step', S.HALL_X[0] * F, 0.0, S.FLOOR_A), ('ladder foot', -4.3, 0.0, S.FLOOR_A), ('ladder top', -2.7, 0.0, 0.0), ('reactor plinth gap', S.PLINTH_C[0] * F, -2.0, S.FLOOR_B)]
    return f


def door_table(S, world):
    """Declared against measured: width by a ray scan along the wall at 0.95 m, height by an up ray at the sill."""
    rows = []
    F = S.FOOT
    for r1, r2, p, w in S.DOORS:
        edge = next((a, b) for a, b in zip(S.ROOMS[r1], S.ROOMS[r1][1:] + S.ROOMS[r1][:1]) if S.on_edge(p, a, b))
        d = (Vector(edge[1]) - Vector(edge[0])).normalized()
        c = (p[0] * F, p[1] * F)
        # The edge direction stretches with the plan: the door widens with it.
        d = Vector((d.x * F, d.y * F)).normalized()
        o = (c[0], c[1], .95)
        a = world.scan(o, (d.x, d.y, 0), 4)
        b = world.scan(o, (-d.x, -d.y, 0), 4)
        h = world.scan((c[0], c[1], .05), (0, 0, 1), 5)
        rows.append({'door': f'{r1}/{r2}', 'declared_m': round(w * F, 2),
                     'clear_m': None if a is None or b is None else round(a + b, 2),
                     'clear_height_m': None if h is None else round(h + .05, 2)})
    return rows


def room_floors(S, world):
    out = {}
    for name, poly in S.ROOMS.items():
        cx = sum(p[0] for p in poly) / len(poly) * S.FOOT
        cy = sum(p[1] for p in poly) / len(poly) * S.FOOT
        if name == 'TURRET':
            cx, cy = -2.0 * S.FOOT, -1.5 * S.FOOT
        out[name] = None if world.floor_z(cx, cy) is None else round(world.floor_z(cx, cy), 3)
    for nm, (x, y, z) in {'CARGO': (-5.0, 2.0, -2.9), 'REACTOR hall': (.4, 2.0, -2.55), 'REACTOR tread': (-2.64, 2.0, -2.725),
                          'RAMP BAY': (-9.0, 0.0, -2.9), 'REACTOR plinth top': (-.72, 0.0, -2.25)}.items():
        zs = world.floor_z(x, y, z + .5)
        out[nm] = None if zs is None else round(zs, 3)
    return out


def point_in_poly(p, poly):
    x, y = p
    inside = False
    for (x1, y1), (x2, y2) in zip(poly, poly[1:] + poly[:1]):
        if (y1 > y) != (y2 > y) and x < (x2 - x1) * (y - y1) / (y2 - y1) + x1:
            inside = not inside
    return inside


def hole_probe(S, world):
    F = S.FOOT
    holes = {}
    rooms = {k: [(x * F, y * F) for x, y in v] for k, v in S.ROOMS.items()}
    rooms['CARGO'] = [(x * F, y * F) for x, y in S.rect(S.RX0, S.CARGO_X, -S.RHALF, S.RHALF)]
    rooms['REACTOR hall'] = [(x * F, y * F) for x, y in S.rect(S.CARGO_X, S.RX1, -S.RHALF, S.RHALF)]
    rooms['RAMP BAY'] = [(x * F, y * F) for x, y in S.BAY]
    for name, poly in rooms.items():
        lvl = S.FLOOR_A if name in ('CARGO', 'RAMP BAY') else (S.FLOOR_B if name == 'REACTOR hall' else 0.0)
        xs, ys = [p[0] for p in poly], [p[1] for p in poly]
        n = bad = 0
        spots = []
        x = min(xs) + .2
        while x < max(xs) - .2:
            y = min(ys) + .2
            while y < max(ys) - .2:
                if point_in_poly((x, y), poly):
                    n += 1
                    zs = world.floor_z(x, y, lvl + .45)
                    if zs is None or abs(zs - lvl) > .3:
                        bad += 1
                        spots.append((round(x, 1), round(y, 1)))
                y += .25
            x += .25
        holes[name] = {'probes': n, 'no_floor': bad, 'first': spots[:3]}
    return holes


def study_dims(S, world, walk, st):
    """Ramp, steps and the mismatches the game would show."""
    out = {}
    pad, exit_ = st['pad'], st['exit']
    # Ramp profile along y = 0 from the hinge aft.
    prof = []
    x = S.HINGE[0] * S.FOOT + .3
    while x > S.HINGE[0] * S.FOOT - 4.5:
        z = world.floor_z(x, 0.0, -2.0)
        prof.append((round(x, 2), None if z is None else round(z, 3)))
        x -= .25
    out['ramp_profile_y0'] = prof
    pts = [(x, z) for x, z in prof if z is not None and z < -2.85]
    ramp = [(x, z) for x, z in prof if z is not None and -4.2 < z < -2.8]
    if len(ramp) >= 2:
        (xa, za), (xb, zb) = ramp[0], ramp[-1]
        out['ramp_slope_deg'] = round(math.degrees(math.atan2(za - zb, xa - xb)), 1)
    lowest = min(v.z for v in world.verts)
    out['lowest_vertex_z'] = round(lowest, 3)
    out['ground_z_in_game'] = round(lowest - .05, 3)
    ramp_end = world.floor_z(S.HINGE[0] * S.FOOT - 3.1, 0.0, -2.0)
    out['ramp_end_above_terrain_m'] = None if ramp_end is None else round(ramp_end - (lowest - .05), 3)
    return out


def apron_gap(S, world, gz):
    """Lowest walkable point of the ramp plate against the terrain plane."""
    best = None
    x = S.HINGE[0] * S.FOOT - 2.5
    while x > S.HINGE[0] * S.FOOT - 3.6:
        z = world.floor_z(x, 0.0, -2.0)
        if z is not None and z > gz + .01:
            best = (round(x, 2), round(z - gz, 3))
        x -= .05
    return best


# ---- stations and visibility -------------------------------------------------------------------------------------
def helm_view(world, eye, gz):
    """From the seated eye: clear share of a forward fan and the steepest look-down that is not blocked."""
    e = Vector(eye)
    fan = [0, 0]
    for az in range(-50, 51, 5):
        for el in range(-25, 21, 5):
            a, l = math.radians(az), math.radians(el)
            d = Vector((math.cos(a) * math.cos(l), math.sin(a) * math.cos(l), math.sin(l)))
            fan[1] += 1
            if world.opq.ray_cast(e, d, 60)[0] is None:
                fan[0] += 1
    down = {}
    for az in (0, 20, 40):
        a = math.radians(az)
        last = 0
        for el in range(0, 81):
            l = math.radians(el)
            d = Vector((math.cos(a) * math.cos(l), math.sin(a) * math.cos(l), -math.sin(l)))
            if world.opq.ray_cast(e, d, 60)[0] is not None:
                break
            last = el
        ahead = (e.z - gz) / math.tan(math.radians(max(last, 1)))
        down[az] = {'steepest_clear_deg': last, 'ground_visible_from_m': round(ahead, 1)}
    return {'clear_share': round(fan[0] / fan[1], 2), 'fan': 'az -50..50, el -25..20 by 5', 'look_down': down,
            'eye_above_ground_m': round(e.z - gz, 2)}


def study_stations(S, gz):
    F = S.FOOT
    hx = S.pilot_x() * F
    return {
        'pad': (-15.0, 0.0, gz), 'c1': (-6.3, -2.2, S.FLOOR_A), 'c2': (-6.3, 2.2, S.FLOOR_A),
        'helm': (hx, 0.0, 0.0), 'reactor': (S.PLINTH_C[0] * F, -2.2, S.FLOOR_B), 'pump': (.55, 2.3, S.FLOOR_B),
        'exit': (S.HINGE[0] * F, 0.0, S.FLOOR_A),
        'ladder_foot': (-4.3, 0.0, S.FLOOR_A), 'ladder_top': (-2.7, 0.0, 0.0),
        'ramp_foot': (S.HINGE[0] * F - 2.99, 0.0, gz),
        'airlock_in': (-1.5 * F, 7.9, 0.0), 'airlock_out': (-1.5 * F, 10.6, 0.0),
    }


def add_study_markers(S, st, gz):
    """Blockout only: helm desk (an obstacle, also in the view), and everything else for the renders."""
    mats = marker_mats()
    hx = st['helm'][0]
    desk = [new_box('Helm desk', hx + .9, hx + 1.5, -.9, .9, 0, .6, mats['teal'])]
    return desk, mats


def marker_mats():
    return {
        'teal': mat_color('m teal', (.247, .498, .471)),
        'amber': mat_color('m amber', (1.0, .70, .36), 1.6),
        'blue': mat_color('m blue', (.435, .722, 1.0), 1.3),
        'case': mat_color('m case', (.80, .55, .20)),
        'screen': mat_color('m screen', (.435, .722, 1.0), 2.5),
        'pale': mat_color('m pale', (.85, .83, .78)),
        'figure': mat_color('m figure', (.25, .25, .28)),
        'red': mat_color('m red', (.9, .12, .1), 3.0),
        'ground': mat_color('m ground', (.30, .31, .28)),
        'zone_cargo': mat_color('z cargo', (.55, .45, .25)),
        'zone_reactor': mat_color('z reactor', (.32, .38, .42)),
        'zone_crew': mat_color('z crew', (.60, .52, .30)),
        'zone_bridge': mat_color('z bridge', (.20, .36, .40)),
        'zone_spine': mat_color('z spine', (.50, .50, .48)),
        'wall': mat_color('w wall', (.78, .76, .70)),
        'roof': mat_color('w roof', (.70, .70, .66)),
    }


# ---- clean-sheet alternative -------------------------------------------------------------------------------------
class Alt:
    """One deck, no ladder: aft ramp, cargo bay, three parallel routes forward (spine, reactor room, crew room),
    bridge at the bow. Dimensions are the study's own (doors 2.2 m, ceiling 2.8 m, seated eye 1.2 m, helm 1.7 m
    behind the glass), nothing tuned for the metrics."""
    GZ = -1.1
    FLOOR_T = .25

    def __init__(self):
        self.features = []
        self.build()

    def build(self):
        M = marker_mats()
        self.M = M
        objs = []
        W, h, t = 3.6, 2.8, .2
        X0, X1 = -8.0, 11.6
        def box(*a, **k):
            o = new_box(*a, **k)
            objs.append(o)
            return o
        # floor tinted by zone
        box('floor cargo', X0, -2.0, -W - .1, W + .1, -self.FLOOR_T, 0, M['zone_cargo'])
        box('floor spine', -2.0, 5.0, -1.0, 1.0, -self.FLOOR_T, 0, M['zone_spine'])
        box('floor reactor', -2.0, 5.0, 1.0, W + .1, -self.FLOOR_T, 0, M['zone_reactor'])
        box('floor crew', -2.0, 5.0, -W - .1, -1.0, -self.FLOOR_T, 0, M['zone_crew'])
        box('floor bridge', 5.0, X1, -W - .1, W + .1, -self.FLOOR_T, 0, M['zone_bridge'])
        box('roof', X0, X1, -W - .1, W + .1, h, h + .2, M['roof'])
        # outer side walls
        for s in (-1, 1):
            box('outer wall', X0, X1, s * (W + .1) - t / 2, s * (W + .1) + t / 2, 0, h, M['wall'])
        # aft wall with the exit opening (3.0 wide, 2.4 high); the lit frame is a marker
        box('aft wall', X0 - t / 2, X0 + t / 2, 1.5, W + .1, 0, h, M['wall'])
        box('aft wall', X0 - t / 2, X0 + t / 2, -(W + .1), -1.5, 0, h, M['wall'])
        box('aft header', X0 - t / 2, X0 + t / 2, -1.5, 1.5, 2.4, h, M['wall'])
        self.features.append(('exit (aft hatch)', X0, 0.0, 0.0))
        # cross walls with doors
        def wall_x(x, doors, label):
            segs = []
            cur = -W - .1
            for yc, w in sorted(doors):
                segs.append((cur, yc - w / 2))
                box(f'{label} header', x - t / 2, x + t / 2, yc - w / 2, yc + w / 2, 2.2, h, M['wall'])
                self.features.append((f'door {label} y{yc:+.2f}', x, yc, 0.0))
                cur = yc + w / 2
            segs.append((cur, W + .1))
            for a, b in segs:
                if b > a + 1e-6:
                    box(f'{label} wall', x - t / 2, x + t / 2, a, b, 0, h, M['wall'])
        wall_x(-2.0, [(0.0, 1.8), (2.35, 1.6), (-2.35, 1.6)], 'cargo bulkhead')
        wall_x(5.0, [(0.0, 1.8), (2.35, 1.6), (-2.35, 1.6)], 'bridge bulkhead')
        # spine walls along x with a door each into the side rooms
        for s in (-1, 1):
            y = s * 1.1
            box('spine wall', -2.0, 1.5 - .75, y - t / 2, y + t / 2, 0, h, M['wall'])
            box('spine wall', 1.5 + .75, 5.0, y - t / 2, y + t / 2, 0, h, M['wall'])
            box('spine door header', 1.5 - .75, 1.5 + .75, y - t / 2, y + t / 2, 2.2, h, M['wall'])
            self.features.append((f'door spine/{"reactor" if s > 0 else "crew"}', 1.5, y, 0.0))
        # bow glazing: the sill is the floor, a rail at 0.9 m is not needed for a blockout
        g = box('GLASS bow', X1 - .05, X1 + .05, -W - .1, W + .1, .05, h, glass_mat())
        # ramp
        hinge = (X0, 0.0)
        run = 3.4
        self.ramp_foot = X0 - run
        rl = math.hypot(run, -self.GZ)
        ramp = new_box('Aft ramp', -rl, 0, -1.5, 1.5, -.1, 0, M['pale'])
        # the plate lies at x in [-rl, 0]; turning it about Y by -slope tips its aft end down
        ramp.rotation_euler = (0, -math.atan2(-self.GZ, run), 0)
        ramp.location = (X0, 0, 0)
        objs.append(ramp)
        self.objs = objs
        bpy.context.view_layer.update()
        self.W, self.X0, self.X1 = W, X0, X1
        seat = X1 - 1.7
        self.st = {'pad': (X0 - run - 3.2, 0.0, self.GZ), 'c1': (-6.2, -2.3, 0.0), 'c2': (-6.2, 2.3, 0.0),
                   'helm': (seat, 0.0, 0.0), 'reactor': (.6, 2.8, 0.0), 'pump': (3.8, 2.8, 0.0),
                   'exit': (X0, 0.0, 0.0), 'ramp_foot': (X0 - run, 0.0, self.GZ)}
        self.desk = [new_box('Helm desk', seat + .9, seat + 1.5, -.9, .9, 0, .6, M['teal'])]
        objs += self.desk
        self.features += [('helm', seat, 0.0, 0.0), ('spine corridor', 1.5, 0.0, 0.0), ('spine corridor fore', 3.5, 0.0, 0.0),
                          ('reactor room', 1.5, 2.3, 0.0), ('crew room', 1.5, -2.3, 0.0), ('aft ramp', X0 - 1.5, 0.0, -.5)]
        self.glass = g


# ---- analysis driver -------------------------------------------------------------------------------------------
ROUTES = [
    ('R1a pad -> cargo C1, 0.5 m case', 'pad', 'c1', .5),
    ('R1b pad -> cargo C2, 1.0 m case', 'pad', 'c2', 1.0),
    ('R2 cargo -> bridge (helm)', 'c1', 'helm', None),
    ('R3 bridge (helm) -> reactor service', 'helm', 'reactor', None),
    ('R4 reactor service -> exit', 'reactor', 'exit', None),
    ('R5 pump service -> exit', 'pump', 'exit', None),
]


def analyse(layout, objs, st, ground_z, features, ladder=None, extent_box=None):
    world = World(objs, ground_z)
    walk = Walk(world, *extent_box)
    node = {k: walk.near(v[0], v[1], v[2]) for k, v in st.items() if k not in ('ramp_foot',)}
    if ladder:
        a, b = node['ladder_foot'], node['ladder_top']
        dz = walk.pos[b][2] - walk.pos[a][2]
        walk.add_link(a, b, dz, dz / LADDER_SPEED + LADDER_EXTRA)
    rows = []
    for name, a, b, case in ROUTES:
        if node.get(a) is None or node.get(b) is None:
            rows.append({'route': name, 'ok': False, 'why': 'station not on a walkable floor'})
            continue
        rows.append(measure_route(walk, name, node[a], node[b], case, features))
    # the ladder with hands full: no route, shown by asking for it explicitly
    return world, walk, node, rows


def run_study(out, renders, render):
    import starting_ship as S
    reset_scene()
    objs = import_glb(ROOT / 'content/ship/starting-ship-study.glb')
    res = {'layout': 'study', 'source': 'content/ship/starting-ship-study.glb'}
    res['tris'] = sum(len(o.data.polygons) for o in objs)
    res['extent_xyz'] = extent(objs)
    res['unit_scale'] = bpy.context.scene.unit_settings.scale_length
    rb = Path(out) / 'rebuilt-stats.json'
    if rb.exists():
        rs = json.loads(rb.read_text())
        res['rebuild_extent'] = rs['extent_m']
        glb2 = Path(out) / 'rebuilt-study.glb'
        if glb2.exists():
            before = vertex_set(objs)
            more = import_glb(glb2)
            after = {(x, y, z) for (x, y, z) in vertex_set(more)}
            # the second import sits on top of the first: split by object list
            res['rebuilt_vs_committed'] = {'committed_vertices': len(before), 'rebuilt_vertices': len(after),
                                           'only_committed': len(before - after), 'only_rebuilt': len(after - before),
                                           'rebuilt_extent_xyz': extent(more)}
            for o in more:
                bpy.data.objects.remove(o, do_unlink=True)
    lowest = min(extent(objs)[4:5])
    gz = lowest - .05
    st = study_stations(S, gz)
    desk, mats = add_study_markers(S, st, gz)
    allobj = objs + desk
    bpy.context.view_layer.update()
    feats = study_features(S)
    world, walk, node, rows = analyse('study', allobj, st, gz, feats, ladder=True, extent_box=(-17.5, 15.5, -14.0, 14.0))
    res['doors'] = door_table(S, world)
    res['floors'] = room_floors(S, world)
    res['holes'] = hole_probe(S, world)
    res['dims'] = study_dims(S, world, walk, st)
    res['ramp_end_gap'] = apron_gap(S, world, gz)
    res['helm_view'] = helm_view(world, (st['helm'][0], 0.0, SEATED_EYE), gz)
    res['routes'] = rows
    res['stations'] = {k: [round(v, 2) for v in p] for k, p in st.items()}
    res['ground_z'] = round(gz, 3)
    res['nodes'] = len(walk.pos)
    # ladder with a case: nothing to compute, but prove it by asking
    a, b = node['c1'], node['helm']
    res['case_over_ladder'] = walk.comfort_path(a, b, RADIUS, False) is not None
    # the airlock: can a walker stand beyond its outer door?
    ai, ao = node.get('airlock_in'), walk.near(*st['airlock_out'][:2], st['airlock_out'][2], within=2.0)
    res['airlock'] = {'inside_reachable_from_helm': ai is not None and walk.reachable(node['helm'], ai, RADIUS, True),
                      'outside_floor_node': ao is not None}
    # stations reachable at all
    res['all_stations_reachable'] = {k: (n is not None) for k, n in node.items()}
    dump(res, Path(out) / 'results_study.json')
    print('STUDY nodes', len(walk.pos))
    if render:
        sc, M = setup_scene(gz)
        stations_markers(st, M, None, 'study')
        new_cyl('reactor core', S.PLINTH_C[0] * S.FOOT, 0.0, S.PLINTH_TOP, S.PLINTH_TOP + 1.6, .7, M['amber'])
        F = S.FOOT
        deck = [(S.ROOM_TEXT.get(n, n), sum(p[0] for p in poly) / len(poly) * F, sum(p[1] for p in poly) / len(poly) * F, 0, .55) for n, poly in S.ROOMS.items() if n != 'TURRET']
        deck += [('TURRET + LADDER', -5.6 * F, -1.8 * F, 0, .5), ('HELM', st['helm'][0] + 1.6, 0, 0, .55), ('AIRLOCK (door shut)', -1.5 * F, 7.4, 0, .45)]
        low = [('CARGO', -5.0 * F / F * 1.2, 2.2, S.FLOOR_A, .55), ('REACTOR HALL', .2, 2.9, S.FLOOR_B, .55), ('RAMP BAY', -8.9, 2.2, S.FLOOR_A, .4),
               ('EXIT', st['exit'][0] - .2, -2.2, S.FLOOR_A, .5), ('C1 .5', st['c1'][0], st['c1'][1] - .9, S.FLOOR_A, .45), ('C2 1.0', st['c2'][0], st['c2'][1] + .9, S.FLOOR_A, .45),
               ('PUMP', st['pump'][0], st['pump'][1] + .8, S.FLOOR_B, .45), ('REACTOR PANEL', st['reactor'][0], st['reactor'][1] - .9, S.FLOOR_B, .45),
               ('LADDER', -4.82, -.9, S.FLOOR_A, .45), ('PAD', st['pad'][0], 0.0, gz, .6)]
        ctx = {'tag': 'study', 'st': st, 'rows': rows, 'gz': gz, 'M': M, 'objs': allobj, 'features': feats,
               'plan_centre': (-.9, 0.0), 'levels': [('deck', -1.4, None, 1.5), ('reactor_level', None, -1.4, -1.0)],
               'labels': {'deck': deck, 'reactor_level': low}}
        render_layout(ctx, renders)
    return res


# ---- renders -----------------------------------------------------------------------------------------------------
CAM_LENS, CAM_SENSOR, RES = 20.0, 36.0, (960, 540)    # one camera for every eye view of every layout
PLAN_SCALE = 40.0                                     # metres across the plan image, both layouts
ROUTE_COLORS = {'R1': (1.0, .70, .36), 'R2': (.55, .95, .85), 'R3': (.435, .722, 1.0), 'R4': (.75, 1.0, .45), 'R5': (.95, .55, .95)}


def setup_scene(gz):
    sc = bpy.context.scene
    sc.render.engine = 'CYCLES'
    sc.cycles.device = 'CPU'
    sc.cycles.samples = 32
    sc.cycles.use_denoising = True
    sc.render.resolution_x, sc.render.resolution_y = RES
    sc.render.resolution_percentage = 100
    sc.render.threads_mode = 'FIXED'
    sc.render.threads = 4
    sc.render.image_settings.file_format = 'PNG'
    sc.view_settings.view_transform = 'Standard'     # keeps the route colours as chosen
    w = bpy.data.worlds.new('walk world')
    sc.world = w
    w.use_nodes = True
    bg = w.node_tree.nodes['Background']
    bg.inputs['Color'].default_value = (.55, .62, .72, 1)
    bg.inputs['Strength'].default_value = .9
    sun = bpy.data.lights.new('sun', 'SUN')
    sun.energy = 3.0
    so = bpy.data.objects.new('sun', sun)
    so.rotation_euler = (math.radians(50), 0, math.radians(-35))
    sc.collection.objects.link(so)
    M = marker_mats()
    new_box('walk ground', -120, 120, -120, 120, gz - .3, gz, M['ground'])
    return sc, M


def add_camera(name, loc, target, ortho=None):
    cd = bpy.data.cameras.new(name)
    cd.sensor_width = CAM_SENSOR
    cd.clip_start, cd.clip_end = .05, 500
    if ortho:
        cd.type = 'ORTHO'
        cd.ortho_scale = ortho
    else:
        cd.lens = CAM_LENS
    co = bpy.data.objects.new(name, cd)
    bpy.context.scene.collection.objects.link(co)
    co.location = loc
    co.rotation_euler = (Vector(target) - Vector(loc)).to_track_quat('-Z', 'Y').to_euler()
    return co


def eye_light(cam):
    """The same fill light on every eye view: a warm point light just above and behind the camera."""
    ld = bpy.data.lights.new('fill', 'POINT')
    ld.energy, ld.shadow_soft_size = 80, .3
    lo = bpy.data.objects.new('fill', ld)
    lo.location = cam.location + Vector((0, 0, .5))
    bpy.context.scene.collection.objects.link(lo)
    return lo


def shoot(cam, path, hide=(), extra_lights=True):
    sc = bpy.context.scene
    sc.camera = cam
    fill = eye_light(cam) if cam.data.type == 'PERSP' and extra_lights else None
    hidden = []
    for o in hide:
        o.hide_render = True
        hidden.append(o)
    sc.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    for o in hidden:
        o.hide_render = False
    if fill:
        bpy.data.objects.remove(fill, do_unlink=True)


def lamp(name, loc, color, power, size=.5):
    ld = bpy.data.lights.new(name, 'POINT')
    ld.energy, ld.color, ld.shadow_soft_size = power, color, size
    lo = bpy.data.objects.new(name, ld)
    lo.location = loc
    bpy.context.scene.collection.objects.link(lo)


def label(text_, x, y, z, size, mat, rot=(0, 0, 0)):
    d = bpy.data.curves.new(text_, 'FONT')
    d.body, d.size = text_, size
    d.align_x = d.align_y = 'CENTER'
    d.extrude = .002
    d.materials.append(mat)
    o = bpy.data.objects.new('label ' + text_, d)
    o.location, o.rotation_euler = (x, y, z), rot
    bpy.context.scene.collection.objects.link(o)
    return o


def polyline(name, pts, mat, width=.09):
    cu = bpy.data.curves.new(name, 'CURVE')
    cu.dimensions = '3D'
    cu.bevel_depth = width
    cu.bevel_resolution = 1
    sp = cu.splines.new('POLY')
    sp.points.add(len(pts) - 1)
    for k, p in enumerate(pts):
        sp.points[k].co = (p[0], p[1], p[2], 1)
    cu.materials.append(mat)
    o = bpy.data.objects.new(name, cu)
    bpy.context.scene.collection.objects.link(o)
    return o


def stations_markers(st, M, floor_exit, kind):
    """Blockout markers, forms and light colours per function: amber exit frame, blue helm, orange reactor, blue pump."""
    ex, ey, ez = st['exit']
    hw, top = (1.5, 2.4) if kind == 'alt' else (1.45, 2.3)
    new_box('exit frame L', ex - .08, ex + .08, ey - hw - .12, ey - hw, ez, ez + top, M['amber'])
    new_box('exit frame R', ex - .08, ex + .08, ey + hw, ey + hw + .12, ez, ez + top, M['amber'])
    new_box('exit frame top', ex - .08, ex + .08, ey - hw - .12, ey + hw + .12, ez + top, ez + top + .12, M['amber'])
    new_box('exit floor strip', ex - .5, ex + .5, ey - hw, ey + hw, ez + .005, ez + .02, M['amber'])
    lamp('exit lamp', (ex + .3, ey, ez + 2.0), (1, .7, .36), 150)
    hx, hy, hz = st['helm']
    new_box('helm seat', hx - .25, hx + .25, -.25, .25, hz, hz + .45, M['teal'])
    new_box('helm screen', hx + 1.0, hx + 1.4, -.7, .7, .6, .85, M['screen'])
    lamp('helm lamp', (hx - .6, 0, hz + 2.3), (.435, .722, 1.0), 40)
    px, py, pz = st['pump']
    new_box('pump body', px - .3, px + .3, py - .4, py + .4, pz, pz + 1.1, M['pale'])
    new_box('pump panel', px - .32, px - .28, py - .3, py + .3, pz + .6, pz + 1.0, M['blue'])
    rx, ry, rz = st['reactor']
    new_box('reactor service post', rx - .2, rx + .2, ry - .3, ry + .3, rz, rz + 1.2, M['pale'])
    new_box('reactor service panel', rx - .22, rx + .22, ry - .25, ry + .25, rz + .8, rz + 1.1, M['amber'])
    lamp('reactor lamp', (rx, ry, rz + 2.0), (1, .55, .2), 100)
    for key, size, tint in (('c1', .5, 'case'), ('c2', 1.0, 'case')):
        cx, cy, cz = st[key]
        new_box(f'{key} pad', cx - .65, cx + .65, cy - .65, cy + .65, cz, cz + .02, M['amber'])
        new_box(f'{key} case', cx - size / 2, cx + size / 2, cy - size / 2, cy + size / 2, cz + .02, cz + .02 + size, M[tint])


def fig_and_case(P, t, s, M, floor_z):
    """Walker blockout carrying a case s x s x s: body axis behind P by HOLD_GAP + s/2, case top at eye height."""
    ax, ay = P[0] - t[0] * (HOLD_GAP + s / 2), P[1] - t[1] * (HOLD_GAP + s / 2)
    new_cyl('figure', ax, ay, floor_z, floor_z + 1.7, RADIUS, M['figure'])
    th = math.atan2(t[1], t[0])
    case = new_box('carried case', -s / 2, s / 2, -s / 2, s / 2, 0, s, M['case'])
    case.location = (P[0], P[1], floor_z + EYE - s)
    case.rotation_euler.z = th
    return ax, ay


def segs_by_level(pts, lo=None, hi=None):
    """Polyline pieces whose z lies in [lo, hi): a route that climbs a ladder shows on each plan only where it is."""
    out, cur = [], []
    for p in pts:
        if (lo is None or p[2] >= lo) and (hi is None or p[2] < hi):
            cur.append(p)
        else:
            if len(cur) > 1:
                out.append(cur)
            cur = []
    if len(cur) > 1:
        out.append(cur)
    return out


def render_layout(ctx, renders):
    tag, st, rows, gz, M = ctx['tag'], ctx['st'], ctx['rows'], ctx['gz'], ctx['M']
    renders = Path(renders)
    renders.mkdir(parents=True, exist_ok=True)
    objs = ctx['objs']
    # glass: one transparent material for every glazing slot (the importer's blend modes do not render well)
    gm = glass_mat()
    for o in objs:
        for slot in o.material_slots:
            if slot.material and 'glazing' in slot.material.name:
                slot.material = gm
    hx, hy, hz = st['helm']
    exit_ = st['exit']
    # --- eye views, identical camera and fill light for every layout
    cam = add_camera('helm level', (hx, hy, hz + SEATED_EYE), (hx + 10, hy, hz + SEATED_EYE))
    shoot(cam, renders / f'{tag}_helm_level.png')
    d = math.radians(25)
    cam = add_camera('helm down', (hx, hy, hz + SEATED_EYE), (hx + 10 * math.cos(d), hy, hz + SEATED_EYE - 10 * math.sin(d)))
    shoot(cam, renders / f'{tag}_helm_down25.png')
    rf = st['ramp_foot']
    cam = add_camera('apron', (rf[0] - 8.0, 0.0, gz + EYE), (exit_[0], 0.0, exit_[2] + 1.0))
    shoot(cam, renders / f'{tag}_apron_approach.png')
    # --- carried case at the narrowest door of the pad -> cargo route with the 1.0 m case
    row = next(r for r in rows if r['route'].startswith('R1b'))
    nar = row['narrowest'][0][1]
    f = next((f for f in ctx['features'] if f[0] == nar), None)
    pts = row['_pts']
    k = min(range(len(pts)), key=lambda i: math.hypot(pts[i][0] - f[1], pts[i][1] - f[2]) + 2 * abs(pts[i][2] - f[3]))
    a, b = pts[max(0, k - 5)], pts[min(len(pts) - 1, k + 5)]
    t = Vector((b[0] - a[0], b[1] - a[1], 0)).normalized()
    P = pts[k]
    ax, ay = fig_and_case(P, t, 1.0, M, P[2])
    left = Vector((-t.y, t.x, 0))
    cp = Vector((ax, ay, P[2] + 1.75)) - t * 2.6 + left * 1.0
    cam = add_camera('carried', cp, (P[0], P[1], P[2] + 1.0))
    shoot(cam, renders / f'{tag}_carried_case_{nar.replace(" ", "_").replace("/", "-")}.png')
    for o in list(bpy.data.objects):
        if o.name.startswith(('figure', 'carried case')):
            bpy.data.objects.remove(o, do_unlink=True)
    # --- overhead plans: hide what lies above the cut, route lines, labels
    cx = ctx['plan_centre']
    pcam = add_camera('plan', (cx[0], cx[1], 40), (cx[0], cx[1], 0), ortho=PLAN_SCALE)
    lab = mat_color('lab', (1, 1, 1), 2.0)
    for lvl_name, lo, hi, cut in ctx['levels']:
        hide = [o for o in objs if bbox(o)[4] >= cut]
        made = []
        for r in rows:
            if '_pts' not in r:
                continue
            col = ROUTE_COLORS[r['route'][:2]]
            m = mat_color('route ' + r['route'][:2], col, 1.5)
            for seg in segs_by_level(r['_pts'], lo, hi):
                made.append(polyline('route', [(p[0], p[1], max(p[2], lo if lo is not None else p[2]) + .15 + .05 * int(r['route'][1])) for p in seg], m, .07 if r['case_m'] != 1.0 else .09))
        for text_, x, y, z, size in ctx['labels'].get(lvl_name, []):
            made.append(label(text_, x, y, z + .3, size, lab))
        # legend
        ly = cx[1] + PLAN_SCALE * RES[1] / RES[0] / 2 - 1.2
        lx = cx[0] - PLAN_SCALE / 2 + 1.0
        for i, (rk, col) in enumerate(ROUTE_COLORS.items()):
            nm = next((r['route'] for r in rows if r['route'].startswith(rk)), rk)
            made.append(polyline('legend', [(lx, ly - i * 1.0, 10), (lx + 1.6, ly - i * 1.0, 10)], mat_color('lg' + rk, col, 1.5), .12))
            lb = label(nm, lx + 2.0, ly - i * 1.0, 10, .62, lab)
            lb.data.align_x = 'LEFT'
            made.append(lb)
        shoot(pcam, renders / f'{tag}_plan_{lvl_name}.png', hide=hide, extra_lights=False)
        for o in made:
            bpy.data.objects.remove(o, do_unlink=True)
    print('RENDERED', tag)


def run_alt(out, renders, render):
    reset_scene()
    alt = Alt()
    st, gz = alt.st, Alt.GZ
    feats = alt.features
    world, walk, node, rows = analyse('alt', alt.objs, st, gz, feats, ladder=None, extent_box=(-15.5, 13.0, -7.0, 7.0))
    res = {'layout': 'alt', 'routes': rows, 'stations': {k: [round(v, 2) for v in p] for k, p in st.items()}, 'ground_z': gz,
           'nodes': len(walk.pos), 'helm_view': helm_view(world, (st['helm'][0], 0.0, SEATED_EYE), gz)}
    ext = extent(alt.objs)
    res['extent_xyz'] = ext
    res['floor_area_m2'] = round((alt.X1 - alt.X0) * (2 * alt.W + .2), 1)
    res['single_point_check'] = {}
    dump(res, Path(out) / 'results_alt.json')
    if render:
        sc, M = setup_scene(gz)
        stations_markers(st, M, None, 'alt')
        # reactor core beside the service panel
        new_cyl('reactor core', 2.4, 2.5, 0, 2.2, .6, M['amber'])
        labels = {'deck': [(n, x, y, 0, .6) for n, x, y in (('CARGO', -5.0, 0.0), ('SPINE', 1.5, 0.0), ('REACTOR', 1.5, 2.6), ('CREW', 1.5, -2.6), ('BRIDGE', 8.0, 2.6))]
                  + [('HELM', st['helm'][0] + 1.6, 0, 0, .6), ('EXIT', st['exit'][0] - .2, 0, 0, .6), ('C1 .5', st['c1'][0], st['c1'][1], 0, .5),
                     ('C2 1.0', st['c2'][0], st['c2'][1], 0, .5), ('PUMP', st['pump'][0], st['pump'][1] + .9, 0, .5),
                     ('REACTOR PANEL', st['reactor'][0], st['reactor'][1] - .9, 0, .5)]}
        ctx = {'tag': 'alt', 'st': st, 'rows': rows, 'gz': gz, 'M': M, 'objs': alt.objs + alt.desk, 'features': feats,
               'plan_centre': (-0.5, 0.0), 'levels': [('deck', None, None, 2.5)], 'labels': labels}
        render_layout(ctx, renders)
    return res


def dump(res, path):
    def clean(o):
        if isinstance(o, dict):
            return {k: clean(v) for k, v in o.items() if not str(k).startswith('_')}
        if isinstance(o, (list, tuple)):
            return [clean(v) for v in o]
        return o
    Path(path).write_text(json.dumps(clean(res), indent=1))


# ---- cabin numbers (read from crates/exo_app/src/ship.rs, no code run) -------------------------------------------
CABIN = {
    'floor_top_y': .3, 'inner_x': 2.0, 'z_from_to': (-4.0, 4.0), 'roof_y': 3.05, 'roof_thick': .3,
    'clear_height': 3.05 - .15 - .3, 'ramp_end_z': 6.6, 'ramp_top_y': .3, 'ramp_end_y': -.5, 'ramp_width': 3.0,
    'ramp_slope_deg': round(math.degrees(math.atan2(.8, 2.6)), 1), 'seat': (0, .6, -3), 'floor_area_m2': 4.0 * 8.0,
}


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--stage', choices=['rebuild', 'walk'], required=True)
    ap.add_argument('--layout', choices=['study', 'alt'], default='study')
    ap.add_argument('--out', required=True)
    ap.add_argument('--renders')
    ap.add_argument('--render', action='store_true')
    a = ap.parse_args(argv)
    if a.stage == 'rebuild':
        export_rebuild(a.out)
        return
    Path(a.out).mkdir(parents=True, exist_ok=True)
    if a.layout == 'study':
        run_study(a.out, a.renders, a.render)
    else:
        run_alt(a.out, a.renders, a.render)


if __name__ == '__main__':
    main()
