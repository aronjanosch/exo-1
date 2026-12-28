"""Rustbucket interior and exterior study. Run in a fresh Blender process.

blender -b --python-exit-code 1 -P art/starter_ship/refit.py

Writes build/rustbucket/refit/Rustbucket-Devices.blend, without changing game assets.
"""

import bpy as b, math
from mathutils import Matrix, Vector

b.ops.wm.read_factory_settings(use_empty=True)
s = b.context.scene
s.render.engine = "CYCLES"
s.cycles.samples = 8
s.cycles.use_denoising = True
s.render.resolution_x = 1800
s.render.resolution_y = 1350
s.world = b.data.worlds.new("Sky")
s.world.color = (0.32, 0.37, 0.44)
s.view_settings.view_transform = "AgX"
s.view_settings.look = "AgX - Medium High Contrast"


def mat(name, h):
    m = b.data.materials.new(name)
    m.use_nodes = True
    m.diffuse_color = tuple((int(h[i : i + 2], 16) / 255) ** 2.2 for i in (0, 2, 4)) + (1,)
    m.node_tree.nodes.get("Principled BSDF").inputs[0].default_value = m.diffuse_color
    return m


ink, steel, deck, ivory, ochre, red, blue, sea, mint, white, wood = [
    mat(*r.split())
    for r in [
        "Ink 142433",
        "Steel 455566",
        "Deck 788589",
        "Enamel e8dac0",
        "Safety ffb336",
        "Oxide cd5134",
        "Glass 449cc2",
        "Petrol 197a80",
        "Mint 7fffe1",
        "Chalk fff9e8",
        "Oak b87848",
    ]
]


def group(n):
    global g
    g = b.data.collections.new(n)
    s.collection.children.link(g)


def put(data, n, x, y, z, m):
    o = b.data.objects.new(n, data)
    g.objects.link(o)
    o.location = (x, y + Y, z)
    data.materials.append(m)
    return o


def box(x, y, w, d, m, z=0, h=0.1, n="Plate", a=0):
    mesh = b.data.meshes.new(n)
    mesh.from_pydata(
        [(i * w / 2, j * d / 2, k * h / 2) for k in [-1, 1] for i, j in [(-1, -1), (1, -1), (1, 1), (-1, 1)]],
        [],
        [(3, 2, 1, 0), (4, 5, 6, 7)] + [(i, (i + 1) % 4, (i + 1) % 4 + 4, i + 4) for i in range(4)],
    )
    o = put(mesh, n, x, y, z + h / 2, m)
    o.rotation_euler.z = a
    mod = o.modifiers.new("Rolled edge", "BEVEL")
    mod.width = min(0.065, w * 0.16, d * 0.16, h * 0.24)
    mod.segments = 3
    return o


def tag(x, y, t, k=0.38, m=white, z=2.35):
    f = b.data.curves.new(t, "FONT")
    f.body = t
    f.align_x = "CENTER"
    f.align_y = "CENTER"
    f.size = k
    f.extrude = 0.004
    return put(f, t, x, y, z, m)


import sys, random
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "art/starter_ship"))
import hull_layout as H

random.seed(11)
orange = mat("Mandarin", "e77936")
rubber = mat("Mat", "423d3b")
cream = mat("Liner", "c1b8a7")


def glow(m, v):
    n = m.node_tree.nodes.get("Principled BSDF")
    n.inputs["Emission Color"].default_value = m.diffuse_color
    n.inputs["Emission Strength"].default_value = v


glow(mint, 1.7)
lamp = mat("Tungsten", "ffdfac")
glow(lamp, 4)


def wall(x, y, w, d, m=ivory):
    h = 2.79 if Y > 0 else 2.61
    if m == ochre and Y > 0:
        for z in [0.12, 0.59, 1.07]:
            box(x, y, w, d, m if z > 1 else steel, z, 0.076)
        for i in [-0.47, 0, 0.47]:
            box(x + w * i if w > d else x, y + d * i if d > w else y, 0.077, 0.077, steel, 0, 1.09)
    else:
        box(x, y, w, d, steel, 0, 0.87)
        box(x, y, w + 0.015, d + 0.015, orange if m == ochre else sea, 0.87, 0.09)
        box(x, y, w, d, cream if m == ivory else m, 0.96, h - 0.96)


def seat(x, y, m):
    box(x, y, 0.64, 0.7, m, 0.12, 0.46, "Seat")
    box(x + 0.29, y, 0.16, 0.69, m, 0.52, 0.52)


def unit(x, y, w, d, m):
    box(x, y, w, d, ink, 0, 0.84) if m != wood or x > 0 else box(x, y, 0.36, 0.29, steel, 0, 0.84)
    box(x, y, w - 0.06, d - 0.06, m, 0.84, 0.13)


def path(x, y, w, d, m=ochre):
    box(x, y, w, d, m, 0.015, 0.018, "Route")


