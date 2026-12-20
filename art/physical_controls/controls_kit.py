"""Physical controls kit (#360): pump_panel.glb and preview_kit.glb.

Blender units are metres; up is +Z (exported glTF +Y up).
Front of each unit faces -Y in Blender (exported glTF +Z).

Run headless:
    blender -b --python-exit-code 1 -P art/physical_controls/controls_kit.py -- --out content/physical_controls
"""

import argparse
import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from mesh_checks import orientation_problems  # noqa: E402

TRI_BUDGETS = {
    "pump_panel": 4000,
    "preview_kit": 4500,
}

# Crisp 5x7 uppercase industrial bitmap font for self-contained label textures.
FONT_5X7 = {
    " ": ["00000", "00000", "00000", "00000", "00000", "00000", "00000"],
    "/": ["00001", "00010", "00010", "00100", "01000", "01000", "10000"],
    "-": ["00000", "00000", "00000", "11111", "00000", "00000", "00000"],
    "0": ["01110", "10001", "10011", "10101", "11001", "10001", "01110"],
    "1": ["00100", "01100", "00100", "00100", "00100", "00100", "01110"],
    "A": ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
    "B": ["11110", "10001", "10001", "11110", "10001", "10001", "11110"],
    "C": ["01110", "10001", "10000", "10000", "10000", "10001", "01110"],
    "D": ["11100", "10010", "10001", "10001", "10001", "10010", "11100"],
    "E": ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
    "F": ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
    "G": ["01110", "10001", "10000", "10111", "10001", "10001", "01110"],
    "H": ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
    "I": ["01110", "00100", "00100", "00100", "00100", "00100", "01110"],
    "K": ["10001", "10010", "10100", "11000", "10100", "10010", "10001"],
    "L": ["10000", "10000", "10000", "10000", "10000", "10000", "11111"],
    "M": ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
    "N": ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
    "O": ["01110", "10001", "10001", "10001", "10001", "10001", "01110"],
    "P": ["11110", "10001", "10001", "11110", "10000", "10000", "10000"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
    "S": ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
    "T": ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
    "U": ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
    "V": ["10001", "10001", "10001", "10001", "10001", "01010", "00100"],
    "W": ["10001", "10001", "10001", "10101", "10101", "11011", "10001"],
    "Y": ["10001", "10001", "01010", "00100", "00100", "00100", "00100"],
}


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_mat(name, rgba, metallic=0.1, roughness=0.55, emit=None, emit_strength=0.0):
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    if emit is not None:
        bsdf.inputs["Emission Color"].default_value = (*emit, 1.0)
        bsdf.inputs["Emission Strength"].default_value = emit_strength
    if rgba[3] < 0.99:
        mat.blend_method = "BLEND" if hasattr(mat, "blend_method") else "HASHED"
    return mat


def _put_px(buf, w, h, x, y, rgba):
    if 0 <= x < w and 0 <= y < h:
        idx = (y * w + x) * 4
        buf[idx] = rgba[0]
        buf[idx + 1] = rgba[1]
        buf[idx + 2] = rgba[2]
        buf[idx + 3] = rgba[3]


def _draw_text(buf, w, h, text, x0, y0, scale, color):
    # Note: Blender image buffer row 0 is bottom.
    cursor = x0
    for ch in text.upper():
        glyph = FONT_5X7.get(ch, FONT_5X7[" "])
        for ry, row in enumerate(glyph):
            for rx, bit in enumerate(row):
                if bit == "1":
                    for dy in range(scale):
                        for dx in range(scale):
                            _put_px(
                                buf,
                                w,
                                h,
                                cursor + rx * scale + dx,
                                y0 + (6 - ry) * scale + dy,
                                color,
                            )
        cursor += 6 * scale


def _draw_rect(buf, w, h, x0, y0, rw, rh, rgba):
    for y in range(max(0, y0), min(h, y0 + rh)):
        for x in range(max(0, x0), min(w, x0 + rw)):
            idx = (y * w + x) * 4
            buf[idx] = rgba[0]
            buf[idx + 1] = rgba[1]
            buf[idx + 2] = rgba[2]
            buf[idx + 3] = rgba[3]


def make_label_mat(name, text, bg=(0.11, 0.13, 0.16, 1.0), fg=(0.94, 0.90, 0.78, 1.0), border=(0.72, 0.56, 0.18, 1.0), w=256, h=64):
    img = bpy.data.images.new(f"{name}_tex", width=w, height=h, alpha=False)
    buf = [0.0] * (w * h * 4)
    _draw_rect(buf, w, h, 0, 0, w, h, bg)
    b = max(2, h // 16)
    _draw_rect(buf, w, h, 0, 0, w, b, border)
    _draw_rect(buf, w, h, 0, h - b, w, b, border)
    _draw_rect(buf, w, h, 0, 0, b, h, border)
    _draw_rect(buf, w, h, w - b, 0, b, h, border)

    scale = max(1, min((w - 24) // max(1, len(text) * 6), (h - 20) // 7))
    tw = max(0, len(text) * 6 * scale - scale)
    th = 7 * scale
    _draw_text(buf, w, h, text, (w - tw) // 2, (h - th) // 2, scale, fg)
    img.pixels.foreach_set(buf)
    img.pack()

    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    bsdf.inputs["Roughness"].default_value = 0.65
    bsdf.inputs["Metallic"].default_value = 0.05
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


def make_dial_mat(name, size=256):
    img = bpy.data.images.new(f"{name}_tex", width=size, height=size, alpha=False)
    buf = [0.0] * (size * size * 4)
    cream = (0.93, 0.90, 0.82, 1.0)
    ink = (0.10, 0.12, 0.14, 1.0)
    low_red = (0.78, 0.19, 0.14, 1.0)
    mid_amb = (0.85, 0.56, 0.12, 1.0)
    good_grn = (0.16, 0.56, 0.30, 1.0)

    cx = cy = size * 0.5
    r_outer = size * 0.48
    for y in range(size):
        for x in range(size):
            dx = x - cx
            dy = y - cy
            d = math.hypot(dx, dy)
            idx = (y * size + x) * 4
            col = cream
            if d > r_outer:
                col = (0.16, 0.18, 0.21, 1.0)
            else:
                # Angle clockwise from straight up: -120 deg (0.0) .. +120 deg (1.0)
                ang_deg = math.degrees(math.atan2(dx, dy))
                if -120.0 <= ang_deg <= 120.0:
                    if size * 0.355 <= d <= size * 0.405:
                        if ang_deg < -60.0:
                            col = low_red
                        elif ang_deg < -10.0:
                            col = mid_amb
                        else:
                            col = good_grn
            buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3] = col

    # Radial ticks for 0.0 .. 1.0 in 8 segments (major every 2).
    for i in range(9):
        frac = i / 8.0
        ang = math.radians(-120.0 + frac * 240.0)
        major = (i % 2 == 0)
        r0 = size * (0.28 if major else 0.32)
        r1 = size * 0.435
        half_w = 2.6 if major else 1.4
        sx, sy = math.sin(ang), math.cos(ang)
        px, py = sy, -sx
        steps = int((r1 - r0) * 2)
        for s in range(steps + 1):
            rr = r0 + (r1 - r0) * (s / max(1, steps))
            for o in range(-3, 4):
                if abs(o) <= half_w:
                    _put_px(buf, size, size, int(cx + sx * rr + px * o), int(cy + sy * rr + py * o), ink)

    _draw_text(buf, size, size, "FLOW", size // 2 - 22, int(size * 0.20), 2, ink)
    _draw_text(buf, size, size, "0", int(size * 0.21), int(size * 0.28), 2, low_red)
    _draw_text(buf, size, size, "1", int(size * 0.74), int(size * 0.28), 2, good_grn)

    img.pixels.foreach_set(buf)
    img.pack()

    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    bsdf.inputs["Roughness"].default_value = 0.45
    bsdf.inputs["Metallic"].default_value = 0.05
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


def add_box(bm, mat_idx, size, center=(0, 0, 0), rot=(0, 0, 0), bevel=0.0):
    m = (
        Matrix.Translation(Vector(center))
        @ Matrix.Rotation(rot[0], 4, "X")
        @ Matrix.Rotation(rot[1], 4, "Y")
        @ Matrix.Rotation(rot[2], 4, "Z")
        @ Matrix.Diagonal((*size, 1.0))
    )
    res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    verts = res["verts"]
    edges = list({e for v in verts for e in v.link_edges})
    faces = list({f for v in verts for f in v.link_faces})
    for f in faces:
        f.material_index = mat_idx
    if bevel > 0.0:
        bmesh.ops.bevel(
            bm,
            geom=edges,
            offset=bevel,
            offset_type="OFFSET",
            segments=1,
            profile=0.5,
            affect="EDGES",
            clamp_overlap=True,
        )
        # Ensure beveled faces carry mat_idx too.
        for f in bm.faces:
            if f.material_index == 0 and mat_idx != 0 and any(v in verts for v in f.verts):
                f.material_index = mat_idx
    return verts


def add_cyl(bm, mat_idx, radius, depth, segments=16, center=(0, 0, 0), rot=(0, 0, 0), r2=None):
    m = (
        Matrix.Translation(Vector(center))
        @ Matrix.Rotation(rot[0], 4, "X")
        @ Matrix.Rotation(rot[1], 4, "Y")
        @ Matrix.Rotation(rot[2], 4, "Z")
    )
    res = bmesh.ops.create_cone(
        bm,
        cap_ends=True,
        cap_tris=False,
        segments=segments,
        radius1=radius,
        radius2=radius if r2 is None else r2,
        depth=depth,
        matrix=m,
    )
    faces = {f for v in res["verts"] for f in v.link_faces}
    for f in faces:
        f.material_index = mat_idx
    return res["verts"]


def add_plate_front(name, width, height, center, mat, parent=None):
    """Thin front-facing (-Y) UV-mapped plate with positive closed volume."""
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    depth = 0.012
    hx, hz = width * 0.5, height * 0.5
    # Closed thin slab: front at y = -depth/2, back at y = +depth/2
    v = [
        bm.verts.new((-hx, -depth * 0.5, -hz)),  # 0 front BL
        bm.verts.new((hx, -depth * 0.5, -hz)),   # 1 front BR
        bm.verts.new((hx, -depth * 0.5, hz)),    # 2 front TR
        bm.verts.new((-hx, -depth * 0.5, hz)),   # 3 front TL
        bm.verts.new((-hx, depth * 0.5, -hz)),   # 4 back BL
        bm.verts.new((hx, depth * 0.5, -hz)),    # 5 back BR
        bm.verts.new((hx, depth * 0.5, hz)),     # 6 back TR
        bm.verts.new((-hx, depth * 0.5, hz)),    # 7 back TL
    ]
    # Outward normals (front faces -Y).
    f_front = bm.faces.new((v[0], v[1], v[2], v[3]))
    bm.faces.new((v[5], v[4], v[7], v[6]))
    bm.faces.new((v[4], v[5], v[1], v[0]))
    bm.faces.new((v[3], v[2], v[6], v[7]))
    bm.faces.new((v[4], v[0], v[3], v[7]))
    bm.faces.new((v[1], v[5], v[6], v[2]))
    for loop, uv_co in zip(f_front.loops, [(0, 0), (1, 0), (1, 1), (0, 1)]):
        loop[uv].uv = uv_co
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    obj = finish_mesh(bm, name, [mat], parent=parent, location=center, smooth=False)
    return obj


def add_dial_disc(name, radius, center, mat, parent=None, segments=28):
    """Closed thin disc facing -Y with circular UV map on the front face."""
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    depth = 0.014
    front = []
    back = []
    for i in range(segments):
        a = (i / segments) * math.tau
        x = math.cos(a) * radius
        z = math.sin(a) * radius
        front.append(bm.verts.new((x, -depth * 0.5, z)))
        back.append(bm.verts.new((x, depth * 0.5, z)))
    f_front = bm.faces.new(front)
    bm.faces.new(list(reversed(back)))
    for i in range(segments):
        j = (i + 1) % segments
        bm.faces.new((front[i], back[i], back[j], front[j]))
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    for loop in f_front.loops:
        co = loop.vert.co
        loop[uv].uv = (0.5 + co.x / (2.0 * radius), 0.5 + co.z / (2.0 * radius))
    return finish_mesh(bm, name, [mat], parent=parent, location=center, smooth=False)


def finish_mesh(bm, name, mats, parent=None, location=(0, 0, 0), smooth=True):
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    for m in mats:
        mesh.materials.append(m)
    obj = bpy.data.objects.new(name, mesh)
    obj.location = Vector(location)
    bpy.context.scene.collection.objects.link(obj)
    if parent is not None:
        obj.parent = parent
    for p in mesh.polygons:
        p.use_smooth = smooth
    if smooth:
        mod = obj.modifiers.new("hard_edges", "EDGE_SPLIT")
        mod.split_angle = math.radians(38)
    return obj


def make_empty(name, location=(0, 0, 0), parent=None):
    obj = bpy.data.objects.new(name, None)
    obj.location = Vector(location)
    bpy.context.scene.collection.objects.link(obj)
    if parent is not None:
        obj.parent = parent
    return obj


def build_pump_panel():
    clear_scene()
    steel = make_mat("SteelDark", (0.20, 0.23, 0.27, 1.0), metallic=0.55, roughness=0.45)
    trim = make_mat("SteelLight", (0.44, 0.48, 0.53, 1.0), metallic=0.65, roughness=0.38)
    brass = make_mat("Brass", (0.76, 0.58, 0.24, 1.0), metallic=0.80, roughness=0.34)
    grip = make_mat("SafetyOrange", (0.94, 0.42, 0.08, 1.0), metallic=0.05, roughness=0.42)
    off_mark = make_mat("DetentOff", (0.34, 0.40, 0.48, 1.0), metallic=0.1, roughness=0.55)
    low_mark = make_mat("DetentLow", (0.92, 0.68, 0.14, 1.0), metallic=0.1, roughness=0.48)
    high_mark = make_mat("DetentHigh", (0.90, 0.28, 0.10, 1.0), metallic=0.1, roughness=0.48)
    needle_mat = make_mat("NeedleOrange", (0.96, 0.24, 0.08, 1.0), metallic=0.1, roughness=0.38)
    lamp_mat = make_mat("LampLens", (0.22, 0.80, 0.36, 1.0), metallic=0.0, roughness=0.22, emit=(0.22, 0.80, 0.36), emit_strength=1.4)
    title_mat = make_label_mat("PlatePumpTitle", "COOLANT PUMP", w=384, h=64)
    detent_mat = make_label_mat("PlateDetents", "OFF  LOW  HIGH", w=384, h=64)
    dial_mat = make_dial_mat("DialFlowFace", size=256)

    # Housing rests at z=0.0, front at y=-0.18, back at y=+0.42.
    bm = bmesh.new()
    # Main cabinet body (width 0.94, depth 0.56, height 0.72)
    add_box(bm, 0, (0.94, 0.56, 0.72), center=(0.0, 0.12, 0.36), bevel=0.025)
    # Recessed lower mounting skirt / flange onto pump top
    add_box(bm, 1, (0.98, 0.60, 0.06), center=(0.0, 0.12, 0.03), bevel=0.01)
    # Chunky top brow / visor lip shielding dial and lever from above
    add_box(bm, 1, (0.96, 0.24, 0.045), center=(0.0, -0.10, 0.73), bevel=0.01)
    # Rear cooling ribs for industrial silhouette
    for i in range(-2, 3):
        add_box(bm, 1, (0.04, 0.06, 0.54), center=(i * 0.17, 0.41, 0.37), bevel=0.005)
    # Corner rivets / bolts on front face
    for sx in (-0.43, 0.43):
        for sz in (0.10, 0.65):
            add_cyl(bm, 2, 0.018, 0.025, segments=8, center=(sx, -0.17, sz), rot=(math.pi * 0.5, 0, 0))

    # Lever bezel ring & arc stop lugs around (-0.22, -0.16, 0.32)
    lx, lz = -0.22, 0.32
    add_cyl(bm, 1, 0.13, 0.04, segments=16, center=(lx, -0.165, lz), rot=(math.pi * 0.5, 0, 0))
    # Detent notch blocks along the swing arc (radius 0.23):
    # OFF (+0.58 rad = left -X), LOW (0.0 rad = up +Z), HIGH (-0.58 rad = right +X)
    for ang, midx in [(0.58, 3), (0.0, 4), (-0.58, 5)]:
        mx = lx - math.sin(ang) * 0.235
        mz = lz + math.cos(ang) * 0.235
        add_box(bm, midx, (0.055, 0.036, 0.035), center=(mx, -0.175, mz), rot=(0, -ang, 0), bevel=0.005)
    # Mechanical hard stop lugs outside OFF/HIGH
    for ang in (0.82, -0.82):
        mx = lx - math.sin(ang) * 0.24
        mz = lz + math.cos(ang) * 0.24
        add_box(bm, 1, (0.04, 0.075, 0.045), center=(mx, -0.19, mz), rot=(0, -ang, 0), bevel=0.006)

    # Dial bezel ring around (+0.23, -0.165, 0.43)
    dx, dz = 0.23, 0.43
    add_cyl(bm, 1, 0.225, 0.045, segments=24, center=(dx, -0.165, dz), rot=(math.pi * 0.5, 0, 0))
    # Lamp bezel at (+0.23, -0.165, 0.135)
    add_cyl(bm, 1, 0.075, 0.045, segments=16, center=(dx, -0.165, 0.135), rot=(math.pi * 0.5, 0, 0))

    housing = finish_mesh(bm, "PumpHousing", [steel, trim, brass, off_mark, low_mark, high_mark])

    # Label plates & dial face parented to housing
    add_plate_front("PumpTitlePlate", 0.56, 0.085, (0.0, -0.168, 0.67), title_mat, parent=housing)
    add_plate_front("PumpDetentPlate", 0.38, 0.062, (lx, -0.168, 0.115), detent_mat, parent=housing)
    add_dial_disc("FlowDialFace", 0.20, (dx, -0.192, dz), dial_mat, parent=housing)

    # Status lamp lens (dedicated object & material for dynamic emissive state)
    lbm = bmesh.new()
    add_cyl(lbm, 0, 0.056, 0.05, segments=16, center=(0, -0.025, 0), rot=(math.pi * 0.5, 0, 0), r2=0.044)
    finish_mesh(lbm, "StatusLamp", [lamp_mat], parent=housing, location=(dx, -0.18, 0.135))

    # Lever pivot (rotates around glTF +Z / Blender -Y for side-to-side swing).
    # Placed at (lx, -0.21, lz). Arm rises along +Z.
    lever_pivot = make_empty("LeverPivot", location=(lx, -0.21, lz), parent=housing)
    lvb = bmesh.new()
    # Pivot hub drum
    add_cyl(lvb, 0, 0.058, 0.07, segments=14, center=(0, 0, 0), rot=(math.pi * 0.5, 0, 0))
    # Thick steel arm pointing straight UP (+Z) at LOW (angle=0)
    add_box(lvb, 1, (0.048, 0.042, 0.34), center=(0, -0.02, 0.17), bevel=0.006)
    # Collar clamp
    add_box(lvb, 0, (0.068, 0.06, 0.04), center=(0, -0.02, 0.31), bevel=0.005)
    # Oversized chunky T-bar handle in high-vis safety orange
    add_cyl(lvb, 2, 0.042, 0.18, segments=12, center=(0, -0.02, 0.355), rot=(0, math.pi * 0.5, 0))
    finish_mesh(lvb, "LeverArmMesh", [brass, trim, grip], parent=lever_pivot)

    # Flow needle pivot (rotates around glTF +Z / Blender -Y).
    needle_pivot = make_empty("FlowNeedlePivot", location=(dx, -0.205, dz), parent=housing)
    nbm = bmesh.new()
    # Center cap
    add_cyl(nbm, 1, 0.028, 0.024, segments=12, center=(0, -0.008, 0), rot=(math.pi * 0.5, 0, 0))
    # Tapered readable pointer arm pointing UP (+Z) at flow=0.5 (angle=0)
    add_box(nbm, 0, (0.018, 0.012, 0.165), center=(0, -0.008, 0.075), bevel=0.002)
    # Counterweight tail
    add_box(nbm, 1, (0.024, 0.012, 0.045), center=(0, -0.008, -0.025), bevel=0.002)
    finish_mesh(nbm, "FlowNeedleMesh", [needle_mat, steel], parent=needle_pivot)


def build_preview_kit():
    clear_scene()
    steel = make_mat("KitSteelDark", (0.21, 0.24, 0.28, 1.0), metallic=0.52, roughness=0.46)
    trim = make_mat("KitSteelLight", (0.47, 0.51, 0.56, 1.0), metallic=0.62, roughness=0.38)
    brass = make_mat("KitBrass", (0.78, 0.59, 0.22, 1.0), metallic=0.82, roughness=0.33)
    red_btn = make_mat("KitButtonRed", (0.88, 0.16, 0.12, 1.0), metallic=0.05, roughness=0.36)
    guard_amber = make_mat("KitGuardAmber", (0.96, 0.64, 0.12, 0.72), metallic=0.05, roughness=0.22)
    key_teal = make_mat("KitKeyTeal", (0.14, 0.74, 0.76, 1.0), metallic=0.30, roughness=0.34)
    title_mat = make_label_mat("PlateKitTitle", "CONTROL KIT", w=384, h=64)
    tog_mat = make_label_mat("PlateToggle", "TOGGLE", w=192, h=56)
    grd_mat = make_label_mat("PlateGuarded", "GUARDED", w=224, h=56)
    key_mat = make_label_mat("PlateKey", "KEY SLOT", w=224, h=56)

    # Stand back must not exceed y = +0.20 (clears east wall at x = -9.00 when stand at -9.25).
    bm = bmesh.new()
    # Base feet
    for sx in (-0.50, 0.50):
        add_box(bm, 1, (0.14, 0.38, 0.05), center=(sx, -0.01, 0.025), bevel=0.008)
        # Legs
        add_box(bm, 0, (0.09, 0.28, 0.72), center=(sx, 0.02, 0.41), bevel=0.01)
    # Crossbar
    add_box(bm, 1, (0.96, 0.10, 0.08), center=(0.0, 0.02, 0.34), bevel=0.008)
    # Upper console cabinet (width 1.18, depth 0.38, height 0.62, back y=+0.19, front y=-0.19)
    add_box(bm, 0, (1.18, 0.38, 0.62), center=(0.0, 0.0, 1.08), bevel=0.02)
    # Top lip
    add_box(bm, 1, (1.22, 0.41, 0.045), center=(0.0, -0.01, 1.40), bevel=0.008)
    # Dividers between the three fixtures
    for dx in (-0.195, 0.195):
        add_box(bm, 1, (0.028, 0.05, 0.42), center=(dx, -0.19, 1.07), bevel=0.004)
    # Toggle mounting collar at (-0.39, -0.19, 1.04)
    add_cyl(bm, 2, 0.048, 0.036, segments=12, center=(-0.39, -0.195, 1.04), rot=(math.pi * 0.5, 0, 0))
    # Guarded button collar at (0.0, -0.19, 1.04)
    add_cyl(bm, 1, 0.095, 0.04, segments=16, center=(0.0, -0.195, 1.04), rot=(math.pi * 0.5, 0, 0))
    housing = finish_mesh(bm, "StandHousing", [steel, trim, brass])

    add_plate_front("KitTitlePlate", 0.54, 0.08, (0.0, -0.192, 1.32), title_mat, parent=housing)
    add_plate_front("ToggleLabel", 0.24, 0.055, (-0.39, -0.192, 0.85), tog_mat, parent=housing)
    add_plate_front("GuardedLabel", 0.26, 0.055, (0.0, -0.192, 0.85), grd_mat, parent=housing)
    add_plate_front("KeySlotLabel", 0.26, 0.055, (0.39, -0.192, 0.85), key_mat, parent=housing)

    # 1. Toggle switch pivot (rotates around local X: down = OFF, up = ON)
    tog_pivot = make_empty("TogglePivot", location=(-0.39, -0.21, 1.04), parent=housing)
    tbm = bmesh.new()
    add_cyl(tbm, 1, 0.022, 0.14, segments=10, center=(0, -0.07, 0), rot=(math.pi * 0.5, 0, 0), r2=0.015)
    add_cyl(tbm, 0, 0.032, 0.05, segments=12, center=(0, -0.14, 0), rot=(math.pi * 0.5, 0, 0))
    finish_mesh(tbm, "ToggleBatMesh", [brass, trim], parent=tog_pivot)

    # 2. Hinged safety guard pivot (top-hinged at z=1.15; rotates around local X)
    guard_pivot = make_empty("GuardHingePivot", location=(0.0, -0.205, 1.155), parent=housing)
    gbm = bmesh.new()
    # Open-frame cage so red button inside is always clearly visible
    # Top bar / hinge knuckle
    add_box(gbm, 1, (0.20, 0.04, 0.03), center=(0.0, -0.015, 0.0), bevel=0.004)
    # Left & right side walls
    add_box(gbm, 0, (0.022, 0.105, 0.22), center=(-0.095, -0.05, -0.11), bevel=0.004)
    add_box(gbm, 0, (0.022, 0.105, 0.22), center=(0.095, -0.05, -0.11), bevel=0.004)
    # Bottom lift lip
    add_box(gbm, 0, (0.21, 0.105, 0.024), center=(0.0, -0.05, -0.215), bevel=0.004)
    # Thin amber protective front strip (top half only, leaving button eye clear)
    add_box(gbm, 0, (0.175, 0.012, 0.055), center=(0.0, -0.098, -0.035), bevel=0.002)
    add_box(gbm, 0, (0.175, 0.012, 0.045), center=(0.0, -0.098, -0.18), bevel=0.002)
    finish_mesh(gbm, "GuardCoverMesh", [guard_amber, trim], parent=guard_pivot)

    # 3. Returning push button plunger (slides inward along Blender +Y / glTF -Z)
    pbm = bmesh.new()
    add_cyl(pbm, 0, 0.068, 0.055, segments=16, center=(0, -0.025, 0), rot=(math.pi * 0.5, 0, 0), r2=0.058)
    add_cyl(pbm, 1, 0.048, 0.03, segments=16, center=(0, 0.008, 0), rot=(math.pi * 0.5, 0, 0))
    finish_mesh(pbm, "PushButtonPlunger", [red_btn, steel], parent=housing, location=(0.0, -0.215, 1.04))

    # 4. Keyed slot bay (static receptacle)
    kbm = bmesh.new()
    add_cyl(kbm, 0, 0.095, 0.045, segments=6, center=(0, -0.02, 0), rot=(math.pi * 0.5, 0, 0))
    # Dark slot recess lip
    add_box(kbm, 1, (0.042, 0.048, 0.095), center=(0, -0.024, 0), bevel=0.004)
    # Alignment fins
    add_box(kbm, 0, (0.018, 0.055, 0.035), center=(-0.062, -0.025, 0.0), bevel=0.003)
    add_box(kbm, 0, (0.018, 0.055, 0.035), center=(0.062, -0.025, 0.0), bevel=0.003)
    finish_mesh(kbm, "KeyedSlotBay", [brass, steel], parent=housing, location=(0.39, -0.19, 1.04))

    # 5. Removable keyed slot item (toggled / slid in front of bay)
    ibm = bmesh.new()
    # Blade inserted in slot
    add_box(ibm, 1, (0.028, 0.075, 0.072), center=(0, 0.015, 0), bevel=0.003)
    # Oversized teal T-handle
    add_box(ibm, 0, (0.14, 0.045, 0.045), center=(0, -0.038, 0), bevel=0.006)
    finish_mesh(ibm, "KeyedSlotItem", [key_teal, brass], parent=housing, location=(0.39, -0.24, 1.04))


def check_scene(name):
    total_tris = 0
    problems = []
    bpy.context.view_layer.update()
    deps = bpy.context.evaluated_depsgraph_get()
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        eval_obj = obj.evaluated_get(deps)
        mesh = eval_obj.to_mesh()
        bm = bmesh.new()
        try:
            bm.from_mesh(mesh)
            bm.transform(obj.matrix_world)
            tris = sum(max(0, len(f.verts) - 2) for f in bm.faces)
            total_tris += tris
            for p in orientation_problems(bm):
                problems.append(f"{obj.name}: {p}")
        finally:
            bm.free()
            eval_obj.to_mesh_clear()

    budget = TRI_BUDGETS.get(name, 5000)
    print(f"{name}: {total_tris} tris (budget {budget})")
    if total_tris > budget:
        problems.append(f"{name}: {total_tris} tris exceeds budget {budget}")
    for p in problems:
        print(f"PROBLEM: {p}")
    if problems:
        raise RuntimeError(f"{name} failed mesh checks with {len(problems)} problem(s)")


def export_glb(out_dir, name):
    os.makedirs(out_dir, exist_ok=True)
    path = os.path.join(out_dir, f"{name}.glb")
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        export_yup=True,
        export_apply=True,
        export_materials="EXPORT",
        export_texcoords=True,
        export_normals=True,
    )
    print(f"exported: {path} ({os.path.getsize(path)} bytes)")


def main():
    argv = sys.argv
    argv = argv[argv.index("--") + 1 :] if "--" in argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True)
    args = parser.parse_args(argv)

    build_pump_panel()
    check_scene("pump_panel")
    export_glb(args.out, "pump_panel")

    build_preview_kit()
    check_scene("preview_kit")
    export_glb(args.out, "preview_kit")


if __name__ == "__main__":
    main()
