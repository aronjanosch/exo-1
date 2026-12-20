"""Original articulated goofy crew member for EXO-1 Living Ship (#362).

Source of truth for `content/walker/crew_member.glb`.
Units: metres, feet flat at z = 0, facing Blender -Y, +Z up.
(When glTF exports with export_yup=True, Blender -Y maps to glTF +Z; the Bevy
crew loader rotates the mounted scene by PI around +Y so it faces Bevy -Z,
matching `RemoteWalker` and `FIGURE_PARTS`.)

Run headless:
    mise x blender@5.3.1 -- blender -b --python-exit-code 1 -P art/walker/living_crew.py -- --out content/walker
"""

import argparse
import math
import os
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from mesh_checks import orient_mesh, require_mesh_orientation


# ---------------------------------------------------------------- dimensions
# Must stay in sync with `crates/exo_app/src/living_ship/crew.rs`!
PELVIS_Z = 0.82
TORSO_DZ = 0.10        # world 0.92
HEAD_DZ = 0.44         # world 1.36
SHOULDER_X = 0.26      # Blender -X = character right, +X = character left
SHOULDER_DZ = 0.36     # world 1.28
UPPER_ARM_LEN = 0.25   # elbow world 1.03
LOWER_ARM_LEN = 0.24   # wrist world 0.79
HIP_X = 0.125
HIP_DZ = -0.04         # world 0.78
UPPER_LEG_LEN = 0.34   # knee world 0.44
LOWER_LEG_LEN = 0.44   # sole rests at z = 0.00

EXT_FROM_HAND = Vector((0.0, -0.06, -0.06))
NOZZLE_FROM_EXT = Vector((0.0, -0.44, 0.04))


# ---------------------------------------------------------------- materials

def _srgb_to_linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def make_material(name, srgb, roughness=0.65, metallic=0.0):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is None:
        bsdf = mat.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = (*(_srgb_to_linear(c) for c in srgb), 1.0)
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = metallic
    return mat


def create_materials():
    # SuitSlot uses a readable engineer orange in standalone GLB previews and is
    # overridden per player slot in Bevy via FIGURE_COLOURS.
    return {
        "suit": make_material("SuitSlot", (0.95, 0.55, 0.15), roughness=0.68),
        "suit_dark": make_material("SuitDark", (0.24, 0.20, 0.16), roughness=0.72),
        "trim": make_material("SuitTrim", (0.92, 0.90, 0.84), roughness=0.58),
        "skin": make_material("Skin", (0.90, 0.71, 0.56), roughness=0.62),
        "eye": make_material("EyeWhite", (0.96, 0.96, 0.93), roughness=0.22),
        "pupil": make_material("Pupil", (0.03, 0.03, 0.04), roughness=0.20),
        "mouth": make_material("Mouth", (0.26, 0.07, 0.09), roughness=0.75),
        "hair": make_material("Hair", (0.24, 0.15, 0.09), roughness=0.80),
        "sole": make_material("BootSole", (0.14, 0.15, 0.17), roughness=0.85),
        "metal": make_material("Metal", (0.74, 0.76, 0.80), roughness=0.35, metallic=0.55),
        "ext_red": make_material("ExtinguisherRed", (0.86, 0.14, 0.10), roughness=0.36, metallic=0.10),
        "ext_dark": make_material("NozzleDark", (0.13, 0.14, 0.16), roughness=0.58),
        "ext_label": make_material("LabelYellow", (0.96, 0.82, 0.18), roughness=0.45),
    }


# ---------------------------------------------------------------- mesh helpers

def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_empty(name, location, parent=None):
    obj = bpy.data.objects.new(name, None)
    obj.empty_display_type = "PLAIN_AXES"
    obj.empty_display_size = 0.08
    obj.location = Vector(location)
    bpy.context.scene.collection.objects.link(obj)
    if parent is not None:
        obj.parent = parent
    return obj


def _finalize_part(bm, mat_index, smooth=True, sharp_angle_deg=55.0):
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    for f in bm.faces:
        f.material_index = mat_index
        f.smooth = smooth
    if sharp_angle_deg is not None:
        thresh = math.radians(sharp_angle_deg)
        for e in bm.edges:
            if len(e.link_faces) == 2 and e.calc_face_angle(0.0) > thresh:
                e.smooth = False