for Y, title in [(4.2, "01    /    FLIGHT"), (-7.2, "02    /    FREIGHT")]:
    group(title)

    def floor(a, c, l, r, m=deck):
        box((a + c) / 2, (l + r) / 2, c - a, r - l, m, -0.29, 0.29, "Deck")

    if Y > 0:
        floor(-12.5, -1.15, -3.6, 3.6)
        floor(-14, -12.5, -2.4, 2.4)
        for j in [-1, 1]:
            for i in range(10):
                floor(
                    -14 + i * 0.15,
                    -13.85 + i * 0.15,
                    min(2.4 * j, (2.46 + i * 0.12) * j),
                    max(2.4 * j, (2.46 + i * 0.12) * j),
                )
            wall(-10.5, j * 3.6, 4, 0.18)
            box(-8.6, j * 2.7, 0.2, 1.8, steel, 0, 0.85 if j > 0 else 2.8)
            if j > 0:
                floor(-1.15, 1.55, 1.35, 3.6)
            else:
                floor(-1.15, 0, -2.5, -1.35)
                floor(0, 1.55, -3.6, -1.35)
            wall(0.2, j * 1.35, 2.8, 0.1, ochre)
        floor(1.55, 4.6, -3.6, 3.6)
        for x in [-1.15, 1.55]:
            wall(x, 0, 0.1, 2.7, ochre)
        pass
        for j in [-1, 1]:
            floor(-8.5, 3.8, j * 5 - 1.4, j * 5 + 1.4, steel)
            wall(-2.35, j * 6.4, 12.5, 0.2)
            wall(-8.5, j * 5, 0.2, 2.8)
            wall(3.8, j * 5, 0.2, 2.8)
            wall(2, j * 3.6, 3.6, 0.16) if j > 0 else wall(2.85, -3.6, 1.9, 0.16)
            wall(-3.55, j * 3.6, 3.1, 0.16) if j > 0 else wall(-2.425, -3.6, 5.35, 0.16)
            wall(-2.5, j * 5, 0.16, 2.8)
        box(-7.9, 3.6, 1.2, 0.16, steel, 0, 0.85)
        for j in [-1, 1]:
            unit(-12.65, j * 0.99, 0.72, 1.02, sea)
            box(-12.65, j * 0.99, 0.34, 0.77, mint, 1, 0.04)
        seat(-11.7, 0, red)
        group("10 / Watch chair")

        def drum(x, y, z, r, h, m):
            b.ops.mesh.primitive_cylinder_add(vertices=24, radius=r, depth=h, location=(x, Y + y, z + h / 2))
            o = b.context.object
            o.data.materials.append(m)
            g.objects.link(o)
            s.collection.objects.unlink(o)
            mod = o.modifiers.new("Lip", "BEVEL")
            mod.width = 0.012
            mod.segments = 3

        def chair(x, y, w, d, m, z, h, n="Frame"):
            return box(-9.9 + x, y, w, d, m, z, h, n)

        for z, r, h, m in [
            (0, 0.51, 0.07, steel),
            (0.07, 0.4, 0.09, ochre),
            (0.16, 0.29, 0.41, ink),
            (0.57, 0.32, 0.08, ivory),
            (0.65, 0.2, 0.21, steel),
            (0.86, 0.37, 0.09, ink),
        ]:
            drum(-9.9, 0, z, r, h, m)
        for i in range(8):
            a = i * math.pi / 4
            drum(-9.9 + 0.454 * math.cos(a), 0.454 * math.sin(a), 0.07, 0.023, 0.019, ink)
        chair(-0.45, 0, 0.41, 0.72, steel, 0.43, 0.064, "Footrest")
        for i in range(6):
            chair(-0.61 + i * 0.06, 0, 0.021, 0.66, ink, 0.494, 0.008)
        chair(0, 0, 0.77, 0.79, ivory, 0.92, 0.13)
        chair(-0.05, 0, 0.68, 0.67, red, 1.05, 0.145, "Vinyl")
        chair(0.33, 0, 0.15, 0.78, ivory, 0.99, 0.96).rotation_euler.y = 0.1
        for i in range(3):
            chair(0.215 + i * 0.023, 0, 0.148, 0.65, red, 1.195 + i * 0.206, 0.20, "Vinyl")
        chair(0.34, 0, 0.27, 0.51, ink, 1.83, 0.21, "Headrest")
        chair(0.42, 0, 0.055, 0.47, sea, 1.32, 0.37)
        for j in [-1, 1]:
            chair(0.08, 0.417 * j, 0.46, 0.091, steel, 1, 0.38)
            chair(-0.08, 0.427 * j, 0.86, 0.158, wood, 1.34, 0.092, "Arm")
            chair(-0.43, 0.438 * j, 0.365, 0.248, ivory, 1.39, 0.11)
            chair(-0.43, 0.438 * j, 0.335, 0.223, ink, 1.5, 0.019)
            for i in range(3):
                chair(0.435, j * (0.125 + 0.044 * i), 0.026, 0.022, ochre, 1.62, 0.15)
            for i in range(3):
                chair(0.44, 0, 0.02, 0.295, ink, 1.39 + i * 0.05, 0.018)
        for i, m in enumerate([mint, ochre, red, white]):
            chair(-0.54 + i * 0.072, -0.49, 0.044, 0.073, m, 1.52, 0.019, "Status")
        for i, t in enumerate(["SYS", "CREW", "ALERT", "NAV"]):
            tag(-10.44 + i * 0.072, -0.397, t, 0.028, white, 1.523).rotation_euler.z = math.pi / 2
        drum(-10.39, 0.435, 1.52, 0.083, 0.034, steel)
        chair(-0.52, 0.44, 0.087, 0.014, ochre, 1.555, 0.01, "Bearing").rotation_euler.z = 0.53
        chair(-0.335, 0.44, 0.086, 0.145, sea, 1.52, 0.045, "Talk")
        tag(-10.235, 0.44, "PTT", 0.041, white, 1.568).rotation_euler.z = math.pi / 2
        chair(0.137, -0.19, 0.014, 0.145, ochre, 1.494, 0.084, "Patch").rotation_euler.x = 0.2
        group("10c / Bridge")
        for j in [-1, 1]:
            box(-10.9, j * 1.26, 3.65, 0.042, ochre, 0.01, 0.01)
            box(-9.7, j * 2.2, 2.4, 0.74, steel, 0.002, 0.012)
            for i in range(10):
                box(-10.55 + i * 0.18, j * 2.2, 0.08, 0.55, deck, 0.016, 0.011)
            box(-8.24, j * 1.81, 0.25, 0.105, sea, 0, 2.37)
            box(-8.1, j * 1.81, 0.032, 0.076, mint, 0.85, 0.89)
            for i in range(3):
                box(-6.6 + i * 0.44, j * 3.53, 0.25, 0.08, ochre, 0.02, 0.018)
        box(-8.36, 0, 0.61, 3.78, steel, 2.36, 0.21)
        group("10b   /   Pilot trim")
        for i in range(12):
            box(-12.65, 0.7 + i * 0.052, 0.085, 0.033, ink, 1.04, 0.018)
        for j in [-1, 1]:
            box(-11.7, j * 0.41, 0.51, 0.105, steel, 0.48, 0.23)
            box(-11.7, j * 0.41, 0.45, 0.11, wood, 0.71, 0.07)
        group("11   /   Fire control")
        unit(-7.85, 4.84, 0.86, 1.89, red)
        seat(-6.72, 4.85, ochre)
        for i in range(3):
            box(-7.85, 4.25 + i * 0.58, 0.45, 0.47, ink, 1, 0.13)
            box(-7.85, 4.25 + i * 0.58, 0.3, 0.31, mint, 1.13, 0.03)
        wall(-4.36, 5.96, 0.16, 0.88)
        unit(-3.4, 5.81, 1.36, 0.8, steel)
        group("12   /   Mess")
        for j in [-1, 1]:
            box(-5.7, -5 + j * 0.82, 2.4, 0.46, red, 0, 0.5)
        unit(-5.7, -5, 2.35, 0.82, wood)
        unit(-7.94, -5.25, 0.81, 1.7, sea)
        for i in range(3):
            box(-7.94, -5.8 + i * 0.5, 0.45, 0.29, ivory, 1, 0.12)
        group("13   /   Wet lab and spare bay")
        unit(0.55, 5.93, 5.7, 0.74, sea)
        unit(3.22, 4.78, 0.73, 1.67, ivory)
        for i in range(6):
            box(-1.88 + i * 0.41, 5.92, 0.28, 0.4, [mint, ochre, white][i % 3], 1, 0.32)
        for i in range(10):
            box(-2 + i * 0.58, -5, 0.11, 1.94, steel if i % 2 else ochre, 0.01, 0.03, a=-0.34)
        wall(4.55, -1.3, 0.12, 4.6, ochre)
        for j in [-1, 1]:
            path(-2.75, j * 2.08, 10, 0.085)
            path(2.25, j * 1.17, 0.085, 2.36)
        path(3.4, 2.35, 2.3, 0.09)
    else:
        floor(-2, 14, -3.6, 3.6)
        wall(-2, 0, 0.18, 7.2)
        wall(6, 3.6, 16, 0.2)
        wall(2.9, -3.6, 9.8, 0.2)
        wall(13.56, -3.6, 0.88, 0.2)
        for j in [-1, 1]:
            wall(4, j * 2.2, 0.2, 2.8)
            wall(14, j * 2.56, 0.2, 2.08)
        group("21   /   Engineering")
        for r, m, z in [(1.31, steel, 0), (1.16, ochre, 0.4), (0.99, sea, 0.8), (0.66, mint, 1.2)]:
            b.ops.mesh.primitive_cylinder_add(vertices=12, radius=r, depth=0.4, location=(0.2, Y, z + 0.2))
            o = b.context.object
            o.data.materials.append(m)
            g.objects.link(o)
            s.collection.objects.unlink(o)
        unit(-0.86, 2.65, 1.7, 1.13, sea)
        unit(1.95, -2.9, 3.0, 0.84, red)
        group("22   /   Hold and stair")
        for i in range(16):
            box(4.77 + i * 0.337, 2.35, 0.325, 2.42, ivory if i % 4 else ochre, 0, 2.9 * (16 - i) / 17)
        for x in [6, 8.46]:
            for y in [-3.17, -1.29]:
                box(x, y, 2.31, 0.15, ochre, 0.01, 0.065)
            unit(x, -2.21, 1.64, 1.57, wood)
            box(x, -2.21, 0.22, 1.58, ink, 0.98, 0.055)
        path(9.06, 0, 9.7, 0.1)
        path(11.52, 1.2, 0.1, 2.4)
        group("23   /   EVA blister")
        floor(7.8, 13.12, -6.5, -3.6, steel)
        for x in [13.12]:
            wall(x, -5.04, 0.16, 2.94)
        wall(10, -6.11, 0.16, 0.78)
        wall(10, -3.92, 0.16, 0.64)
        wall(10.46, -6.5, 5.32, 0.2)
        wall(8.91, -3.6, 2.2, 0.16, blue)
        wall(7.8, -4, 0.18, 0.8)
        wall(7.8, -6.15, 0.18, 0.7)
        wall(7.8, -5.1, 0.2, 1.4, ochre)
        for x in [10.35, 12.77]:
            wall(x, -3.6, 0.7, 0.16)
        for i in range(5):
            unit(10.43 + i * 0.56, -5.98, 0.52, 0.75, red if i == 2 else ivory)
Y = 0
group("90   /   Camera")
b.ops.object.light_add(type="SUN", location=(0, 0, 20))
o = b.context.object
o.data.energy = 3
o.data.angle = 0.24
o.rotation_euler = (0.32, -0.4, -0.3)
b.data.texts.new("Captain - research and sightlines").write("""RUSTBUCKET   /   Captain study

Current direction
Trial swivel pedestal. Eye 1.94 m, pilot eye 1.35 m. Indicators, bearing and push-to-talk are illustrative only.

What the drawing can establish
The pilot is directly ahead. Looking aft through the bridge opening gives a view toward the reactor gallery. The pilot may obscure the near ground. Watch the inner corners of the bridge bulkhead and the weapons room wall. The cutaway is NOT a player view. The lower deck cannot be seen directly.

See the private concept repository, docs/design/captain.md and docs/research/crew-ship/rustbucket-bridge.md.

Questions for a later playtest
What can the captain see over an occupied helm? Can they find the gunner by turning? Which events below deck require an immediate cue and which are best reported by a crewmate? Can a pair combine command and flying without repeated seat changes?
""")
Y = 4.2
group("31 / Forward windows")
for j in [-1, 1]:
    for y in [1.52, 2.38]:
        box(-13.96, j * y, 0.12, 0.096, ivory, 0.06, 2.6)
    box(-12.49, j * 3.55, 0.14, 0.17, ivory, 0, 2.64)
    for z in [0.025, 2.52]:
        box(-13.25, j * 3, 1.95, 0.15, steel, z, 0.12, a=j * 0.675)
for z in [0.025, 2.52]:
    box(-13.96, 0, 0.15, 4.8, steel, z, 0.12)
group("32 / Scale reference")


def ball(x, y, z, r, m):
    b.ops.mesh.primitive_uv_sphere_add(segments=24, ring_count=14, radius=1, location=(x, Y + y, z))
    o = b.context.object
    o.scale = r
    o.data.materials.append(m)
    g.objects.link(o)
    s.collection.objects.unlink(o)


