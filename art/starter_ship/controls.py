"""The service space's controls (#393, greybox): start stand, guarded SCRAM, coolant pump and junction
box JB-1, one model and one build function each so they can be refined one by one. Shapes after
art/physical_controls; every control has its own grip, so they differ by silhouette alone.

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/controls.py -- --out content/ship/starter_trial

Writes <out>/start_stand.glb, scram.glb, coolant_pump.glb, junction_box_1.glb. Frame: metres, Blender
Z up, front -Y (glTF +Z), origin on the floor under the model (junction box: on the wall at floor
height under its centre). Moving parts have their origin at their pivot; lamps have their own
material, dark until the game lights them. The junction box keeps art/ship/junction_box.md's node
names and hinge logic; its `dent` node is shown only while damaged.
"""
import argparse
import math
import os
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import interior  # noqa: E402  (sign lettering)
import reactor as K  # noqa: E402  (mesh helpers and the reactor's palette)

ROOT = HERE.parents[1]
R = K.R
Mesh, frame, material, fresh_collection = K.Mesh, K.frame, K.material, K.fresh_collection
tube, bolt = K.tube, K.bolt
DARK, STEEL, CREAM, YELLOW, RED, TEAL = K.DARK, K.STEEL, K.CREAM, K.YELLOW, K.RED, K.TEAL

R.MATERIALS.update({
    'starter_ctl_green': ('3f9a54', 0.55, 0.15, 0.0, 1.0),
    'starter_ctl_blue': ('3f7fa8', 0.55, 0.2, 0.0, 1.0),
    'starter_ctl_case': ('7d8a91', 0.55, 0.35, 0.0, 1.0),
    'starter_ctl_rubber': ('17191c', 0.9, 0.0, 0.0, 1.0),
    'starter_ctl_lens': ('a9dfb4', 0.25, 0.0, 0.25, 1.0),     # an unlit green lens, still a lens
})
GREEN, BLUE, CASE, RUBBER = 'starter_ctl_green', 'starter_ctl_blue', 'starter_ctl_case', 'starter_ctl_rubber'
TRIANGLE_BUDGET = {'start_stand': 3000, 'scram': 2200, 'coolant_pump': 3000, 'junction_box_1': 3500}

# The junction box's damaged state, offsets from the exported (healthy) pose (as reactor.STATES).
DAMAGED = {'pose': {'door': {'ry': -38.0}, 'toggle_2': {'rx': -20.0}},
           'glow': {'lamp_fault': ((1.0, 0.08, 0.03), 8.0), 'lamp_group_1': ((0.16, 0.22, 0.25), 0.0)}}


def lettering(mesh, mat, text, h, m):
    """Flat letters in a frame's x-z plane, readable from -Y."""
    for poly in interior.text_polys(text, h):
        K.solid(mesh, mat, [(x, 0.0, y) for x, y in poly], [tuple(range(len(poly)))], m)


def desk(mesh, mat, x0, x1, front, back):
    """A cabinet with a sloped top from `front` (y, z) to `back` (y, z)."""
    (y0, z0), (y1, z1) = front, back
    mesh.extrude_x(mat, [(y1, 0.0), (y0 + 0.03, 0.0), (y0, z0), (y1, z1)], x0, x1)


def on_slope(front, back, x, t):
    """A frame on the sloped top at (x, fraction from the front edge): local -Y out of the slope."""
    (y0, z0), (y1, z1) = front, back
    rx = -(90.0 - math.degrees(math.atan2(z1 - z0, y1 - y0)))
    return frame((x, y0 + (y1 - y0) * t, z0 + (z1 - z0) * t), rx=rx)


# ---------------------------------------------------------------- start stand

