"""Panorama glazing of the bridge: deck windows beside the helm that run on into a glazed chin, and
blade posts turned to the pilot. hull.py calls `glaze` on the built hull, before the export.

The openings are cut along planes through the pilot's eye, so the depth of deck and keel hides
nothing. The colliders stay as they are: the deck pane is walked on like the deck it replaces.
Model frame: bow +X, port +Y, up +Z, deck at z 0.
"""
import math

import bmesh
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree

import hull_layout as L

EYE = Vector(L.g2b(L.PILOT_EYE))
NOSE = -L.BOW                                    # inner face of the bow glass wall
# The opening on the deck plane, port side: (x, y) inner aft, outer aft, outer fore, inner fore. The fore
# points lie past the windscreen: sight lines through them clear the old sill, so both panes join up.
OPENING = ((13.02, 0.67), (13.02, 2.58), (14.30, 2.24), (14.30, 0.67))
KEEL_NOSE = 14.52                                # nothing of the keel lies further forward
STEPS = 14                                       # sight lines per edge that carry the opening to the keel


def opening(side):
    return [Vector((x, side * y, 0.0)) for x, y in OPENING]


def cut_planes(corners):
    mid = sum(corners, Vector()) / 4
    out = []
    for a, b in zip(corners, corners[1:] + corners[:1]):
        n = (a - EYE).cross(b - EYE).normalized()
        out.append(n if n.dot(mid - EYE) > 0 else -n)
    return out


def in_nose(f, side):
    xs, ys, zs = ([v.co[i] for v in f.verts] for i in range(3))
    return max(xs) > 12.8 and max(y * side for y in ys) > 0 and max(zs) < 0.3 and min(zs) > -1.7


class Parts:
    """Adds simple solids to the hull's bmesh, by material key."""

    def __init__(self, bm, obj, mats):
        self.bm, self.obj, self.mats = bm, obj, mats

    def slot(self, key):
        ms = self.obj.data.materials
        if self.mats[key].name not in ms:
            ms.append(self.mats[key])
        return ms.find(self.mats[key].name)

    def face(self, pts, key):
        f = self.bm.faces.new([self.bm.verts.new(p) for p in pts])
        f.material_index = self.slot(key)
        return f

    def paint(self, verts, key):
        i = self.slot(key)
        for f in {f for v in verts for f in v.link_faces}:
            f.material_index = i

    def box(self, m, size, key):
        r = bmesh.ops.create_cube(self.bm, size=1.0, matrix=m @ Matrix.Diagonal((*size, 1.0)))
        self.paint(r['verts'], key)

    def rod(self, a, b, r, key, segs=6):
        d = b - a
        m = Matrix.Translation((a + b) / 2) @ d.to_track_quat('Z', 'Y').to_matrix().to_4x4()
        out = bmesh.ops.create_cone(self.bm, cap_ends=True, segments=segs, radius1=r, radius2=r, depth=d.length, matrix=m)
        self.paint(out['verts'], key)

    def knot(self, p, r, key):
        out = bmesh.ops.create_icosphere(self.bm, subdivisions=1, radius=r, matrix=Matrix.Translation(p))
        self.paint(out['verts'], key)


def along(a, b, z=0.0):
    """Frame at the middle of a-b: x along it, z up."""
    v = b - a
    return Matrix.Translation((a + b) / 2 + Vector((0, 0, z))) @ Matrix.Rotation(math.atan2(v.y, v.x), 4, 'Z')


def at_x(a, b, x):
    return a.lerp(b, (x - a.x) / (b.x - a.x))


def simplify(pts):
    """Drop points on a straight run: the keel is flat between its edges."""
    out = [pts[0]]
    for i in range(1, len(pts) - 1):
        u, v = (pts[i] - out[-1]), (pts[i + 1] - pts[i])
        if u.length > 1e-4 and v.length > 1e-4 and u.normalized().cross(v.normalized()).length > 0.02:
            out.append(pts[i])
    return out + [pts[-1]]