ball(-11.7, 0, 0.906, (0.174, 0.272, 0.38), sea)
ball(-11.71, 0, 1.334, (0.16, 0.16, 0.183), ivory)
ball(-11.76, 0, 1.35, (0.144, 0.164, 0.1), ink)
for j in [-1, 1]:
    ball(-11.70, j * 0.165, 1.34, (0.076, 0.036, 0.086), red)
    ball(-11.7, j * 0.256, 1, (0.098, 0.093, 0.17), sea)
    ball(-11.88, j * 0.272, 0.9, (0.207, 0.085, 0.081), sea)
    ball(-11.97, j * 0.144, 0.63, (0.321, 0.116, 0.105), steel)
    ball(-12.2, j * 0.144, 0.37, (0.105, 0.101, 0.27), steel)
    box(-12.29, j * 0.144, 0.32, 0.18, ink, 0.025, 0.17)
group("34 / Review")
b.ops.object.light_add(type="AREA", location=(-10, 0, 2.57))
b.context.object.data.energy = 215
b.context.object.data.size = 4


def cam(n, x, y, z, target, lens):
    data = b.data.cameras.new(n)
    o = b.data.objects.new(n, data)
    g.objects.link(o)
    o.location = (x, y + Y, z)
    o.rotation_euler = (Vector(target) - Vector((x, y, z))).to_track_quat("-Z", "Y").to_euler()
    data.lens = lens
    data.clip_start = 0.04
    return o


group("35 / Watch window and gallery")
for x, y, w, d in [(-8.6, 2.7, 0.22, 1.8), (-7.9, 3.6, 1.2, 0.2)]:
    box(x, y, w, d, ochre, 0.85, 0.055)
    box(x, y, w, d, ivory, 2.16, 0.12)
box(-8.55, 3.54, 0.16, 0.16, steel, 0.88, 1.32)
for j in [-1, 1]:
    box(-8.24, j * 1.8, 0.22, 0.12, ochre, 1.4, 0.16)
    for x in [-7.86, -4.31, -3.12, 1.14, 2.75] if j > 0 else [-4.19, -3.01, -1.91, 2.75]:
        box(x, j * 3.505, 0.79, 0.045, mint, 0.16, 0.04)
for j in [-1, 1]:
    box(-1.23, j * 0.99, 0.16, 0.16, steel, 1.2, 0.49)
    box(-1.23, j * 0.99, 0.14, 0.14, mint, 1.69, 0.19)
ball(-6.72, 4.85, 0.91, (0.17, 0.27, 0.38), sea)
ball(-6.72, 4.85, 1.34, (0.16, 0.16, 0.18), ivory)
for j in [-1, 1]:
    ball(-6.72, 4.85 + j * 0.16, 1.34, (0.074, 0.038, 0.08), red)
pivot = b.data.objects.new("Swivel - rotate Z", None)
g.objects.link(pivot)
pivot.location = (-9.9, Y, 0)
b.context.view_layer.update()
for o in s.collection.children["10 / Watch chair"].objects:
    if o.location.z > 0.41:
        o.parent = pivot
        o.matrix_parent_inverse = pivot.matrix_world.inverted()
# Assemble the two decks at their actual elevations.
for o in list(s.objects):
    if o.parent or o.type in ("CAMERA", "LIGHT"):
        continue
    low = o.users_collection[0].name[:2] in ("02", "21", "22", "23")
    o.location += Vector((0, 7.2 if low else -4.2, -2.9 if low else 0))
Y = 0


def plaque(x, y, z, t, m=sea, h=0.17, a=0):
    w = max(len(t) * h * 0.75, h * 3)
    box(x, y, w, 0.045, m, z - h * 0.88, h * 1.76, "Enamel sign", a)
    o = tag(x + 0.028 * math.sin(a), y - 0.028 * math.cos(a), t, h, white, z)
    o.rotation_euler = (math.pi / 2, 0, a)


def light(x, y, z, power, tone=(1, 0.78, 0.55), size=2):
    data = b.data.lights.new("Area", "AREA")
    data.energy = power
    data.color = tone
    data.shape = "DISK"
    data.size = size
    o = b.data.objects.new("Wash", data)
    g.objects.link(o)
    o.location = (x, y, z)


def tube(a, b_, r, m):
    v = Vector(b_) - Vector(a)
    u = (Vector(a) + Vector(b_)) / 2
    me = b.data.meshes.new("Tube")
    n = 12
    me.from_pydata(
        [
            (r * math.cos(i * math.tau / n), r * math.sin(i * math.tau / n), k * v.length / 2)
            for k in [-1, 1]
            for i in range(n)
        ],
        [],
        [tuple(reversed(range(n))), tuple(range(n, 2 * n))]
        + [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)],
    )
    o = put(me, "Tube", *u, m)
    o.rotation_euler = v.to_track_quat("Z", "Y").to_euler()
    return o


def vent(x, y, z, m=ink):
    for i in range(5):
        box(x, y, 0.39, 0.035, m, z + 0.05 * i, 0.023)


group("14 / Main fittings")
# Rotating ladder cover shown stowed upright.
for x in [-1.06, -0.09]:
    box(x, -3.38, 0.06, 0.08, ochre, -2.9, 3.85)
    box(x, -3.05, 0.06, 1.03, ochre, 0.92, 0.06)
    box(x, -2.55, 0.06, 0.06, steel, 0, 0.94)
for i in range(10):
    box(-0.575, -3.38, 0.93, 0.084, ivory, -2.64 + i * 0.286, 0.065)
box(-0.575, -3.49, 1.12, 0.04, sea, 0, 1.03)
plaque(-0.57, -3.461, 0.65, "ENGINE", ink, 0.14, math.pi)
# Sliding access to the empty bay, clear of the ladder.
box(1.08, -3.6, 1.72, 0.2, ivory, 2.24, 0.55)
plaque(1.08, -3.48, 2.49, "REFIT", ink, 0.146, math.pi)
for x in [-1.25, 0.8, 2.7]:
    box(x, -6.22, 1.58, 0.21, ink, 0.48, 1.53)
    for z in [0.59, 1.22, 1.87]:
        box(x, -6.09, 1.5, 0.08, ochre, z, 0.06)
    for dx in [-0.61, 0.61]:
        box(x + dx, -6.1, 0.09, 0.12, steel, 0.28, 1.91)
for j in [-1, 1]:
    for x in [-11.9, -9.1, -4.86, -2.48, 2.88]:
        box(x, j * 3.48, 0.135, 0.17, ivory, 0, 2.79)
    for i in range(2):
        tube((-12, j * (3.15 + i * 0.16), 2.51), (4.35, j * (3.15 + i * 0.16), 2.51), 0.065, [red, steel][i])
    for x in [-11, -8, -5, -2, 1, 3.6]:
        box(x, j * 3.24, 0.105, 0.47, ink, 2.45, 0.35)
    for x in [-12.6, -11, -9.4, -7.8, -6.2, -4.6, -3, 2.88, 4.29]:
        box(x, j * 1.8, 0.019, 3.56, steel, 0.001, 0.004)
for x in [-11.8, -9.2]:
    for j in [-1, 1]:
        box(x, 3.46 * j, 0.46, 0.15, sea, 0.47, 1.41)
        for i in range(5):
            box(x, j * 3.374, 0.32, 0.02, ink, 1.41 + i * 0.06, 0.024)
for x, y, t, a in [(-3.74, 3.49, "02  GUNS", 0), (1.62, 3.49, "03  SCIENCE", 0), (-3.93, -3.49, "MESS", math.pi)]:
    plaque(x, y, 1.85, t, sea, 0.21, a)
# Gimbal and scope behind the glass.
for i in range(3):
    y = 4.24 + i * 0.60
    box(-8.13, y, 0.18, 0.588, steel, 1.1, 0.66)
    box(-8.025, y, 0.045, 0.51, ink, 1.14, 0.55)
    for k in range(4):
        box(-7.994, y - 0.16 + k * 0.096, 0.021, 0.046, mint, 1.22, 0.074 + 0.061 * ((i + k) % 4))
for j in [-1, 1]:
    tube((-7.52, 4.85 + j * 0.39, 1), (-7.43, 4.85 + j * 0.39, 1.32), 0.043, ink)
    ball(-7.43, 4.85 + j * 0.39, 1.32, (0.068, 0.068, 0.062), red)
for i in range(4):
    box(-6.86 + i * 0.91, 6.11, 0.81, 0.3, sea, 0.15, 1.95)
    vent(-6.86 + i * 0.91, 5.944, 1.64)
plaque(-5.92, 6.19, 2.34, "FIRE CONTROL", red, 0.164)
# Lab and sample pass-through.
for i in range(6):
    x = -1.88 + i * 0.41
    drum(x, 5.92, 1.31, 0.135, 0.078, ivory)
    drum(x, 5.92, 1.39, 0.09, 0.04, ink)
    box(x, 5.707, 0.2, 0.015, ivory, 1.07, 0.09)
for i in range(4):
    x = -1.55 + 1.23 * i
    box(x, 6.04, 1.16, 0.46, ivory, 1.91, 0.62)
    box(x, 5.8, 1.04, 0.027, sea, 2, 0.39)
    box(x, 5.77, 0.24, 0.04, steel, 2.035, 0.045)
    box(x, 5.81, 1.07, 0.085, mint, 1.897, 0.02)
    box(x, 5.54, 1.15, 0.08, cream, 0.1, 0.67)
    for z in [0.28, 0.56]:
        box(x, 5.485, 0.75, 0.035, steel, z, 0.058)