def build_start_stand(coll):
    front, back = (-0.26, 0.92), (0.16, 1.14)
    b = Mesh()
    desk(b, GREEN, -0.40, 0.44, front, back)
    b.box(DARK, (0.90, 0.50, 0.09), (0.02, -0.05, 0.045))
    b.box(CREAM, (0.62, 0.02, 0.22), (0.05, -0.252, 0.55))
    lettering(b, DARK, 'START', 0.13, frame((0.05, -0.264, 0.55)))
    b.box(YELLOW, (0.86, 0.035, 0.035), (0.02, -0.268, 0.905))
    # The prime column, on the port side so it never covers the core: five fat segments.
    b.box(GREEN, (0.24, 0.20, 2.02), (-0.34, 0.13, 1.01))
    b.box(DARK, (0.19, 0.03, 0.86), (-0.34, 0.022, 1.60))
    b.cyl(CREAM, 0.145, 0.07, (-0.34, 0.13, 2.05), seg=8)
    b.cyl(GREEN, 0.09, 0.08, (-0.34, 0.13, 2.12), seg=8)
    for i in range(5):
        name = f'lamp_prime_{i + 1}'
        material(name, 'starter_ctl_lens')
        b.box(CREAM, (0.185, 0.02, 0.145), (-0.34, 0.012, 1.27 + i * 0.163))
        seg = Mesh()
        seg.box(name, (0.14, 0.055, 0.10), (0, 0, 0))
        seg.finish(name, coll, Matrix.Translation((-0.34, 0.0, 1.27 + i * 0.163)))

    # Three fat bat toggles along the front of the slope.
    for i in range(3):
        f = on_slope(front, back, -0.11 + i * 0.13, 0.26)
        b.box(DARK, (0.09, 0.012, 0.12), (0, -0.004, 0), m=f)
        t = Mesh()
        t.cyl(STEEL, 0.020, 0.11, (0, -0.055, 0), axis='Y', seg=8)
        t.cyl(CREAM, 0.033, 0.055, (0, -0.115, 0), axis='Y', seg=10)
        # Rest pose OFF: tipped toward the player.
        t.finish(f'toggle_boot_{i + 1}', coll, f @ Matrix.Rotation(math.radians(25), 4, 'X'))
    # The start lever: a long arm with a big ball, in a gate with three detents.
    f = on_slope(front, back, 0.33, 0.58)
    for x in (-0.045, 0.045):
        b.box(DARK, (0.035, 0.05, 0.36), (x, -0.02, 0), m=f)
    for k, word in ((1, 'OFF'), (0, 'PRIME'), (-1, 'RUN')):
        b.box(STEEL, (0.02, 0.06, 0.02), (-0.075, -0.02, k * 0.13), m=f)
        lettering(b, CREAM, word, 0.032, f @ Matrix.Translation((-0.145, -0.004, k * 0.10)))
    lv = Mesh()
    lv.cyl(STEEL, 0.042, 0.08, (0, 0, 0), axis='X', seg=10)
    lv.box(STEEL, (0.04, 0.34, 0.04), (0, -0.17, 0))
    # Cream with a black band: red means SCRAM.
    lv.revolve(CREAM, [(0.0, -0.085), (0.06, -0.06), (0.085, 0.0), (0.06, 0.06), (0.0, 0.085)], seg=12, centre=(0, -0.38, 0))
    lv.cyl(RUBBER, 0.089, 0.045, (0, -0.38, 0), seg=12)
    lv.finish('lever_start', coll, f @ Matrix.Rotation(math.radians(-35.0), 4, 'X'))
    b.finish('start_stand_body', coll)


# ---------------------------------------------------------------- SCRAM