def add_ellipsoid(bm, mat_idx, loc, scale, rot_deg=(0, 0, 0), segs=10, rings=6, smooth=True):
    tmp = bmesh.new()
    bmesh.ops.create_uvsphere(tmp, u_segments=segs, v_segments=rings, radius=1.0)
    xf = (
        Matrix.Translation(Vector(loc))
        @ Euler(tuple(math.radians(a) for a in rot_deg), "XYZ").to_matrix().to_4x4()
        @ Matrix.Diagonal((scale[0], scale[1], scale[2], 1.0))
    )
    bmesh.ops.transform(tmp, matrix=xf, verts=tmp.verts)
    _finalize_part(tmp, mat_idx, smooth=smooth, sharp_angle_deg=60.0)
    _merge_bmesh(bm, tmp)
    tmp.free()


def add_box(bm, mat_idx, loc, size, rot_deg=(0, 0, 0), bevel=0.012, segs=1, smooth=False):
    tmp = bmesh.new()
    bmesh.ops.create_cube(tmp, size=1.0)
    bmesh.ops.scale(tmp, vec=Vector(size), verts=tmp.verts)
    if bevel > 0.0:
        bmesh.ops.bevel(
            tmp,
            geom=list(tmp.edges),
            offset=bevel,
            segments=segs,
            profile=0.5,
            affect="EDGES",
            clamp_overlap=True,
        )
    xf = (
        Matrix.Translation(Vector(loc))
        @ Euler(tuple(math.radians(a) for a in rot_deg), "XYZ").to_matrix().to_4x4()
    )
    bmesh.ops.transform(tmp, matrix=xf, verts=tmp.verts)
    _finalize_part(tmp, mat_idx, smooth=smooth, sharp_angle_deg=50.0)
    _merge_bmesh(bm, tmp)
    tmp.free()


def add_cone(bm, mat_idx, loc, r1, r2, depth, segs=12, rot_deg=(0, 0, 0), smooth=True):
    tmp = bmesh.new()
    bmesh.ops.create_cone(
        tmp,
        cap_ends=True,
        cap_tris=False,
        segments=segs,
        radius1=r1,
        radius2=r2,
        depth=depth,
    )
    xf = (
        Matrix.Translation(Vector(loc))
        @ Euler(tuple(math.radians(a) for a in rot_deg), "XYZ").to_matrix().to_4x4()
    )
    bmesh.ops.transform(tmp, matrix=xf, verts=tmp.verts)
    _finalize_part(tmp, mat_idx, smooth=smooth, sharp_angle_deg=52.0)
    _merge_bmesh(bm, tmp)
    tmp.free()


def add_cylinder_between(bm, mat_idx, p0, p1, r0, r1=None, segs=10, smooth=True):
    if r1 is None:
        r1 = r0
    v0 = Vector(p0)
    v1 = Vector(p1)
    delta = v1 - v0
    length = delta.length
    if length < 1e-5:
        return
    mid = (v0 + v1) * 0.5
    quat = Vector((0, 0, 1)).rotation_difference(delta.normalized())
    tmp = bmesh.new()
    bmesh.ops.create_cone(
        tmp,
        cap_ends=True,
        cap_tris=False,
        segments=segs,
        radius1=r0,
        radius2=r1,
        depth=length,
    )
    xf = Matrix.Translation(mid) @ quat.to_matrix().to_4x4()
    bmesh.ops.transform(tmp, matrix=xf, verts=tmp.verts)
    _finalize_part(tmp, mat_idx, smooth=smooth, sharp_angle_deg=52.0)
    _merge_bmesh(bm, tmp)
    tmp.free()


def _merge_bmesh(dst, src):
    vert_map = {}
    for v in src.verts:
        vert_map[v] = dst.verts.new(v.co)
    for f in src.faces:
        nf = dst.faces.new([vert_map[v] for v in f.verts])
        nf.material_index = f.material_index
        nf.smooth = f.smooth


def build_mesh_object(name, parent, mats, mat_names, builder):
    bm = bmesh.new()
    mat_idx = {mn: i for i, mn in enumerate(mat_names)}
    builder(bm, mat_idx)
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))

    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()

    for mn in mat_names:
        mesh.materials.append(mats[mn])

    # Repair per-island winding if needed, then verify strictly with zero problems.
    orient_mesh(mesh)
    require_mesh_orientation(mesh)

    obj = bpy.data.objects.new(name, mesh)
    obj.parent = parent
    bpy.context.scene.collection.objects.link(obj)
    return obj