for x in [1.13, 2.12]:
    drum(x, 5.85, 0.99, 0.31, 0.13, ivory)
    drum(x, 5.85, 1.12, 0.258, 0.43, blue)
    drum(x, 5.85, 1.55, 0.293, 0.079, ink)
    for j in [-1, 1]:
        box(x + j * 0.195, 5.67, 0.035, 0.04, mint, 1.14, 0.38)
box(3.25, 4.76, 0.68, 1.35, sea, 1, 0.4)
box(3.36, 4.75, 0.12, 1.31, ivory, 1.36, 0.53)
box(3.28, 4.75, 0.06, 1.16, ink, 1.41, 0.38)
for i in range(11):
    box(3.236, 4.24 + i * 0.096, 0.023, 0.04, mint, 1.46, 0.08 + 0.18 * random.random())
plaque(-2.36, 4.73, 1.67, "FIELD LAB", sea, 0.18, math.pi / 2)
# The mess is the only room with a soft backrest.
for j in [-1, 1]:
    box(-5.7, -5 + j * 1.06, 2.4, 0.13, wood, 0.28, 0.82)
    for i in range(4):
        box(-6.59 + i * 0.59, -5 + j * 0.97, 0.56, 0.14, red, 0.52, 0.5)
for x, y in [(-5.24, -5.23), (-6.4, -4.8), (-7.8, -4.72)]:
    drum(x, y, 1.01, 0.09, 0.17, ivory)
    drum(x, y, 1.18, 0.075, 0.008, rubber)
box(-8.15, -5.53, 0.45, 1, sea, 1, 0.96)
box(-7.95, -5.53, 0.25, 0.82, ink, 1.19, 0.48)
box(-7.94, -5.53, 0.36, 0.93, sea, 1.65, 0.23)
for i in range(4):
    box(-7.75, -5.8 + i * 0.16, 0.04, 0.082, [red, mint, ochre, white][i], 1.73, 0.058)
plaque(-8.37, -5.26, 2.26, "HOT  /  HOTTER", red, 0.134, math.pi / 2)
for x in [-6.55, -4.88]:
    box(x, -6.29, 1.48, 0.095, ochre, 1.21, 1.04)
    box(x, -6.226, 1.31, 0.07, ink, 1.3, 0.86)
    box(x, -6.182, 1.21, 0.028, blue, 1.36, 0.72)
    for i in range(13):
        box(x + random.uniform(-0.54, 0.54), -6.159, 0.018, 0.015, white, 1.41 + random.random() * 0.59, 0.018)
for i in range(4):
    x = -7.3 + i * 1.26
    box(x, -3.62, 1.24, 0.16, steel, 2.28, 0.52)
group("24 / Cargo fittings")
for x in [6, 8.46]:
    for j in [-1, 1]:
        box(x + j * 0.716, -2.21, 0.09, 1.61, steel, -2.87, 1.03)
        box(x + j * 0.716, -2.21, 0.13, 1.61, ochre, -1.86, 0.06)
        box(x + j * 0.716, -1.34, 0.21, 0.22, steel, -2.9, 0.34)
        box(x + j * 0.716, -1.225, 0.135, 0.04, mint, -2.72, 0.074)
    plaque(x, -1.398, -2.39, "RB 0" + str(int(x / 2)), ink, 0.146, math.pi)
for j in [-1, 1]:
    tube((4.54, 2.34 + j * 1.205, 1.05), (10.03, 2.34 + j * 1.205, -1.85), 0.055, ochre)
    for i in range(5):
        box(4.62 + i * 1.33, 2.34 + j * 1.205, 0.09, 0.08, steel, -0.16 - i * 0.693, 1.24)
for i in range(16):
    box(4.93 + i * 0.337, 2.35, 0.027, 2.35, ink, -2.91 + 2.9 * (16 - i) / 17, 0.015)
box(4, 0, 0.21, 1.65, steel, -0.66, 0.39)
plaque(4.12, 0, -0.47, "ENGINE", red, 0.162, math.pi / 2)
for j in [-1, 1]:
    box(4.11, j * 0.845, 0.11, 0.094, ochre, -2.89, 2.19)
    box(4.17, j * 0.845, 0.022, 0.076, mint, -1.82, 0.59)
for i in range(5):
    x = 10.43 + i * 0.56
    box(x, -5.98, 0.532, 0.75, steel, -1.94, 1.24)
    box(x, -5.58, 0.49, 0.055, red if i == 2 else ivory, -2.78, 2.06)
    vent(x, -5.54, -1.14)
    box(x - 0.157, -5.515, 0.056, 0.049, ink, -2.1, 0.27)
    plaque(x, -5.53, -1.47, "0" + str(i + 1), sea, 0.106, math.pi)
plaque(11.55, -3.55, -0.53, "ARMORY", red, 0.17, math.pi)
box(11.56, -3.62, 1.79, 0.22, steel, -0.76, 0.47)
for x in [10.77, 12.35]:
    box(x, -3.53, 0.076, 0.08, ochre, -2.9, 2.18)
for x in [7.93, 9.86]:
    for y in [-5.79, -4.42]:
        box(x, y, 0.11, 0.09, ochre, -2.9, 2.22)
    box(x, -5.1, 0.13, 1.52, steel, -0.68, 0.39)
plaque(8, -5.1, -0.51, "EVA", ink, 0.159, math.pi / 2)
for x in [8.38, 9.23]:
    box(x, -6.28, 0.79, 0.34, sea, -2.79, 1.83)
    ball(x, -6.03, -1.45, (0.25, 0.21, 0.26), white)
    ball(x, -5.91, -1.46, (0.219, 0.14, 0.15), ink)
for y in [-0.95, 0.95]:
    tube((0.22, y, -2.34), (0.22, y, -0.58), 0.14, red)
for z, r, h, m in [
    (-1.42, 0.86, 0.15, steel),
    (-1.27, 0.69, 0.94, sea),
    (-0.33, 0.77, 0.15, ochre),
    (-0.18, 0.62, 0.26, ink),
    (0.08, 0.51, 0.23, mint),
    (0.31, 0.54, 0.08, steel),
]:
    drum(0.2, 0, z, r, h, m)
for i in range(12):
    a = i * math.pi / 6
    box(0.2 + 0.684 * math.cos(a), 0.684 * math.sin(a), 0.088, 0.11, mint if i % 3 else ivory, -1.28, 0.93, a=a)
for x in [-1.31, -0.52]:
    drum(x, 2.64, -1.93, 0.31, 0.62, sea)
    drum(x, 2.64, -1.31, 0.325, 0.097, ochre)
    tube((x, 2.64, -1.22), (x, 2.64, -0.53), 0.1, steel)
    tube((x, 2.64, -0.53), (x, 3.56, -0.53), 0.1, steel)
plaque(-0.89, 2.056, -2.27, "COOLANT", sea, 0.14)
for i in range(4):
    box(0.93 + 0.64 * i, -3.12, 0.56, 0.18, steel, -1.99, 1.35)
for i in range(3):
    tube((0.57, -2.88, -1.71 + i * 0.39), (3.27, -2.88, -1.71 + i * 0.39), 0.088, [red, ochre, sea][i])
# Landing ramp, 1.2 m drop
for i in range(24):
    x = 14.04 + i * 0.14
    z = -2.9 - (x - 14) * 0.355
    box(x, 0, 0.145, 2.9, steel if i % 4 else deck, z - 0.112, 0.12).rotation_euler.y = 0.341
    for j in [-1, 1]:
        box(x, j * 1.31, 0.141, 0.11, ochre, z, 0.028).rotation_euler.y = 0.341
group("25 / Hold structure")
for side in [-1, 1]:
    box(9.27, side * 3.61, 9.48, 0.21, steel, -0.296, 3.092)
    box(4.18, side * 3.61, 0.78, 0.21, cream, 0, 2.8)
    for x in [5.2, 7.6, 10.04, 13.19]:
        box(x, side * 3.46, 0.16, 0.14, ivory, -0.28, 3.08)
    for i in range(3):
        tube((4.25, side * 3.24, 1.82 + i * 0.22), (13.94, side * 3.24, 1.82 + i * 0.22), 0.085, [red, ochre, sea][i])
    for i in range(5):
        box(4.98 + i * 1.91, side * 3.43, 1.46, 0.06, lamp, 0.46, 0.09)
box(14, 0, 0.22, 7.22, steel, -0.29, 3.12)
box(14, 0, 0.225, 3.26, orange, -0.62, 0.34)
plaque(13.85, 0, 0.15, "RUSTBUCKET", sea, 0.32, -math.pi / 2)
box(4, 2.21, 0.2, 2.8, steel, -0.29, 0.32)
box(4, -2.21, 0.2, 2.8, steel, -0.29, 0.32)
# Cargo wall services outside the central path
for i in range(3):
    x = 10.72 + i * 0.87
    box(x, 3.36, 0.77, 0.34, sea, -2.85, 1.99)
    vent(x, 3.17, -1.38)