def build_scram(coll):
    b = Mesh()
    b.box(DARK, (0.48, 0.44, 0.07), (0, 0, 0.035))
    b.box(YELLOW, (0.34, 0.32, 0.86), (0, 0, 0.49))
    # Hazard stripes on the pedestal's front.
    for k in range(4):
        z = 0.14 + k * 0.17
        K.solid(b, DARK, [(x, y, zz) for y in (-0.172, -0.150) for x, zz in ((-0.17, z), (0.17, z + 0.11), (0.17, z + 0.18), (-0.17, z + 0.07))],
                [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    b.box(DARK, (0.46, 0.42, 0.09), (0, 0, 0.955))
    b.cyl(YELLOW, 0.185, 0.03, (0, 0, 1.012), seg=16)
    b.box(CREAM, (0.30, 0.02, 0.10), (0, -0.216, 0.955))
    lettering(b, RED, 'STOP', 0.062, frame((0, -0.228, 0.955)))
    b.finish('scram_body', coll)

    # The fat mushroom; pressed it sinks along its local -Y (glTF) by 4 cm.
    btn = Mesh()
    btn.cyl(STEEL, 0.085, 0.05, (0, 0, 0.025), seg=14)
    btn.revolve(RED, [(0.09, 0.045), (0.150, 0.06), (0.150, 0.095), (0.11, 0.135), (0.0, 0.150)], seg=16)
    btn.finish('button_scram', coll, Matrix.Translation((0, 0, 1.02)))
    # A yellow cage over it, hinged along the back edge; open -110 degrees about its x.
    cov = Mesh()
    hinge = (0.0, 0.19, 1.04)
    for x in (-0.175, 0.175):
        tube(cov, YELLOW, [(x, 0.0, 0.0), (x, -0.02, 0.17), (x, -0.12, 0.20), (x, -0.32, 0.19), (x, -0.38, 0.0)], 0.017, n=6)
    for y, z in ((-0.02, 0.17), (-0.19, 0.198), (-0.32, 0.19), (-0.38, 0.015)):
        cov.cyl(YELLOW, 0.017, 0.39, (0, y, z), axis='X', seg=6)
    cov.cyl(STEEL, 0.022, 0.40, (0, 0, 0), axis='X', seg=8)
    cov.finish('cover_scram', coll, Matrix.Translation(hinge))


# ---------------------------------------------------------------- coolant pump

def pump_local(p):
    """A ship-frame point in the pump model's frame."""
    return Vector((p[0] - H.PUMP_AT[0], -(p[2] - H.PUMP_AT[2]), p[1] - H.PUMP_AT[1]))


def build_coolant_pump(coll):
    b = Mesh()
    b.box(DARK, (0.84, 0.60, 0.10), (0, 0, 0.05))
    b.box(BLUE, (0.74, 0.48, 0.62), (0, 0.02, 0.40))
    # A motor drum lying on top: the pump's round back against the reactor's octagons.
    b.cyl(BLUE, 0.22, 0.66, (0, 0.07, 0.92), axis='X', seg=12)
    for x in (-0.24, -0.08, 0.08, 0.24):
        b.cyl(DARK, 0.235, 0.05, (x, 0.07, 0.92), axis='X', seg=12)
    b.cyl(CREAM, 0.13, 0.06, (0.35, 0.07, 0.92), axis='X', seg=12)
    b.box(CREAM, (0.46, 0.02, 0.15), (-0.08, -0.228, 0.57))
    lettering(b, DARK, 'COOLANT', 0.072, frame((-0.08, -0.240, 0.57)))
    for x in (-0.33, 0.33):
        for z in (0.16, 0.66):
            bolt(b, STEEL, (x, -0.22, z), (0, -1, 0), r=0.035)
    # Fat hoses into the reactor's flanges, ribbed with clamps, along the deck behind the use spot.
    for k, (y, zoff) in enumerate(((0.42, 0.06), (0.70, -0.16))):
        flange = K.APOTHEM / math.cos(math.radians(K.FLANGE_DEG - 90.0))
        end = H.polar(flange - 0.02, K.FLANGE_DEG, y)
        out = H.polar(flange + 0.32, K.FLANGE_DEG, y)
        start = (H.PUMP_AT[0] - 0.40, H.LOWER + y - 0.04, H.PUMP_AT[2] + zoff)
        mid = (start[0] - 0.32, H.LOWER + y, start[2] - 0.02)
        pts = [pump_local(p) for p in (start, mid, out, end)]
        tube(b, RUBBER, pts, 0.095, n=10)
        for a, c in zip(pts, pts[1:]):
            d = (c - a).normalized()
            tube(b, STEEL, [a.lerp(c, 0.5) - d * 0.03, a.lerp(c, 0.5) + d * 0.03], 0.112, n=10)
        tube(b, STEEL, [pts[0] + Vector((0.06, 0, 0)), pts[0] - Vector((0.04, 0, 0))], 0.125, n=10)
    b.finish('coolant_pump_body', coll)

    # The lever: a T-bar on a slot in the front, pulled toward the player.
    lv = Mesh()
    lv.cyl(STEEL, 0.05, 0.10, (0, 0, 0), axis='X', seg=10)
    lv.box(STEEL, (0.045, 0.045, 0.36), (0, -0.02, 0.18))
    lv.cyl(YELLOW, 0.048, 0.34, (0, -0.02, 0.38), axis='X', seg=12)
    lv.finish('lever_pump', coll, Matrix.Translation((0.27, -0.27, 0.68)) @ Matrix.Rotation(math.radians(14), 4, 'X'))


# ---------------------------------------------------------------- junction box JB-1

JB_W, JB_Z, JB_D = 0.90, (0.35, 1.35), 0.22
DOOR_W, DOOR_Z = 0.76, (0.84, 1.24)


def build_junction_box(coll):
    w, (z0, z1), d = JB_W, JB_Z, JB_D
    dz0, dz1 = DOOR_Z
    b = Mesh()
    # Shell open at the door: back, sides, top, bottom, lower front and the frame round the door.
    b.box(CASE, (w - 0.02, 0.03, z1 - z0 - 0.02), (0, -0.015, (z0 + z1) / 2))
    for x in (-w / 2 + 0.03, w / 2 - 0.03):
        b.box(CASE, (0.06, d, z1 - z0), (x, -d / 2, (z0 + z1) / 2))
    for z in (z0 + 0.025, z1 - 0.025):
        b.box(CASE, (w - 0.118, d - 0.004, 0.05), (0, -d / 2, z))
    b.box(CASE, (w - 0.116, 0.03, dz0 - z0 - 0.05), (0, -d + 0.02, (z0 + 0.05 + dz0) / 2 - 0.001))
    b.box(DARK, (w - 0.114, 0.028, z1 - 0.05 - dz1), (0, -d + 0.02, (z1 - 0.05 + dz1) / 2))
    # Copper bus bars and breakers behind the door.
    for k in range(3):
        b.box(YELLOW, (DOOR_W - 0.12, 0.025, 0.035), (0, -0.05, dz0 + 0.07 + k * 0.07))
    for x in (-0.18, 0.18):
        b.box(DARK, (0.16, 0.10, 0.12), (x, -0.07, dz1 - 0.09))
    for x, word in ((-0.24, 'ENGINES'), (0.24, 'JUMP')):
        lettering(b, CREAM, word, 0.06, frame((x, -d - 0.010, 0.47)))
        b.box(DARK, (0.14, 0.014, 0.19), (x, -d - 0.004, 0.62))
    b.cyl(DARK, 0.065, 0.03, (0, -d - 0.008, 0.68), axis='Y', seg=14)
    # A bent bumper frame: what a loose case meets first.
    tube(b, YELLOW, [(-0.50, 0.0, 0.40), (-0.50, -0.34, 0.40), (-0.14, -0.36, 0.40), (0.10, -0.31, 0.385), (0.50, -0.35, 0.40), (0.50, 0.0, 0.40)], 0.035)
    for x, y in ((-0.50, -0.33), (0.50, -0.34)):
        tube(b, YELLOW, [(x, y, 0.40), (x, y, 1.41), (x, -0.02, 1.44)], 0.032)
    tube(b, YELLOW, [(-0.49, -0.31, 1.40), (0.12, -0.32, 1.40), (0.30, -0.27, 1.38), (0.49, -0.32, 1.40)], 0.026)
    b.finish('junction_box_body', coll)

    door = Mesh()      # built in the hinge's frame: runs along +X from the hinge on its left edge
    door.box(CASE, (DOOR_W - 0.01, 0.03, dz1 - dz0 - 0.008), (DOOR_W / 2, -0.015, (dz1 - dz0) / 2))
    # The name, once, big, on the door.
    door.box(CREAM, (0.52, 0.008, 0.27), (0.31, -0.033, 0.20))
    lettering(door, DARK, 'JB-1', 0.17, frame((0.31, -0.039, 0.20)))
    door.box(STEEL, (0.035, 0.05, 0.16), (DOOR_W - 0.07, -0.052, (dz1 - dz0) / 2))
    door.box(YELLOW, (0.07, 0.008, 0.07), (DOOR_W - 0.13, -0.033, 0.20))
    door.finish('door', coll, Matrix.Translation((-DOOR_W / 2, -d, dz0)))

    for i, x in enumerate((-0.24, 0.24), start=1):
        t = Mesh()
        t.cyl(STEEL, 0.018, 0.10, (0, -0.05, 0), axis='Y', seg=8)
        t.cyl(RUBBER, 0.030, 0.045, (0, -0.10, 0), axis='Y', seg=10)
        # Rest pose OFF: tipped 25 degrees down; ON is -50 from rest.
        t.finish(f'toggle_{i}', coll, frame((x, -d - 0.012, 0.58)) @ Matrix.Rotation(math.radians(25), 4, 'X'))
        material(f'lamp_group_{i}', 'lamp_off')
        lamp = Mesh()
        lamp.cyl(f'lamp_group_{i}', 0.034, 0.035, (0, -0.017, 0), axis='Y', seg=12)
        lamp.finish(f'lamp_group_{i}', coll, frame((x, -d - 0.01, 0.76)))
    material('lamp_fault', 'lamp_off')
    lamp = Mesh()
    lamp.cyl('lamp_fault', 0.045, 0.045, (0, -0.022, 0), axis='Y', seg=14)
    lamp.finish('lamp_fault', coll, frame((0, -d - 0.022, 0.68)))

    # Damage: the lower cover torn loose, hanging by a corner, and scorch marks.
    dent = Mesh()
    m = Matrix.Translation((0.30, -d - 0.14, 0.55)) @ Matrix.Rotation(math.radians(38), 4, 'Y') @ Matrix.Rotation(math.radians(-17), 4, 'X')
    dent.box(CASE, (0.46, 0.022, 0.30), (0, 0, 0), m=m)
    dent.box(YELLOW, (0.46, 0.008, 0.05), (0, -0.015, -0.10), m=m)
    for x, z, r in ((-0.17, 1.02, 0.13), (-0.07, 0.93, 0.085), (0.02, 1.08, 0.06)):
        dent.cyl(RUBBER, r, 0.008, (x, -d - 0.042 - r * 0.02, z), axis='Y', seg=7)
    dent.finish('dent', coll)

    spark = bpy.data.objects.new('spark_point', None)
    spark.empty_display_size = 0.05
    spark.matrix_basis = frame((0, -d - 0.05, (dz0 + dz1) / 2))
    coll.objects.link(spark)


# The moving or pressed part behind each of hull_layout.AIMS, and its grip in the part's own frame.
GRIPS = {'start_lever_grip': ('lever_start', (0, -0.38, 0)), 'toggle_boot_1': ('toggle_boot_1', (0, -0.115, 0)),
         'toggle_boot_2': ('toggle_boot_2', (0, -0.115, 0)), 'toggle_boot_3': ('toggle_boot_3', (0, -0.115, 0)),
         'scram_button': ('button_scram', (0, 0, 0.15)), 'pump_lever_grip': ('lever_pump', (0, -0.02, 0.38)),
         'junction_box_1_toggle_1': ('toggle_1', (0, -0.10, 0)), 'junction_box_1_toggle_2': ('toggle_2', (0, -0.10, 0))}


def check_grips(name, coll):
    """The aim anchors sit on the grips as built."""
    bpy.context.view_layer.update()
    for aim, (part, local) in GRIPS.items():
        model, at = H.AIMS[aim][:2]
        if model != name:
            continue
        p = coll.objects[part].matrix_world @ Vector(local)
        if (Vector((p.x, p.z, -p.y)) - Vector(at)).length > 0.01:
            print(f'PROBLEM: aim {aim} {at} is off its grip ({p.x:.3f}, {p.z:.3f}, {-p.y:.3f})')


MODELS = {
    'start_stand': (build_start_stand, ['start_stand_body', 'toggle_boot_1', 'toggle_boot_2', 'toggle_boot_3', 'lever_start'] + [f'lamp_prime_{i + 1}' for i in range(5)]),
    'scram': (build_scram, ['scram_body', 'button_scram', 'cover_scram']),
    'coolant_pump': (build_coolant_pump, ['coolant_pump_body', 'lever_pump']),
    'junction_box_1': (build_junction_box, ['junction_box_body', 'door', 'toggle_1', 'toggle_2', 'lamp_group_1', 'lamp_group_2', 'lamp_fault', 'dent', 'spark_point']),
}


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--out', default=str(ROOT / 'content/ship/starter_trial'))
    a = ap.parse_args(argv)
    os.makedirs(a.out, exist_ok=True)
    for name, (build, required) in MODELS.items():
        bpy.ops.wm.read_factory_settings(use_empty=True)
        coll = fresh_collection(name)
        build(coll)
        tris = R.triangles(coll)       # prints a PROBLEM line for every inside-out or broken part
        print(f'{name}: {len(coll.objects)} objects, {tris} triangles (budget {TRIANGLE_BUDGET[name]})')
        if tris > TRIANGLE_BUDGET[name]:
            print(f'PROBLEM: {name} over its triangle budget')
        for need in required:
            if need not in coll.objects.keys():
                print(f'PROBLEM: {name} node {need} missing')
        check_grips(name, coll)
        R.export(coll, os.path.join(a.out, f'{name}.glb'))


if __name__ == '__main__':
    main()