# ---------------------------------------------------------------- body builders

def build_pelvis(bm, m):
    # Chunky hip block of the jumpsuit
    add_box(bm, m["suit"], (0, 0, 0.01), (0.37, 0.24, 0.20), bevel=0.045, segs=1, smooth=True)
    # Utility belt wrapping the waist
    add_box(bm, m["suit_dark"], (0, 0, 0.085), (0.395, 0.265, 0.068), bevel=0.0, smooth=False)
    # Chunky metal belt buckle on front (-Y)
    add_box(bm, m["metal"], (0, -0.14, 0.085), (0.095, 0.025, 0.062), bevel=0.0, smooth=False)
    # Side hip pouch (character left +X) and clip pouch (character right -X)
    add_box(bm, m["suit_dark"], (0.215, 0.01, 0.055), (0.065, 0.11, 0.095), bevel=0.0, smooth=False)
    add_box(bm, m["trim"], (-0.21, -0.02, 0.06), (0.048, 0.075, 0.075), bevel=0.0, smooth=False)


def build_torso(bm, m):
    # Slightly goofy pear-barrel space-engineer torso
    add_box(bm, m["suit"], (0, 0, 0.21), (0.44, 0.27, 0.42), bevel=0.065, segs=1, smooth=True)
    # High-contrast chest panel & readable safety stripes
    add_box(bm, m["suit_dark"], (0, -0.125, 0.26), (0.32, 0.045, 0.22), bevel=0.0, smooth=False)
    # Horizontal reflective chest stripe (front & back)
    add_box(bm, m["trim"], (0, -0.146, 0.22), (0.33, 0.016, 0.042), bevel=0.0, smooth=False)
    add_box(bm, m["trim"], (0, 0.136, 0.27), (0.30, 0.016, 0.042), bevel=0.0, smooth=False)
    # Shoulder harness straps
    for sx in (-0.13, 0.13):
        add_box(bm, m["suit_dark"], (sx, 0.0, 0.39), (0.055, 0.25, 0.055), bevel=0.0, smooth=False)
    # Chunky collar ring around neck base
    add_cone(bm, m["trim"], (0, 0, 0.415), 0.135, 0.122, 0.06, segs=10, smooth=True)
    # Compact engineer backpack (readability silhouette from behind and side!)
    add_box(bm, m["suit_dark"], (0, 0.185, 0.25), (0.30, 0.13, 0.28), bevel=0.02, segs=1, smooth=False)
    add_cone(bm, m["metal"], (-0.08, 0.20, 0.24), 0.052, 0.052, 0.26, segs=8, smooth=True)
    add_cone(bm, m["metal"], (0.08, 0.20, 0.24), 0.052, 0.052, 0.26, segs=8, smooth=True)
    # Playful bent stubby radio antenna on pack right (-X)
    add_cylinder_between(bm, m["ext_dark"], (-0.11, 0.19, 0.39), (-0.13, 0.21, 0.56), 0.012, 0.009, segs=6)
    add_ellipsoid(bm, m["suit"], (-0.13, 0.21, 0.57), (0.028, 0.028, 0.028), segs=6, rings=4)