for x in [5.55, 6.38, 7.21]:
    box(x, -3.44, 0.71, 0.12, steel, -1.64, 1.21)
    box(x, -3.36, 0.58, 0.05, orange, -1.53, 0.94)
    vent(x, -3.321, -0.97)
plaque(6.36, -3.307, -1.24, "JB-1", ink, 0.118, math.pi)
drum(10.66, 3, -2.81, 0.16, 0.81, red)
drum(10.66, 3, -2, 0.103, 0.14, ink)
tube((10.66, 3, -1.86), (10.85, 3, -1.86), 0.046, ink)
group("41 / Shell")
H.build_exterior()
colors = {"hull": orange, "dark": ink, "accent": ochre, "repair": sea, "rib": ivory}
for part in H.PARTS:
    n = part["name"]
    if (
        not part["draw"]
        or n.startswith(("airlock", "foot_aft_p_strut", "foot_aft_p_sleeve"))
        or n.endswith("_mass")
        or "_outer_" in n
    ):
        continue
    roof = part.get("group") == "roof"
    if "verts" in part:
        vs = part["verts"]
        fs = part["faces"]
    else:
        vs = H.box_corners(part)
        fs = H.BOX_FACES
    if n == "keel":
        fs = [f for f in fs if not (max(vs[i][2] for i in f) >= 8 and min(vs[i][0] for i in f) < -3.7)]
    me = b.data.meshes.new(n)
    me.from_pydata([(z, x, y - 4.1) for x, y, z in vs], [], fs)
    ob = put(me, n, 0, 0, 0, colors.get(part["mat"], steel))
    if roof:
        ob["roof"] = True
    mod = ob.modifiers.new("Edge", "BEVEL")
    mod.width = 0.039
    mod.segments = 2
box(10.6, -4.6, 0.48, 0.48, ivory, -3.75, 0.58)
box(10.6, -4.6, 0.69, 0.69, orange, -3.54, 0.42)
box(10.49, -5.17, 5.78, 3.53, ink, -3.38, 0.21)
box(10.47, -6.7, 5.65, 0.22, orange, -3.24, 2.95)
box(10.47, -6.83, 5.56, 0.11, sea, -2.78, 0.42)
for x in [7.83, 10.02, 13.11]:
    box(x, -6.87, 0.18, 0.18, ink, -3.24, 2.96)
box(13.33, -5.11, 0.26, 3.33, orange, -3.21, 2.95)
box(13.17, -5.11, 0.51, 3.33, steel, -0.31, 0.32)
box(7.69, -5.1, 0.082, 1.46, ink, -2.87, 2.48)
box(7.61, -5.1, 0.1, 1.26, ochre, -2.78, 2.26)
plaque(7.55, -5.1, -1.2, "EVA", ink, 0.21, -math.pi / 2)
for j in [-1, 1]:
    box(-10.62, j * 3.82, 3.98, 0.24, orange, -0.31, 3.15)
    box(1.6, j * 6.68, 20.57, 0.43, orange, -0.33, 3.31)
    box(-8.65, j * 5.28, 0.22, 3.24, orange, -0.37, 3.45)
    box(7.92, j * 5.12, 8.14, 2.91, steel, -0.3, 3.18)
    box(11.96, j * 5.1, 0.18, 3.65, orange, -0.28, 3.21)
    for i in range(5):
        box(-8.79, j * 5.32, 0.086, 2.13, ink, 0.48 + i * 0.23, 0.127)
    for x in [-11.93, -10.55, -9.19]:
        box(x, j * 3.966, 1.19, 0.073, ink, 0.54, 1.52)
        box(x, j * 4.023, 1.02, 0.053, sea, 0.69, 1.23)
    for x in [-6.5, -4.87]:
        box(x, j * 6.938, 1.38, 0.106, ink, 0.76, 1.16)
        box(x, j * 6.998, 1.22, 0.026, blue, 0.86, 0.93)
    for i in range(42):
        x = random.uniform(-8.1, 10.7)
        box(
            x,
            j * 6.906,
            random.uniform(0.07, 0.39),
            0.014,
            random.choice([wood, ivory, red]),
            random.uniform(-0.04, 2.61),
            0.023,
        )
    box(-11.5, j * 3.96, 1.8, 0.09, ivory, -0.04, 0.31)
    box(2.33, j * 6.98, 5.82, 0.12, cream, 0.66, 1.43)
    plaque(2.33, j * 7.06, 1.4, "RUSTBUCKET", ink, 0.61, 0 if j < 0 else math.pi)
box(14.17, 0, 0.14, 7.23, orange, -0.29, 3.21)
for j in [-1, 1]:
    box(14.16, j * 2.56, 0.16, 2.06, orange, -2.9, 2.65)
# Nose glazing
glass = mat("Laminated", "2e7a91")
node = glass.node_tree.nodes.get("Principled BSDF")
node.inputs["Alpha"].default_value = 0.16
node.inputs["Roughness"].default_value = 0.12
box(-14.02, 0, 0.045, 4.87, glass, 0.052, 2.69)
for j in [-1, 1]:
    box(-13.25, j * 3, 1.98, 0.04, glass, 0.05, 2.68, a=j * 0.675)
    box(-13.25, j * 3, 2.04, 0.28, orange, 2.61, 0.21, a=j * 0.675)
    box(-13.25, j * 3, 2.04, 0.32, orange, -0.23, 0.29, a=j * 0.675)
    box(-14.15, j * 1.88, 0.26, 0.51, lamp, -0.43, 0.17)
box(-14.1, 0, 0.22, 4.97, orange, -0.29, 0.33)
box(-14.1, 0, 0.22, 4.97, orange, 2.61, 0.3)
group("42 / Roof")
for o in list(s.collection.children["41 / Shell"].objects):
    if o.get("roof"):
        g.objects.link(o)
        s.collection.children["41 / Shell"].objects.unlink(o)
box(2.77, 0, 22.82, 7.38, cream, 2.8, 0.21)
box(-10.58, 0, 3.86, 7.21, cream, 2.8, 0.21)
box(-13.28, 0, 1.66, 4.85, cream, 2.8, 0.21)
for j in [-1, 1]:
    box(-2.32, j * 5.16, 12.54, 3.24, cream, 2.8, 0.2)
    for x in [-11, -8, -5, -2, 1, 4, 7, 10, 13]:
        box(x, j * 1.94, 0.28, 2.9, steel, 2.68, 0.15)
        box(x, j * 1.97, 0.18, 1.68, lamp, 2.654, 0.04)
for x, y in [(-5.51, -4.97), (-6.15, 4.91), (0.54, 4.91), (0.54, -5.18)]:
    box(x, y, 2.94, 0.45, steel, 2.63, 0.18)
    box(x, y, 2.7, 0.25, lamp, 2.61, 0.04)
box(10.49, -5.01, 5.61, 3.23, steel, -0.29, 0.19)
group("51 / Practical lights")
for x, y in [
    (-11, 0.2),
    (-7, 0),
    (-4, 0),
    (0, 0),
    (3, 0),
    (-5.65, -4.9),
    (-6.3, 4.8),
    (0.6, 5),
    (0.7, -5),
    (7, 0),
    (11, 0),
]:
    light(x, y, 2.56, 290 if x < 4 else 650, (0.55, 0.85, 1) if y > 4 or abs(x) < 2 else (1, 0.77, 0.55), 2.7)
for x, y in [(8.91, -5.01), (11.46, -4.72), (-0.5, 2.12), (2.1, -1.56)]:
    light(x, y, -0.41, 148, (0.57, 0.87, 1) if x < 3 else (1, 0.72, 0.49), 1.5)
for x in [6, 9.67, 12.52]:
    light(x, 0, 0.18, 215, (1, 0.87, 0.68), 2.38)
group("60 / Apron")
box(0, 0, 1600, 1600, steel, -4.25, 0.15)
for i in range(-3, 4):
    box(7 * i, 0, 0.042, 105, ink, -4.1, 0.009)
    box(0, i * 7, 106, 0.04, ink, -4.1, 0.01)
for j in [-1, 1]:
    box(0, 13 * j, 38, 0.21, ochre, -4.08, 0.022)
    for i in range(16):
        box(-17.7 + i * 2.3, 13.6 * j, 1.5, 0.08, white, -4.08, 0.022)
    for i in range(4):
        box(-16.7 + i * 0.71, j * 3, 0.31, 3, ivory, -4.08, 0.02, a=j * 0.38)