def glaze(objs, mats):
    hull, panes = objs['main'], objs['glass']
    bm = bmesh.new()
    bm.from_mesh(hull.data)
    skin = BVHTree.FromBMesh(bm)

    def to_keel(p):
        """The last hull surface on the sight line through deck point p, or p when the line clears the bow."""
        d = (p - EYE).normalized()
        at, last = EYE + (p - EYE) * 0.9, None
        for _ in range(24):
            hit = skin.ray_cast(at, d, 4)[0]
            if hit is None:
                break
            if hit.z < 0.14 and hit.x < KEEL_NOSE:
                last = hit
            at = hit + d * 0.002
        return last or p

    for side in (1, -1):
        planes = cut_planes(opening(side))
        for n in planes:
            fs = [f for f in bm.faces if in_nose(f, side)]
            geom = list({v for f in fs for v in f.verts}) + list({e for f in fs for e in f.edges}) + fs
            bmesh.ops.bisect_plane(bm, geom=geom, plane_co=EYE, plane_no=n, dist=1e-5)
        dead = [f for f in bm.faces if in_nose(f, side) and all(n.dot(f.calc_center_median() - EYE) > 1e-4 for n in planes)]
        bmesh.ops.delete(bm, geom=dead, context='FACES')

    parts = Parts(bm, hull, mats)
    gm = bmesh.new()
    gm.from_mesh(panes.data)
    glass = Parts(gm, panes, mats)
    for side in (1, -1):
        a, b, c, d = opening(side)
        edges = {}
        for name, p, q in (('aft', a, b), ('inner', a, d), ('outer', b, c)):
            deck = [p.lerp(q, i / STEPS) for i in range(STEPS + 1)]
            keel = [to_keel(v) for v in deck]
            edges[name] = keel
            # Lining, both ways round: the crew sees it from inside, the apron from outside.
            for i in range(STEPS):
                quad = [deck[i], deck[i + 1], keel[i + 1], keel[i]]
                if (keel[i] - deck[i]).length + (keel[i + 1] - deck[i + 1]).length < 1e-3:
                    continue
                parts.face(quad, 'dark')
                parts.face(reversed([v.copy() for v in quad]), 'dark')
            line = simplify(keel)
            for u, v in zip(line, line[1:]):
                parts.rod(u, v, 0.024, 'ochre')
            for u in line:
                parts.knot(u, 0.027, 'ochre')
        # Deck frame, flush, round the opening up to the windscreen.
        d1, c1 = at_x(a, d, NOSE), at_x(b, c, NOSE)
        for p, q, off in ((a, b, (-0.03, 0, 0)), (a, d1, (0, -side * 0.03, 0)), (b, c1, (0.008, side * 0.032, 0))):
            m = Matrix.Translation(off) @ along(p, q, 0.004)
            parts.box(m, ((q - p).length + 0.06, 0.06, 0.016), 'dark')
        # One rib under the pane, narrow side to the pilot.
        parts.box(along(a.lerp(b, 0.47), Vector((NOSE, side * 1.66, 0)), -0.065), (1.08, 0.03, 0.09), 'ochre')
        # The deck edge beam takes over from the sill.
        parts.box(Matrix.Translation((NOSE + 0.1, side * 1.5, 0.0)), (0.075, 1.84, 0.055), 'ochre')
        glass.face([a, b, c1, d1] if side > 0 else [d1, c1, b, a], 'glass_deck').normal_update()
        for i in range(STEPS):
            quad = [edges['inner'][i], edges['outer'][i], edges['outer'][i + 1], edges['inner'][i + 1]]
            if min((quad[k] - quad[k - 1]).length for k in range(4)) < 1e-4:
                continue
            glass.face(quad if side > 0 else quad[::-1], 'glass')
    # Blade posts: 25 cm deep for the load, their narrow side to the eye.
    # Only at the corners: nothing stands in the pilot's picture between them.
    for y, w in ((L.NOSE_HW, 0.085),):
        for side in (1, -1):
            yaw = math.atan2(side * y, NOSE + 0.12 - EYE.x)
            m = Matrix.Translation((NOSE + 0.13, side * y, 1.275)) @ Matrix.Rotation(yaw, 4, 'Z')
            parts.box(m, (0.25, w, 2.48), 'dark')
            parts.box(m @ Matrix.Translation((-0.129, 0, 0)), (0.012, w * 0.62, 2.36), 'dark')
            for z in (-1.13, 1.1):
                parts.box(m @ Matrix.Translation((-0.095, 0, z)), (0.1, w + 0.03, 0.075), 'dark')
    one_way(gm)
    for mesh, o in ((bm, hull), (gm, panes)):
        mesh.to_mesh(o.data)
        mesh.free()


def one_way(gm):
    """Glass is drawn from outside only. A lit pane greys out the view behind it and mirrors every cabin
    lamp, so each keeps just its outer face; the material culls the back and the crew looks through air."""
    gm.normal_update()
    dead = []
    for f in gm.faces:
        c = f.calc_center_median()
        inside = Vector((c.x - 1.0, 0.0, max(c.z, 1.2)))
        if min(e.calc_length() for e in f.edges) < 0.1 and f.calc_area() < 0.2:
            dead.append(f)          # the edges of a pane
        elif f.normal.dot(c - inside) < 0:
            dead.append(f)
    # A single sheet has no second face to fall back on: turn it instead.
    for f in [f for f in dead if f.calc_area() >= 0.2 or len({l for e in f.edges for l in e.link_faces}) == 1]:
        twin = any(o is not f and o not in dead and (o.calc_center_median() - f.calc_center_median()).length < 0.12 and abs(o.normal.dot(f.normal)) > 0.95 for o in gm.faces)
        if not twin and min(e.calc_length() for e in f.edges) >= 0.1:
            f.normal_flip()
            dead.remove(f)
    bmesh.ops.delete(gm, geom=dead, context='FACES')
    print(f'glass: {len(gm.faces)} outer faces kept, {len(dead)} dropped')


def clear_view(objs):
    """Share of the seated picture (75 deg vertical, 16:9, 6 deg down) that no opaque hull part covers."""
    verts, faces = [], []
    for k in ('main', 'roof'):
        me, n = objs[k].data, len(verts)
        verts += [v.co.copy() for v in me.vertices]
        faces += [[n + i for i in p.vertices] for p in me.polygons]
    tree = BVHTree.FromPolygons(verts, faces)
    turn = Matrix.Rotation(math.radians(6), 3, 'Y')
    t, free, w, h = math.tan(math.radians(37.5)), 0, 160, 90
    for i in range(w):
        for j in range(h):
            d = turn @ Vector((1, -(2 * i + 1 - w) / h * t, (2 * j + 1 - h) / h * t))
            free += tree.ray_cast(EYE, d, 5)[0] is None
    return free / (w * h)