def build_head(bm, m):
    # Neck cylinder tucked cleanly into collar
    add_cone(bm, m["skin"], (0, 0, 0.03), 0.068, 0.062, 0.09, segs=8, smooth=True)
    # Goofy slightly oversized head with a fuller lower jaw
    add_ellipsoid(bm, m["skin"], (0, -0.01, 0.20), (0.172, 0.168, 0.182), segs=10, rings=6)
    add_ellipsoid(bm, m["skin"], (0, -0.05, 0.115), (0.128, 0.118, 0.075), segs=8, rings=4)
    # Rounded cartoon nose
    add_ellipsoid(bm, m["skin"], (0, -0.182, 0.185), (0.036, 0.044, 0.034), segs=6, rings=4)
    # Ears
    for s in (-1.0, 1.0):
        add_ellipsoid(bm, m["skin"], (s * 0.172, 0.01, 0.195), (0.028, 0.040, 0.052), segs=6, rings=4)

    # Wide asymmetric expressive eyes with heavy lids and small dark pupils
    # Right eye (-X): slightly wider, curious
    # Left eye (+X): slightly heavier lid, goofy focus
    eye_specs = [
        (-0.064, 0.232, 0.050, (0.10, 0.06), 12.0),
        (0.066, 0.238, 0.047, (-0.18, -0.08), 28.0),
    ]
    for ex, ez, er, (lx, lz), lid_tilt in eye_specs:
        ec = Vector((ex, -0.145, ez))
        add_ellipsoid(bm, m["eye"], ec, (er, er * 0.78, er), segs=8, rings=5)
        pc = ec + Vector((lx * er, -er * 0.74, lz * er))
        add_ellipsoid(bm, m["pupil"], pc, (er * 0.30, er * 0.18, er * 0.30), segs=6, rings=4)
        # Closed solid upper lid wedge so every mesh island has positive volume
        add_ellipsoid(
            bm,
            m["skin"],
            ec + Vector((0, -0.004, er * 0.62)),
            (er * 1.08, er * 0.85, er * 0.44),
            rot_deg=(lid_tilt, 0, 0),
            segs=8,
            rings=4,
        )

    # Expressive thick brows (asymmetric, clear of the cap visor!)
    add_box(bm, m["hair"], (-0.068, -0.172, 0.288), (0.084, 0.024, 0.022), rot_deg=(0, -10, 0), bevel=0.0)
    add_box(bm, m["hair"], (0.068, -0.170, 0.283), (0.082, 0.024, 0.022), rot_deg=(0, 14, 0), bevel=0.0)

    # Lopsided goofy grin pulled slightly forward so the jaw never clips it
    add_box(bm, m["mouth"], (0.012, -0.170, 0.120), (0.095, 0.022, 0.026), rot_deg=(0, 7, 0), bevel=0.0)

    # Chunky space-engineer hair tuft & soft utility cap with headlamp brim
    add_ellipsoid(bm, m["hair"], (0, 0.020, 0.292), (0.172, 0.165, 0.120), segs=10, rings=5)
    add_ellipsoid(bm, m["suit"], (0, 0.014, 0.340), (0.178, 0.172, 0.095), segs=10, rings=5)
    # Forward cap visor brim (raised slightly so both brows stay expressive!)
    add_box(bm, m["suit_dark"], (0, -0.142, 0.326), (0.21, 0.105, 0.026), rot_deg=(-14, 0, 0), bevel=0.0)
    # Small cream cap badge / headlamp lens on front
    add_box(bm, m["trim"], (0, -0.158, 0.358), (0.065, 0.026, 0.036), bevel=0.0)
    # Comms headset boom on left ear (+X)
    add_cylinder_between(bm, m["ext_dark"], (0.185, 0.0, 0.195), (0.095, -0.165, 0.125), 0.009, 0.007, segs=5)
    add_ellipsoid(bm, m["ext_dark"], (0.088, -0.172, 0.122), (0.016, 0.016, 0.014), segs=6, rings=3)


def build_arm_upper(bm, m):
    # Rounded shoulder pad
    add_ellipsoid(bm, m["suit_dark"], (0, 0, 0.0), (0.088, 0.088, 0.082), segs=8, rings=5)
    # Upper sleeve down to elbow
    add_cylinder_between(bm, m["suit"], (0, 0, -0.02), (0, 0, -UPPER_ARM_LEN + 0.02), 0.072, 0.062, segs=8)
    # Elbow cap
    add_ellipsoid(bm, m["suit_dark"], (0, 0, -UPPER_ARM_LEN), (0.062, 0.062, 0.056), segs=8, rings=4)


def build_arm_lower(bm, m):
    # Forearm sleeve
    add_cylinder_between(bm, m["suit"], (0, 0, -0.01), (0, 0, -LOWER_ARM_LEN + 0.05), 0.060, 0.054, segs=8)
    # High-contrast cuff band at wrist
    add_cone(bm, m["trim"], (0, 0, -LOWER_ARM_LEN + 0.032), 0.062, 0.062, 0.048, segs=8, smooth=True)