# A second set of repairs on the roof. Keep them clear of the turret.
group("43 / Exterior service")
for j in [-1, 1]:
    for i in range(3):
        x = -6.75 + i * 3.4
        box(x, j * 5.14, 3.16, 1.81, orange if i != 1 else wood, 3.36, 0.117)
        for k in [-1, 1]:
            for l in [-1, 1]:
                drum(x + k * 1.41, j * 5.14 + l * 0.72, 3.477, 0.047, 0.035, ink)
    for i in range(7):
        box(-6.48 + i * 0.31, j * 5.07, 0.17, 1.18, ink, 3.487, 0.038)
    for k in range(2):
        y = j * (4.94 + k * 0.36)
        tube((2.36, y, 3.69), (9.14, y, 3.69), 0.132, ivory if k else sea)
        for x in [2.36, 9.14]:
            tube((x, y, 3.25), (x, y, 3.69), 0.149, steel)
    for x in [2.81, 4.82, 7.7]:
        box(x, j * 5.14, 0.19, 1.05, steel, 3.38, 0.51)
    for k in range(4):
        x = -8.19 + k * 0.69
        box(x, j * 2.68, 0.42, 0.41, ink, 4.06, 0.129)
    for x in [-7.76, -3.14, 1.31, 6.27, 9.35]:
        for i in range(4):
            box(x + 0.15 * i, j * 6.927, 0.067, 0.045, ink, 2.11, 0.39)
    for x in [-7.74, -2.86, 5.77]:
        box(x, j * 6.944, 0.23, 0.12, ivory, -0.16, 2.98)
        for z in [0, 1.9, 2.61]:
            box(x, j * 7.023, 0.16, 0.06, ink, z, 0.104)
    for i in range(6):
        box(5.61 + i * 0.24, j * 10, 0.11, 1.62, steel, 2.796, 0.17)
    for z in [-0.28, 0.14, 0.56, 0.98, 1.4, 1.82, 2.24]:
        box(-8.793, j * 4.09, 0.096, 0.25, ivory, z, 0.24)
box(-11.09, 0, 2.62, 2.99, ink, 3.465, 0.076)
for i in range(9):
    box(-12.25 + 0.289 * i, 0, 0.15, 2.68, sea, 3.541, 0.096)
for x in [-13.48, -12.41]:
    for j in [-1, 1]:
        box(x, j * 1.91, 0.354, 0.43, ochre, 3.244, 0.19)
for i in range(2):
    tube((4.04, 1.65 + i * 0.37, 4.32), (7.95, 1.65 + i * 0.37, 4.32), 0.131, steel)
for x in [4.06, 7.91]:
    box(x, 1.84, 0.45, 1.06, ink, 4.07, 0.48)
group("15 / Everyday use")
# Worn spots and replacement tiles in the traffic lanes.
for x, y in [(-7.03, -2.41), (-3.65, 2.54), (2.48, 1.89), (-9.67, 2.52)]:
    box(x, y, 0.67, 0.53, steel, 0.006, 0.013)
    for i in [-1, 1]:
        for j in [-1, 1]:
            drum(x + i * 0.28, y + j * 0.21, 0.019, 0.016, 0.01, ivory)
for i in range(178):
    x = random.uniform(-12, 4)
    y = random.choice([-1, 1]) * random.uniform(1.57, 2.88)
    if -1.2 < x < 0 and y < -2.45:
        continue
    box(
        x,
        y,
        random.uniform(0.03, 0.18),
        0.012,
        random.choice([cream, steel]),
        0.007,
        0.002,
        a=random.uniform(-0.5, 0.5),
    )
for i in range(7):
    x = -6.68 + i * 0.322
    box(x, -5, 0.009, 0.767, rubber, 0.972, 0.003)
for x, y in [(-6.4, -4.8), (-5.24, -5.23)]:
    drum(x, y, 0.971, 0.146, 0.032, steel)
    tube((x + 0.08, y, 1.03), (x + 0.149, y, 1.03), 0.016, ivory)
    tube((x + 0.149, y, 1.03), (x + 0.149, y, 1.142), 0.016, ivory)
    tube((x + 0.149, y, 1.142), (x + 0.08, y, 1.142), 0.016, ivory)
box(-5.12, -4.98, 0.16, 0.32, sea, 0.977, 0.025, a=0.25)
for i in range(4):
    box(-5.18 + i * 0.029, -4.97, 0.009, 0.17, white, 1.002, 0.003, a=0.25)
for i in range(3):
    x = -5.61 + 0.49 * i
    box(x, -5.97, 0.27, 0.031, orange, 0.72, 0.112, a=0.01)
for i in range(5):
    x = -7.88 + i * 0.24
    box(x, 1.99, 0.15, 0.19, ochre, 0.012, 0.012, a=0.38)
for j in [-1, 1]:
    for x in [-8.59, -8.16]:
        box(x, j * 1.72, 0.16, 0.14, steel, 0.01, 0.18)
    box(-8.54, j * 1.77, 0.24, 0.115, ivory, 0.17, 2.18)
# Clear the gunner's sightline by keeping the inner lintel short.
for o in g.objects:
    if o.location.z > 0.5 and o.location.y > 1.7 and abs(o.location.x + 8.54) < 0.01:
        o.hide_render = True
        o.hide_set(True)
for j in [-1, 1]:
    box(-12.79, j * 0.992, 0.23, 0.89, ink, 1.045, 0.34)
    for i in range(6):
        box(-12.668, j * (0.69 + 0.119 * i), 0.021, 0.072, mint if i < 4 else ochre, 1.115, 0.038 + 0.028 * (i % 4))
    tube((-12.33, j * 0.604, 0.97), (-12.13, j * 0.59, 1.25), 0.031, steel)
    ball(-12.13, j * 0.59, 1.25, (0.068, 0.057, 0.056), red)
    box(-12.68, j * 1.59, 0.93, 0.074, ochre, 0.23, 0.063)
for x in [-11.67, -10.89, -10.11]:
    for j in [-1, 1]:
        box(x, j * 3.481, 0.41, 0.04, ink, 1.92, 0.26)
        box(x, j * 3.45, 0.22, 0.027, lamp, 2.03, 0.06)
# An open service rack above the pilot's shoulders.
box(-12.03, 0, 0.64, 3.02, steel, 2.33, 0.47)
for j in range(9):
    box(-11.694, -1.2 + j * 0.3, 0.045, 0.25, ink, 2.41, 0.22)
    box(-11.66, -1.2 + j * 0.3, 0.032, 0.153, mint if j % 3 else ochre, 2.48, 0.046)
plaque(-8.025, 0, 2.47, "01   /   BRIDGE", ink, 0.17, math.pi / 2)
group("26 / Kits")
# One open equipment locker beside the personal lockers.
box(12.87, -4.57, 0.31, 1.22, steel, -2.87, 2.33)
for z in [-2.8, -2.12, -1.51, -0.86]:
    box(12.61, -4.57, 0.48, 1.26, ochre, z, 0.058)
for j in range(3):
    for i in range(2):
        y = -4.85 + 0.55 * i
        box(12.59, y, 0.39, 0.47, sea if j != 1 else red, -2.71 + j * 0.635, 0.38)
        box(12.372, y, 0.047, 0.28, ink, -2.57 + j * 0.635, 0.102)
        box(12.344, y, 0.017, 0.15, ivory, -2.543 + j * 0.635, 0.051)
for j in [-1, 1]:
    box(9.96, -5.1 + j * 0.698, 0.135, 0.088, ivory, -2.9, 2.21)
    box(9.881, -5.1 + j * 0.698, 0.03, 0.046, mint, -1.94, 0.55)
for i in range(5):
    box(10.82 + i * 0.345, -3.53, 0.19, 0.092, ochre, -2.895, 0.022, a=0.32)
for x in [6, 8.46]:
    for y in [-1.6, -2.8]:
        box(x, y, 1.59, 0.085, ink, -1.926, 0.055)
    for j in [-1, 1]:
        box(x + j * 0.72, -2.19, 0.08, 1.16, steel, -1.804, 0.022)
for x in [5.2, 8.6, 12.5]:
    for j in [-1, 1]:
        for i in range(4):
            box(x + i * 0.19, j * 0.79, 0.082, 0.19, ochre, -2.895, 0.016, a=j * 0.48)
for i in range(10):
    box(12.75 + i * 0.115, 0.54, 0.042, 0.45, steel, -2.887, 0.013)
plaque(12.02, -3.421, -0.472, "04   /   KIT", ink, 0.14, math.pi)
for i in range(4):
    box(1.79 + i * 0.51, -2.42, 0.4, 0.09, ink, -2.72, 0.56)
    box(1.79 + i * 0.51, -2.36, 0.17, 0.06, mint, -2.33, 0.068)
plaque(-1.9, 0, -1.01, "CORE  7", ink, 0.167, math.pi / 2)
group("27 / Wing ends")
for j in [-1, 1]:
    box(3.98, j * 5.21, 0.31, 3.11, orange, -0.28, 3.04)
# Mild paint variation at a consistent world scale.
for m in [orange, ivory, steel, cream, deck, red, sea, wood]:
    nt = m.node_tree
    shader = nt.nodes.get("Principled BSDF")
    col = m.diffuse_color[:]
    noise = nt.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 5.2
    noise.inputs["Detail"].default_value = 4
    coords = nt.nodes.new("ShaderNodeTexCoord")
    nt.links.new(coords.outputs["Object"], noise.inputs["Vector"])
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    for e, k, f in zip(ramp.color_ramp.elements, [0.29, 0.69], [0.65, 1.045]):
        e.position = k
        e.color = tuple(min(1, c * f) for c in col[:3]) + (1,)
    nt.links.new(noise.outputs["Fac"], ramp.inputs[0])
    nt.links.new(ramp.outputs[0], shader.inputs["Base Color"])
    shader.inputs["Roughness"].default_value = 0.56
group("70 / Views")
views = {}


