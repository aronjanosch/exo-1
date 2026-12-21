"""Helpers for the home-run models (Ridge Relay, cargo cases): palette, struts, text, a part whose
object origin is a hinge, and the CPU review scene. Builds on `art/city/kit.py` (Part, checks, export).

Frame: Blender +X east, +Y north, +Z up, which is exactly the town frame (glTF x east, y up, z south):
a model's front faces -Y (south) at turn 0, and `turn_deg` turns it counter-clockwise seen from above.
"""

import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "city"))
import kit  # noqa: E402
from kit import Part, colour  # noqa: E402

kit.TRI_GUIDE["site"] = 12_000      # a whole outpost, not a building
kit.TRI_GUIDE["case"] = 3_000       # a carried case with lettering

# Shared with the freight operator's look (issue #349): warm work light, pale panels, oxidized teal.
WARM = colour("#ffb35c")
PALE = colour("#d9d4c7")
TEAL = colour("#3f7f78")
DARK = colour("#2f3338")
METAL = colour("#9aa3a8")
ROCK = colour("#a39583")
ROCK_DARK = colour("#8a7d6d")
ORANGE = colour("#e0742f")
WHITE = colour("#f2eee4")
RED = colour("#c8452f")
GLASS = colour("#6fb6c4")


def strut(part, a, b, r, rgb, r2=None, segments=6, mat="paint"):
    """A round bar from point a to point b (radius r at a, r2 at b): masts, guys, braces."""
    a, b = Vector(a), Vector(b)
    d = b - a
    length = d.length
    rot = Vector((0, 0, 1)).rotation_difference(d.normalized()).to_matrix().to_4x4()
    m = Matrix.Translation(a) @ rot @ Matrix.Translation((0, 0, length / 2))
    res = bmesh.ops.create_cone(part.bm, cap_ends=True, segments=segments, radius1=r,
                                radius2=r if r2 is None else r2, depth=length, matrix=m)
    part._paint({f for v in res["verts"] for f in v.link_faces}, rgb, mat)


def rotbox(part, centre, half, turn_deg, rgb, mat="paint"):
    """A box turned about up: rocks and anything whose collider is a turned box."""
    t = math.radians(turn_deg)
    with part.placed(Matrix.Translation(Vector(centre)) @ Matrix.Rotation(t, 4, "Z")):
        part.box((-half[0], -half[1], -half[2]), (half[0], half[1], half[2]), rgb, mat)


def text(part, s, centre, right, up, height, rgb, depth=0.01, embed=0.003, mat="paint"):
    """Extruded letters lying on a surface. `centre` is the point on the surface, `right` and `up`
    the directions the text reads along (unit vectors, right x up points out of the surface)."""
    right, up = Vector(right).normalized(), Vector(up).normalized()
    out = right.cross(up)
    curve = bpy.data.curves.new("txt", "FONT")
    curve.body = s
    curve.size = height / 0.72          # cap height of the built-in font is ~0.72 of its size
    curve.align_x, curve.align_y = "CENTER", "CENTER"
    curve.extrude = (depth + embed) / 2
    curve.resolution_u = 1
    obj = bpy.data.objects.new("txt", curve)
    bpy.context.scene.collection.objects.link(obj)
    dg = bpy.context.evaluated_depsgraph_get()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(dg))
    bpy.context.scene.collection.objects.unlink(obj)
    bpy.data.objects.remove(obj)
    bpy.data.curves.remove(curve)
    basis = Matrix(((right.x, up.x, out.x), (right.y, up.y, out.y), (right.z, up.z, out.z))).to_4x4()
    # The extrusion is centred on z = 0: shift so its back is `embed` below the surface.
    m = Matrix.Translation(Vector(centre) + out * ((depth - embed) / 2)) @ basis
    new = {}
    for v in mesh.vertices:
        new[v.index] = part.bm.verts.new(m @ v.co)
    faces = []
    for p in mesh.polygons:
        try:
            faces.append(part.bm.faces.new([new[i] for i in p.vertices]))
        except ValueError:
            pass
    part._paint(faces, rgb, mat)
    bpy.data.meshes.remove(mesh)


class PivotPart(Part):
    """A child part built in its own frame whose object origin is `pivot` (in the parent's frame):
    the node the game rotates. Geometry is given relative to the pivot."""

    def __init__(self, name, kind, pivot, **extras):
        super().__init__(name, kind)
        self.pivot = Vector(pivot)
        self.extras = {"kind": kind, **extras}

    def build(self, collection):
        obj = super().build(collection)
        obj.location = self.pivot
        return obj


# ---------------------------------------------------------------- review scene

def cpu_render(samples=32, size=(960, 540)):
    s = bpy.context.scene
    s.render.engine = "CYCLES"
    s.cycles.device = "CPU"
    s.cycles.samples = samples
    s.cycles.use_denoising = True
    s.render.resolution_x, s.render.resolution_y = size
    s.render.resolution_percentage = 100
    s.view_settings.view_transform = "AgX"


def sky(top, sun_dir_deg, sun_energy, sun_rgb=(1, 1, 1), ground_rgb=(0.3, 0.27, 0.24)):
    """World colour, one sun (elevation, azimuth in degrees), a big flat ground."""
    w = bpy.data.worlds.new("Sky")
    w.use_nodes = True
    w.node_tree.nodes["Background"].inputs["Color"].default_value = (*top, 1)
    bpy.context.scene.world = w
    sun = bpy.data.objects.new("Sun", bpy.data.lights.new("Sun", "SUN"))
    sun.rotation_euler = (math.radians(90 - sun_dir_deg[0]), 0, math.radians(sun_dir_deg[1]))
    sun.data.energy = sun_energy
    sun.data.color = sun_rgb
    bpy.context.scene.collection.objects.link(sun)
    bpy.ops.mesh.primitive_plane_add(size=3000, location=(0, 0, -0.004))
    g = bpy.context.active_object
    gm = bpy.data.materials.new("Ground")
    gm.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (*ground_rgb, 1)
    gm.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 1.0
    g.data.materials.append(gm)


def point_light(at, rgb, energy, radius=0.2):
    l = bpy.data.objects.new("lamp", bpy.data.lights.new("lamp", "POINT"))
    l.location = at
    l.data.color = rgb
    l.data.energy = energy
    l.data.shadow_soft_size = radius
    bpy.context.scene.collection.objects.link(l)


def shoot(path, location, target, lens=35):
    scene = bpy.context.scene
    cam = bpy.data.objects.new("Cam", bpy.data.cameras.new("Cam"))
    scene.collection.objects.link(cam)
    cam.location = location
    cam.rotation_euler = (Vector(target) - Vector(location)).to_track_quat("-Z", "Y").to_euler()
    cam.data.lens = lens
    cam.data.clip_end = 3000
    scene.camera = cam
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(cam)


# A carried case is centred on its origin (the physics box is centred too), so "below the ground" does not
# apply; instead its outer size must be exactly the 0.5 m cuboid.
_check = kit.check


def _check_with_cases(obj, part, footprint):
    r = _check(obj, part, footprint)
    if part.kind == "case":
        r["problems"] = [x for x in r["problems"] if not x.startswith("geometry below the ground")]
        b = r["bounds"]
        if any(abs(abs(c) - 0.25) > 0.0006 for c in b):
            r["problems"].append(f"outer size is not exactly 0.5 m: bounds {b}")
    return r


kit.check = _check_with_cases