def build_hand(side_sign):
    # side_sign = -1 for right hand (-X), +1 for left hand (+X)
    def _build(bm, m):
        # Chunky functional work glove palm
        add_box(bm, m["suit_dark"], (0, -0.006, -0.040), (0.068, 0.086, 0.082), bevel=0.016, segs=1, smooth=True)
        # Curled gripping finger block
        add_box(bm, m["suit_dark"], (0, -0.028, -0.095), (0.064, 0.060, 0.048), rot_deg=(28, 0, 0), bevel=0.0, smooth=False)
        # Opposing thumb facing inward toward the body/grip
        inward = -side_sign
        add_cylinder_between(
            bm,
            m["suit_dark"],
            (inward * 0.028, -0.034, -0.036),
            (inward * 0.042, -0.072, -0.066),
            0.018,
            0.015,
            segs=6,
        )
    return _build


def build_leg_upper(bm, m):
    add_ellipsoid(bm, m["suit"], (0, 0, 0.0), (0.095, 0.095, 0.085), segs=8, rings=4)
    add_cylinder_between(bm, m["suit"], (0, 0, -0.02), (0, 0, -UPPER_LEG_LEN + 0.02), 0.088, 0.078, segs=8)
    # Chunky knee pad on front (-Y)
    add_box(bm, m["suit_dark"], (0, -0.070, -UPPER_LEG_LEN + 0.01), (0.11, 0.048, 0.095), bevel=0.0, smooth=False)


def build_leg_lower(bm, m):
    # Shin from knee (0) down to ankle (-0.33)
    add_cylinder_between(bm, m["suit"], (0, 0, 0.0), (0, 0, -0.32), 0.076, 0.068, segs=8)
    # Boot cuff band
    add_cone(bm, m["suit_dark"], (0, 0, -0.31), 0.084, 0.076, 0.085, segs=8, smooth=True)
    # Sturdy engineer boot upper (sole top at -0.405)
    add_box(bm, m["suit_dark"], (0, -0.055, -0.375), (0.140, 0.235, 0.068), bevel=0.018, segs=1, smooth=True)
    # Flat rubber sole bottom at EXACTLY -LOWER_LEG_LEN (-0.44 => world z = 0.00!)
    sole_h = 0.036
    sole_cz = -LOWER_LEG_LEN + sole_h * 0.5
    add_box(bm, m["sole"], (0, -0.058, sole_cz), (0.150, 0.252, sole_h), bevel=0.0, smooth=False)


def build_extinguisher(bm, m):
    # Local origin (0, 0, 0) is right inside the right hand palm!
    # Extinguisher barrel runs along Blender -Y (toward Nozzle at NOZZLE_FROM_EXT).
    # Red pressurized tank sitting just under/in front of the rear handle.
    add_cylinder_between(bm, m["ext_red"], (0, 0.03, -0.14), (0, -0.16, -0.04), 0.082, 0.082, segs=10)
    # Rounded tank ends
    add_ellipsoid(bm, m["ext_red"], (0, 0.03, -0.14), (0.082, 0.052, 0.082), segs=10, rings=4)
    add_ellipsoid(bm, m["ext_red"], (0, -0.16, -0.04), (0.082, 0.052, 0.082), segs=10, rings=4)
    # Bright yellow hazard/label band around tank middle
    add_cylinder_between(bm, m["ext_label"], (0, -0.035, -0.106), (0, -0.10, -0.072), 0.086, 0.086, segs=10)
    # Metal valve head & rear grip handle sitting at local (0, 0, 0)
    add_cone(bm, m["metal"], (0, -0.16, 0.045), 0.036, 0.030, 0.065, segs=8, smooth=True)
    add_box(bm, m["ext_dark"], (0, -0.055, 0.006), (0.036, 0.140, 0.028), rot_deg=(-16, 0, 0), bevel=0.0)
    # Trigger squeeze lever tucked cleanly below glove cuff
    add_box(bm, m["metal"], (0, -0.070, 0.040), (0.026, 0.115, 0.016), rot_deg=(8, 0, 0), bevel=0.0)
    # Pressure gauge stub
    add_cone(bm, m["metal"], (-0.036, -0.16, 0.052), 0.020, 0.020, 0.018, segs=6, rot_deg=(0, 90, 0))
    # Hose / barrel running forward to front grip & flared spray horn
    add_cylinder_between(bm, m["ext_dark"], (0, -0.18, 0.04), (0, -0.34, 0.04), 0.022, 0.022, segs=6)
    # Flared nozzle horn ending at NOZZLE_FROM_EXT = (0, -0.44, 0.04)
    add_cylinder_between(bm, m["ext_dark"], (0, -0.34, 0.04), (0, -0.44, 0.04), 0.024, 0.054, segs=8)