def view(name, loc, aim, lens=20, scale=None):
    o = cam(name, *loc, aim, lens)
    views[name] = o
    if scale:
        o.data.type = "ORTHO"
        o.data.ortho_scale = scale


view("Arrival", (-33, -40, 18), (0.1, 0, 0.18), 46)
view("Bridge", (-8.01, -1.52, 1.65), (-10.72, 0.53, 1.24), 16)
view("Mess", (-3.09, -3.94, 1.61), (-6.61, -5.22, 1.21), 19)
view("Lab", (-2.1, 3.92, 1.63), (1.37, 5.31, 1.21), 18)
view("Armory", (9.46, -4.85, -1.31), (11.89, -5.08, -1.56), 16)
view("Guns", (-4.83, 3.99, 1.61), (-7.54, 4.98, 1.23), 19)
view("Cargo", (15.51, 0.34, -1.76), (6.4, 0, -0.74), 19)
view("Heart", (3.58, 0.28, -1.3), (-0.19, 0.06, -1.58), 17)
view("Gallery", (-5.08, -0.44, 1.63), (0.52, 0.13, 0.72), 20)
view("Upper", (-4.7, 0, 38), (-4.7, 0, 0), 28, 24)
view("Lower", (7.66, -1.43, 32), (7.66, -1.43, -2.35), 30, 23.5)
view("Cutaway", (-14, -32, 31), (0, 0, 0), 24, 38)
view("Captain", (-9.945, 0, 1.94), (-13.9, 0, 1.33), 18)
view("Reserve", (0.84, -2.94, 1.64), (0.36, -5.75, 1.03), 17)
view("Ramp", (24, -8, 1.53), (10.48, -0.57, -0.49), 25)
view("Passage", (-2.23, 0.13, 1.57), (-8.23, 0.1, 1.26), 18)
view("Stair", (3.8, 2.17, 1.64), (10.88, 0.9, -1.45), 18)
view("Chair", (-11.41, -2.94, 2.28), (-9.91, 0.11, 1.08), 33)
group("16 / Shared chart")
for z, r, h, m in [
    (0, 0.65, 0.06, steel),
    (0.06, 0.45, 0.12, ochre),
    (0.18, 0.36, 0.61, sea),
    (0.79, 0.93, 0.09, ink),
    (0.88, 0.94, 0.068, wood),
    (0.948, 0.846, 0.022, ivory),
    (0.97, 0.791, 0.014, ink),
]:
    drum(-5.18, 0, z, r, h, m)
for i in range(-4, 5):
    extent = 2 * math.sqrt(0.73**2 - (i * 0.15) ** 2)
    for j in range(2):
        box(
            -5.18 + i * 0.15 * j,
            i * 0.15 * (1 - j),
            0.008 if j else extent,
            extent if j else 0.008,
            sea,
            0.985,
            0.003,
        )
for i in range(13):
    a = i * 0.062
    box(-5.62 + a, -0.38 + 0.67 * a, 0.041, 0.02, ochre, 0.99, 0.009, a=0.59)
for x, y, r, m in [
    (-5.61, -0.38, 0.083, mint),
    (-4.86, 0.14, 0.094, ochre),
    (-5.27, 0.45, 0.071, red),
    (-5.1, -0.33, 0.05, white),
]:
    drum(x, y, 0.99, r, 0.055, m)
for x, y, t in [(-5.48, -0.54, "DRIP ROCK"), (-4.84, 0.298, "RIDGE")]:
    tag(x, y, t, 0.064, ivory, 1)
for i in range(8):
    a = i * math.pi / 4
    drum(-5.18 + 0.898 * math.cos(a), 0.898 * math.sin(a), 0.948, 0.021, 0.013, steel)
for j in [-1, 1]:
    box(-5.18, j * 0.59, 0.49, 0.04, ink, 0.026, 0.072)
for i in range(3):
    x = -6.51 + i * 1.335
    box(x, 0, 0.034, 1.64, steel, 2.696, 0.102)
view("Chart", (-7.68, -1.57, 1.64), (-4.52, 0.35, 0.86), 21)
view("Lookout", (-9.87, 0, 1.94), (-4.7, 0, 1.34), 21)
view("Squad", (-8.04, -1.28, 1.74), (-6.49, 3.7, 1.18), 18)
# Deck sections are prepared as independent cameras with a clear overhead view.
s.camera = views["Arrival"]
s.render.resolution_x = 1440
s.render.resolution_y = 918
s.cycles.samples = 6
s.cycles.max_bounces = 5
for a in b.context.screen.areas:
    if a.type == "VIEW_3D":
        a.spaces.active.region_3d.view_perspective = "CAMERA"
        a.spaces.active.shading.color_type = "MATERIAL"
        a.spaces.active.overlay.show_overlays = False
b.data.texts.new("01 - Walkthrough").write("""RUSTBUCKET    /    THE WATCH    /    SPATIAL PROPOSAL
Metres. Bow -X, starboard +Y. Deck heights 0 and -2.90 m. In the Outliner, select a camera under 70 / Views, Ctrl Numpad 0, F12.
On foot: Ramp > Cargo > Stair > Gallery > Chart > Bridge. Then Guns > Lab > Mess > Reserve. Below, try Armory and Heart.
Captain is the seated view. Rotate Swivel - rotate Z to turn the chair. Lookout assumes a half turn. Both crew figures are scale markers.
Design rationale
The raised chair keeps the pilot in sight and the low chart leaves the centre open above waist level. Group decisions can happen away from the helm. Both lanes bypass the chart. The starboard stair carries the normal traffic. The port ladder is for a quick trip to the machinery without cargo. Leave the marked bay clear for refits.
The ramp carries cases. The pressure lock and personal lockers sit on the port side. Aft port gear stops below this module. The model shows an open inner hatch and closed outer door. The exterior borrows the roof, keel, turret, legs and nacelles from the project's starter_ship layout.
Concept geometry. Test hull clearances, sightlines with crew avatars, turning and carrying space, ventilation, pressure seals and ground contacts before integration. No game logic, animations or collisions.
""")
s = b.context.scene
s.name = "01  Rustbucket"
cams = {o.name: o for o in s.objects if o.type == "CAMERA"}


def markers(sc, names):
    sc.frame_start = 1
    sc.frame_end = len(names) * 20
    for i, n in enumerate(names):
        m = sc.timeline_markers.new(n, frame=i * 20 + 1)
        m.camera = cams[n]
    sc.camera = cams[names[0]]
    sc.frame_set(1)


tour = [
    "Arrival",
    "Ramp",
    "Cargo",
    "Armory",
    "Stair",
    "Chart",
    "Bridge",
    "Chair",
    "Captain",
    "Guns",
    "Lab",
    "Mess",
    "Reserve",
    "Heart",
]
markers(s, tour)
for title, allowed, views in [
    ("02  Open hull", lambda n: n not in ["42", "43", "60"], ["Cutaway", "Upper"]),
    ("03  Lower deck", lambda n: n in ["02", "21", "22", "23", "24", "25", "26", "51", "70"], ["Lower"]),
]:
    d = b.data.scenes.new(title)
    d.world = s.world
    d.render.engine = "CYCLES"
    d.cycles.samples = 8
    d.cycles.use_denoising = True
    d.view_settings.look = s.view_settings.look
    d.render.resolution_x = 1440
    d.render.resolution_y = 918
    for col in s.collection.children:
        if allowed(col.name[:2]):
            d.collection.children.link(col)
    for o in s.collection.objects:
        if o.type == "LIGHT":
            d.collection.objects.link(o)
    markers(d, views)
note = b.data.texts.get("01 - Walkthrough")
original = note.as_string()
note.clear()
note.write(
    """RUSTBUCKET    /    03    /    THE WATCH
Switch scenes at the top right. All three scenes share editable parts.
01 Rustbucket   /   Use the timeline for the tour. Each camera holds for 20 frames.
02 Open hull    /   Frame 1 cutaway, frame 21 upper plan.
03 Lower deck   /   Cargo and service spaces.
Use F12 for lighting. The viewport is a solid modelling view.
To reproduce Watch-Lookout turn the chair pivot 180 degrees.

"""
    + "\n".join(f"{i * 20 + 1:03}   {n}" for i, n in enumerate(tour))
    + "\n\n"
    + original
)
for screen in b.data.screens:
    for a in screen.areas:
        if a.type == "TEXT_EDITOR":
            a.spaces.active.text = note
        if a.type == "VIEW_3D":
            v = a.spaces.active
            v.region_3d.view_perspective = "CAMERA"
            v.region_3d.view_camera_zoom = 8
            v.overlay.show_overlays = False
            v.shading.color_type = "MATERIAL"
            v.shading.show_cavity = True
for scene in b.data.scenes:
    scene.render.filepath = "//views/" + scene.name
group("17 / Command and receiver")
b.data.scenes["02  Open hull"].collection.children.link(g)
import json

theme = json.loads((ROOT / "content/ui/displays.json").read_text())


def material(k):
    m = b.data.materials.new(k)
    m.use_nodes = True
    rgb = bytes.fromhex(theme["colours"][k][1:])
    m.diffuse_color = tuple((v / 255) ** 2.2 for v in rgb) + (1,)
    n = m.node_tree.nodes.get("Principled BSDF")
    n.inputs["Base Color"].default_value = m.diffuse_color
    n.inputs["Roughness"].default_value = 0.26
    return m


