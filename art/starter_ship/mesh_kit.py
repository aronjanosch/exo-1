"""Mesh helpers and paint colours shared by the starter ship's machines and items (mx03.py, controls.py,
wrench.py, extinguisher.py, mug.py, coffee_machine.py), on top of art/ship/reactor.py's `Mesh`.
Frame: metres, Blender Z up, front -Y (glTF +Z). Angles run from the front toward starboard, as
hull_layout.polar.
"""
import importlib.util
import math
from pathlib import Path

from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[2]

# Loaded by path: other scripts of this name exist.
_spec = importlib.util.spec_from_file_location('ship_reactor', ROOT / 'art/ship/reactor.py')
R = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(R)
Mesh, frame, material, fresh_collection = R.Mesh, R.frame, R.material, R.fresh_collection

# name: (hex colour, roughness, metallic, emission strength, alpha)
R.MATERIALS.update({
    'starter_reactor_cream': ('ded6bc', 0.6, 0.1, 0.0, 1.0),
    'starter_reactor_dark': ('3d434b', 0.65, 0.35, 0.0, 1.0),
    'starter_reactor_steel': ('9aa3a8', 0.4, 0.6, 0.0, 1.0),
    'starter_reactor_teal': ('4f9890', 0.6, 0.15, 0.0, 1.0),
    'starter_reactor_yellow': ('eebd22', 0.55, 0.1, 0.0, 1.0),
    'starter_reactor_red': ('c0362c', 0.5, 0.05, 0.0, 1.0),
})
CREAM, DARK, STEEL, TEAL, YELLOW, RED = ('starter_reactor_' + n for n in ('cream', 'dark', 'steel', 'teal', 'yellow', 'red'))


def pol(r, deg, z=0.0):
    a = math.radians(deg)
    return Vector((r * math.sin(a), -r * math.cos(a), z))


def solid(mesh, mat, verts, faces, m=None):
    vs = [mesh.bm.verts.new(v) for v in verts]
    for f in faces:
        mesh.bm.faces.new([vs[i] for i in f])
    return mesh._place(vs, mat, m or Matrix.Identity(4))


def sweep(mesh, mat, pts, ring, m=None, side=None):
    """A closed tube along the polyline `pts`; `ring` holds (u, v) section offsets, u sideways."""
    pts = [Vector(p) for p in pts]
    loops = []
    side = None if side is None else Vector(side)
    for i, p in enumerate(pts):
        d0 = (p - pts[i - 1]).normalized() if i else (pts[1] - p).normalized()
        d1 = (pts[i + 1] - p).normalized() if i + 1 < len(pts) else d0
        t = (d0 + d1).normalized()
        if side is None:
            side = t.orthogonal().normalized()
        side = (side - t * side.dot(t)).normalized()
        up = t.cross(side)
        k = 1.0 / max(0.5, t.dot(d0))      # mitre: keeps the section's width round a bend
        loops.append([p + (side * u + up * v) * k for u, v in ring])
    n = len(ring)
    verts = [v for loop in loops for v in loop]
    faces = [(i * n + j, i * n + (j + 1) % n, (i + 1) * n + (j + 1) % n, (i + 1) * n + j)
             for i in range(len(pts) - 1) for j in range(n)]
    faces += [tuple(reversed(range(n))), tuple(range(len(verts) - n, len(verts)))]
    return solid(mesh, mat, verts, faces, m)


def tube(mesh, mat, pts, r, n=8, m=None):
    return sweep(mesh, mat, pts, [(r * math.cos(2 * math.pi * i / n), r * math.sin(2 * math.pi * i / n)) for i in range(n)], m)


def bolt(mesh, mat, at, normal, r=0.04, h=0.035):
    """A hex bolt head standing on a surface."""
    m = Matrix.Translation(at) @ Vector(normal).normalized().to_track_quat('Z', 'Y').to_matrix().to_4x4()
    mesh.cyl(mat, r, h, (0, 0, h / 2 - 0.008), seg=6, m=m)