# ---------------------------------------------------------------- assembly

def build_crew_rig():
    mats = create_materials()

    root = make_empty("CrewRoot", (0, 0, 0))
    pelvis = make_empty("Pelvis", (0, 0, PELVIS_Z), root)
    torso = make_empty("Torso", (0, 0, TORSO_DZ), pelvis)
    head = make_empty("Head", (0, 0, HEAD_DZ), torso)

    # Blender facing -Y => -X is character right, +X is character left.
    arm_upper_r = make_empty("ArmUpperR", (-SHOULDER_X, 0, SHOULDER_DZ), torso)
    arm_lower_r = make_empty("ArmLowerR", (0, 0, -UPPER_ARM_LEN), arm_upper_r)
    hand_r = make_empty("HandR", (0, 0, -LOWER_ARM_LEN), arm_lower_r)

    ext_prop = make_empty("ExtinguisherProp", EXT_FROM_HAND, hand_r)
    make_empty("ExtinguisherNozzle", NOZZLE_FROM_EXT, ext_prop)

    arm_upper_l = make_empty("ArmUpperL", (SHOULDER_X, 0, SHOULDER_DZ), torso)
    arm_lower_l = make_empty("ArmLowerL", (0, 0, -UPPER_ARM_LEN), arm_upper_l)
    hand_l = make_empty("HandL", (0, 0, -LOWER_ARM_LEN), arm_lower_l)

    leg_upper_r = make_empty("LegUpperR", (-HIP_X, 0, HIP_DZ), pelvis)
    leg_lower_r = make_empty("LegLowerR", (0, 0, -UPPER_LEG_LEN), leg_upper_r)

    leg_upper_l = make_empty("LegUpperL", (HIP_X, 0, HIP_DZ), pelvis)
    leg_lower_l = make_empty("LegLowerL", (0, 0, -UPPER_LEG_LEN), leg_upper_l)

    meshes = [
        build_mesh_object("PelvisMesh", pelvis, mats, ["suit", "suit_dark", "trim", "metal"], build_pelvis),
        build_mesh_object("TorsoMesh", torso, mats, ["suit", "suit_dark", "trim", "metal", "ext_dark"], build_torso),
        build_mesh_object("HeadMesh", head, mats, ["skin", "eye", "pupil", "mouth", "hair", "suit", "suit_dark", "trim", "ext_dark"], build_head),
        build_mesh_object("ArmUpperRMesh", arm_upper_r, mats, ["suit", "suit_dark"], build_arm_upper),
        build_mesh_object("ArmLowerRMesh", arm_lower_r, mats, ["suit", "trim"], build_arm_lower),
        build_mesh_object("HandRMesh", hand_r, mats, ["suit_dark"], build_hand(-1.0)),
        build_mesh_object("ArmUpperLMesh", arm_upper_l, mats, ["suit", "suit_dark"], build_arm_upper),
        build_mesh_object("ArmLowerLMesh", arm_lower_l, mats, ["suit", "trim"], build_arm_lower),
        build_mesh_object("HandLMesh", hand_l, mats, ["suit_dark"], build_hand(1.0)),
        build_mesh_object("LegUpperRMesh", leg_upper_r, mats, ["suit", "suit_dark"], build_leg_upper),
        build_mesh_object("LegLowerRMesh", leg_lower_r, mats, ["suit", "suit_dark", "sole"], build_leg_lower),
        build_mesh_object("LegUpperLMesh", leg_upper_l, mats, ["suit", "suit_dark"], build_leg_upper),
        build_mesh_object("LegLowerLMesh", leg_lower_l, mats, ["suit", "suit_dark", "sole"], build_leg_lower),
        build_mesh_object("ExtinguisherPropMesh", ext_prop, mats, ["ext_red", "ext_dark", "ext_label", "metal"], build_extinguisher),
    ]

    return root, meshes