idle = material("screen_idle")
rim = material("bezel")


def display(name, tier, loc, w, az, tilt):
    px, py = {"S": (320, 240), "M": (640, 400), "L": (1280, 720)}[tier]
    h = w * py / px
    frame = Matrix.Translation(loc) @ Matrix.Rotation(az, 4, "Z") @ Matrix.Rotation(-tilt, 4, "X")

    def casing(x, y, z, dx, dy, dz, m):
        o = box(x, y, dx, dy, m, z - dz / 2, dz, name + " housing")
        o.matrix_world = frame @ Matrix.Translation((x, y, z))

    casing(0, 0.087, 0, w + 0.105, 0.095, h + 0.114, sea)
    casing(0, 0.036, 0, w + 0.066, 0.068, h + 0.072, rim)
    for j in [-1, 1]:
        casing(j * (w / 2 + 0.041), 0.039, 0, 0.026, 0.077, h + 0.043, ivory)
        for k in [-1, 1]:
            casing(j * (w / 2 + 0.017), 0.0005, k * (h / 2 + 0.017), 0.009, 0.006, 0.009, deck)
    mesh = b.data.meshes.new(name + " screen")
    mesh.from_pydata(
        [(-w / 2, 0, -h / 2), (w / 2, 0, -h / 2), (w / 2, 0, h / 2), (-w / 2, 0, h / 2)], [], [(0, 1, 2, 3)]
    )
    uv = mesh.uv_layers.new()
    for i, t in enumerate([(0, 0), (1, 0), (1, 1), (0, 1)]):
        uv.data[i].uv = t
    o = put(mesh, "screen_" + name, 0, 0, 0, idle)
    o.matrix_world = frame
    o["canvas"] = [px, py]
    o["study_only"] = True


# Unlink earlier illustrative screen contents from the new study only.
for o in list(s.objects):
    x, y, z = o.location
    col = o.users_collection[0].name[:2]
    if (
        col == "16"
        and z > 0.982
        and z < 1.1
        and math.hypot(x + 5.18, y) < 0.82
        or col == "14"
        and -8.3 < x < -7.91
        and 3.82 < y < 5.39
        and 1.1 < z < 1.9
        or col == "11"
        and -8 < x < -7.7
        and z > 1
        or col == "15"
        and -12.91 < x < -12.6
        and abs(y) < 1.52
        and 1 < z < 1.5
        or col == "01"
        and x < -12.5
        and o.data
        and o.type == "MESH"
        and o.data.materials[0] == mint
        or col == "10"
        and o.name.startswith("Plate")
        and -12.66 < x < -12.64
        or col == "14"
        and 3.2 < x < 3.4
        and y > 4.09
        and 1.35 < z < 1.95
    ):
        for old in list(o.users_collection):
            old.objects.unlink(o)
# Command remains on a stand when the chair is turned or abandoned.
for x in [-10.32, -9.55]:
    box(x, 1.16, 0.1, 0.23, steel, 0, 1.37)
    box(x, 1.16, 0.28, 0.39, ink, 0, 0.06)
    box(x, 1.16, 0.132, 0.25, ochre, 1.05, 0.061)
box(-9.935, 1.12, 1.08, 0.32, steel, 1.176, 0.086)
display("command", "L", (-9.94, 0.965, 1.544), 0.93, 0, 0.27)
# Blank panes face the person standing at each station.
box(-12.14, -2.36, 0.32, 0.52, steel, 0, 0.944)
box(-12.14, -2.36, 0.67, 1.29, sea, 0.91, 0.104)
display("receiver", "L", (-12.224, -2.36, 1.199), 0.825, math.pi / 2, 0.52)
for j in [-1, 1]:
    y = -2.36 + j * 0.545
    tube((-12.028, y, 1.02), (-12.028, y, 1.13), 0.066, ink)
    box(-12.028, y, 0.086, 0.012, ivory, 1.13, 0.006)
    display("helm_" + str(j), "M", (-12.695, j * 0.99, 1.165), 0.55, math.pi / 2, 0.51)
display("tactical", "L", (-7.995, 4.85, 1.36), 1.02, math.pi / 2, 0.13)
box(-8.12, 4.85, 0.13, 0.15, steel, 0.968, 0.35)
display("lab", "M", (3.184, 4.752, 1.594), 0.673, -math.pi / 2, 0.19)
box(3.349, 4.75, 0.12, 0.154, ivory, 0.95, 0.73)
box(3.267, 4.75, 0.52, 0.58, sea, 0.981, 0.08)
# The display is separate from the sample cradle.
for x in [-1.08, -0.53]:
    tube((x, 5.881, 0.971), (x, 5.881, 1.033), 0.18, steel)
    tube((x, 5.881, 1.033), (x, 5.881, 1.047), 0.136, rim)
group("28 / Service cabinet")
for n in ["02  Open hull", "03  Lower deck"]:
    b.data.scenes[n].collection.children.link(g)
box(3.82, -1.839, 0.12, 1.54, steel, -2.68, 1.83)
for y in [-2.599, -1.079]:
    box(3.619, y, 0.506, 0.069, sea, -2.68, 1.83)
for z in [-2.67, -2.145, -1.059]:
    box(3.619, -1.839, 0.506, 1.57, sea, z, 0.068)
plaque(3.38, -1.839, -0.944, "GAS   /   07", ink, 0.119, -math.pi / 2)
for i in range(4):
    y = -2.397 + i * 0.374
    box(3.552, y, 0.338, 0.342, rim, -2.082, 0.052)
    for z in [-1.85, -1.415]:
        for j in [-1, 1]:
            box(3.575, y + j * 0.144, 0.31, 0.036, steel, z, 0.054)
        box(3.402, y, 0.312, 0.032, ochre, z, 0.053, a=math.pi / 2)
        box(3.369, y - 0.085, 0.049, 0.072, ivory, z - 0.014, 0.083)
    if i == 2:
        continue
    for z, r, h, m in [
        (-2.032, 0.123, 0.682, red),
        (-1.35, 0.101, 0.046, steel),
        (-1.304, 0.061, 0.05, ivory),
        (-1.254, 0.027, 0.085, steel),
        (-1.169, 0.068, 0.025, ochre),
        (-1.658, 0.124, 0.063, white),
    ]:
        tube((3.553, y, z), (3.553, y, z + h), r, m)
for y in [-2.206, -1.478]:
    box(3.562, y, 0.382, 0.69, ivory, -2.595, 0.406)
    box(3.336, y, 0.071, 0.31, steel, -2.39, 0.066)
for fitting in g.objects:
    fitting.location.y += 0.267
# Keep equipment optional while retaining both rooms.
group("81 / Refit equipment")
for n in ["02  Open hull", "03  Lower deck"]:
    b.data.scenes[n].collection.children.link(g)
for o in list(s.objects):
    x, y, z = o.location
    if o.type != "MESH" or o.parent:
        continue
    lab = (-1.36 < x < 2.7 and 5.6 < y < 6.12 and 1.055 < z < 1.8) or (
        3.21 < x < 3.3 and 4.7 < y < 4.8 and 1.19 < z < 1.21
    )
    kit = 12.3 < x < 12.64 and -5.18 < y < -4 and -2.11 < z < -0.96 and o.dimensions.y < 0.6
    if lab or kit:
        for old in list(o.users_collection):
            old.objects.unlink(o)
        g.objects.link(o)
g.hide_render = True
g.hide_viewport = True
group("71 / Crew views")
shots = [
    cam("Command", -9.94, -0.104, 1.941, (-10.02, 1.12, 1.51), 26),
    cam("Receiver", -10.79, -2.59, 1.69, (-12.25, -2.26, 1.13), 26),
    cam("Repairs", 1.81, -1.51, -1.28, (3.48, -1.82, -1.79), 24),
    s.objects["Lab"],
    s.objects["Armory"],
]
s.frame_end = 340
for i, o in enumerate(shots[:3]):
    s.timeline_markers.new(o.name, frame=281 + i * 20).camera = o
note = b.data.texts.new("00 - Hardware only")
note.write("""Hardware review / no UI proposed
281 Command   301 Receiver   321 Service cabinet
Use the existing EXO-1 display interaction. The UV planes named screen_* are blank, with canvas metadata only. No active interface, game hooks or final dimensions.
Command: consider navigation, hails and a spatial ship overview on the display. Compare two deck plans against a sectioned 3D model in a separate cursor prototype. Show unaffected access routes and keep warnings from the other deck available. The swivel and a tactile radio key stay physical.
Receiver: try direct tuning by hand. Compare traces, bearings and scan history in the focused interface. Test enlarged focus vs. panel view before deciding on full screen. The bench has removable sample positions. Results belong on the display.
Cabinet: sample fit only. Retainers, cartridges and drawers should be graspable. A missing cartridge remains visible. Capacity is undecided.
See the private concept repository for reference material. Render the current cameras to inspect the study.
""")
s.frame_set(1)
target = ROOT / "build/rustbucket/refit/Rustbucket-Devices.blend"
target.parent.mkdir(parents=True, exist_ok=True)
b.ops.wm.save_as_mainfile(filepath=str(target), compress=True)