def report_stats(meshes):
    bpy.context.view_layer.update()
    total_tris = 0
    ext_tris = 0
    min_z, max_z = 1e9, -1e9
    max_r = 0.0
    for obj in meshes:
        mesh = obj.data
        mesh.calc_loop_triangles()
        tris = len(mesh.loop_triangles)
        total_tris += tris
        if obj.name == "ExtinguisherPropMesh":
            ext_tris = tris
        mw = obj.matrix_world
        for v in mesh.vertices:
            wp = mw @ v.co
            min_z = min(min_z, wp.z)
            max_z = max(max_z, wp.z)
            max_r = max(max_r, math.hypot(wp.x, wp.y))
        print(f"  mesh {obj.name:24s}: {tris:4d} tris, {len(mesh.vertices):4d} verts")

    print(f"crew_member totals: {total_tris} tris (body {total_tris - ext_tris}, extinguisher {ext_tris}), "
          f"{len(meshes)} meshes, {len(bpy.data.materials)} materials, "
          f"z=[{min_z:.3f}, {max_z:.3f}] m, max_r={max_r:.3f} m")
    if abs(min_z) > 0.01:
        print(f"PROBLEM crew_member: feet do not rest at z=0 (min_z={min_z:.4f})")
        sys.exit(1)
    if total_tris > 3200:
        print(f"PROBLEM crew_member: triangle count {total_tris} exceeds 3200 budget")
        sys.exit(1)


def render_reviews(out_dir):
    os.makedirs(out_dir, exist_ok=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 24
    scene.cycles.use_denoising = False
    scene.render.resolution_x = 640
    scene.render.resolution_y = 640
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"

    world = bpy.data.worlds.new("ReviewWorld")
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.16, 0.19, 0.24, 1.0)
    bg.inputs["Strength"].default_value = 1.0
    scene.world = world

    # Soft studio lighting
    for name, loc, energy, rot_deg in [
        ("Key", (-2.6, -3.2, 3.0), 320.0, (52, 0, -38)),
        ("Fill", (2.8, -2.0, 2.0), 140.0, (68, 0, 50)),
        ("Rim", (0.5, 3.2, 2.6), 220.0, (60, 0, 170)),
    ]:
        ldata = bpy.data.lights.new(name, type="AREA")
        ldata.energy = energy
        ldata.size = 2.0
        lobj = bpy.data.objects.new(name, ldata)
        lobj.location = loc
        lobj.rotation_euler = tuple(math.radians(a) for a in rot_deg)
        scene.collection.objects.link(lobj)

    target = Vector((0.0, -0.05, 0.96))
    views = [
        ("front", (0.0, -3.2, 1.08)),
        ("three_quarter", (-2.3, -2.5, 1.32)),
        ("side", (-3.2, -0.1, 1.02)),
        ("back", (0.0, 3.2, 1.15)),
        ("face", (-0.35, -1.25, 1.56)),
    ]
    cdata = bpy.data.cameras.new("ReviewCam")
    cdata.lens = 50.0
    cam = bpy.data.objects.new("ReviewCam", cdata)
    scene.collection.objects.link(cam)
    scene.camera = cam

    for label, loc in views:
        cam.location = Vector(loc)
        cam_target = Vector((0.0, -0.08, 1.56)) if label == "face" else target
        cam.rotation_euler = (cam_target - cam.location).to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = str(Path(out_dir) / f"crew_{label}.png")
        bpy.ops.render.render(write_still=True)


def export_glb(out_dir):
    os.makedirs(out_dir, exist_ok=True)
    out_path = str(Path(out_dir) / "crew_member.glb")
    bpy.ops.export_scene.gltf(
        filepath=out_path,
        export_format="GLB",
        use_selection=False,
        export_apply=True,
        export_yup=True,
        export_normals=True,
        export_materials="EXPORT",
        export_extras=True,
    )
    size_kb = os.path.getsize(out_path) / 1024.0
    print(f"exported {out_path} ({size_kb:.1f} KiB)")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="content/walker")
    ap.add_argument("--renders", help="optional review render directory (outside repo)")
    args = ap.parse_args(argv)

    clear_scene()
    _root, meshes = build_crew_rig()
    report_stats(meshes)
    export_glb(args.out)
    if args.renders:
        render_reviews(args.renders)


if __name__ == "__main__":
    main()
