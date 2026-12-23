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
from mathutils.bvhtree import BVHTree
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import hull_layout as H  # noqa: E402
import palette  # noqa: E402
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
    'starter_ctl_haze': ('4a4038', 0.9, 0.0, 0.0, 1.0),       # thin soot
    'starter_ctl_lens': ('8fb59a', 0.25, 0.0, 0.0, 1.0),      # an unlit green lens, still a lens
    'starter_ctl_lit': ('6ee05a', 0.5, 0.0, 0.0, 1.0),        # the paint that means "on"
})
GREEN, BLUE, CASE, RUBBER = 'starter_ctl_green', 'starter_ctl_blue', 'starter_ctl_case', 'starter_ctl_rubber'
LIT = 'starter_ctl_lit'
HAZE = 'starter_ctl_haze'
TRIANGLE_BUDGET = {'start_stand': 3000, 'scram': 2200, 'coolant_pump': 3000, 'junction_box_1': 3500}

# The junction box's damaged state, offsets from the exported (healthy) pose (as reactor.STATES).
DAMAGE_NODES = ('dent', 'damage_glow')          # shown only while damaged
SCORCH_NODES = ('scorch_box', 'scorch_door')     # shown once it has burned, repaired or not
HEAT_NODES = ('heat_glow',)                      # shown only while overheated, over the damage
DAMAGED = {'pose': {'door': {'ry': -24.0, 'rz': -13.0}},
           'glow': {'lamp_fault': ((1.0, 0.08, 0.03), 8.0), 'lamp_group_1': ((0.16, 0.22, 0.25), 0.0)}}
OVERHEATED = {'pose': DAMAGED['pose'], 'glow': {**DAMAGED['glow'], 'damage_glow': ((1.0, 0.10, 0.0), 2.5)}}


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
#
# One language on all controls: green that shows up means "on".

FRONT, BACK = (-0.26, 0.92), (0.16, 1.14)        # the desk's sloped top, (y, z)
TOGGLE_X, TOGGLE_T = (-0.11, 0.02, 0.15), 0.26
LEVER_X, LEVER_T, LEVER_LEN = 0.33, 0.58, 0.38
DETENT = 35.0                                    # degrees per detent, as art/ship/reactor.md
CHIP_X = 0.115                                   # left of the lever, which from start_stand_use covers only x > 0.23
CHIPS = (('OFF', 0.955, DARK, CREAM), ('PRIME', 0.785, YELLOW, DARK), ('RUN', 0.615, LIT, DARK))   # word, slope fraction, chip, ink


def plate(mesh, mat, m, x0, x1, z0, z1, t=0.010):
    """A flat plate on a mounting frame, standing t out of its surface."""
    mesh.box(mat, (x1 - x0, t, z1 - z0), ((x0 + x1) / 2, -t / 2, (z0 + z1) / 2), m=m)


def rivets(mesh, m, w, h, mat=STEEL):
    for x in (-w / 2, w / 2):
        for z in (-h / 2, h / 2):
            mesh.cyl(mat, 0.016, 0.022, (x, -0.011, z), axis='Y', seg=6, m=m)


def build_start_stand(coll):
    b = Mesh()
    desk(b, GREEN, -0.40, 0.44, FRONT, BACK)
    b.box(DARK, (0.90, 0.50, 0.09), (0.02, -0.05, 0.045))
    b.box(CREAM, (0.66, 0.02, 0.25), (0.05, -0.252, 0.55))
    lettering(b, DARK, 'START', 0.15, frame((0.05, -0.264, 0.55)))
    b.box(YELLOW, (0.86, 0.05, 0.045), (0.02, -0.262, 0.90))          # a grab rail along the front edge
    # Freighter repairs: a teal plate over a hole in the front and one on the flank.
    m = frame((0.24, -0.256, 0.27)) @ Matrix.Rotation(math.radians(-7), 4, 'Y')
    b.box(TEAL, (0.26, 0.016, 0.17), (0, 0, 0), m=m)
    rivets(b, m, 0.20, 0.11)
    m = frame((0.442, 0.0, 0.55), rz=90.0) @ Matrix.Rotation(math.radians(6), 4, 'Y')
    b.box(TEAL, (0.24, 0.016, 0.30), (0, 0, 0), m=m)
    rivets(b, m, 0.18, 0.24)

    # The prime column, on the port side so it never covers the core: five lenses that get wider as
    # the trap charges, so a full column also has its own shape.
    b.box(GREEN, (0.24, 0.20, 2.02), (-0.34, 0.13, 1.01))
    b.box(DARK, (0.215, 0.03, 0.86), (-0.34, 0.022, 1.60))
    b.cyl(CREAM, 0.135, 0.07, (-0.34, 0.13, 2.05), seg=8)
    b.cyl(YELLOW, 0.07, 0.08, (-0.34, 0.13, 2.12), seg=8)
    b.box(CREAM, (0.225, 0.012, 0.08), (-0.34, 0.026, 1.142))
    lettering(b, DARK, 'CHARGE', 0.042, frame((-0.34, 0.018, 1.142)))
    for i in range(5):
        name = f'lamp_prime_{i + 1}'
        material(name, 'starter_ctl_lens')
        z, w = 1.27 + i * 0.163, 0.09 + i * 0.023
        b.box(CREAM, (w + 0.024, 0.02, 0.135), (-0.34, 0.010, z))
        seg = Mesh()
        seg.box(name, (w, 0.055, 0.108), (0, 0, 0))
        seg.finish(name, coll, Matrix.Translation((-0.34, 0.0, z)))

    # Three fat paddle toggles. Each carries a green tongue under the desk that swings out when on.
    for i, x in enumerate(TOGGLE_X):
        f = on_slope(FRONT, BACK, x, TOGGLE_T)
        plate(b, DARK, f, -0.052, 0.052, -0.088, 0.072)
        t = Mesh()
        t.cyl(STEEL, 0.020, 0.10, (0, -0.050, 0), axis='Y', seg=8)
        t.box(CREAM, (0.080, 0.048, 0.044), (0, -0.115, 0))
        t.box(LIT, (0.078, 0.006, 0.050), (0, 0.002, -0.056))
        t.box(DARK, (0.030, 0.006, 0.040), (0, 0.004, -0.016))
        # Rest pose OFF: tipped toward the player.
        t.finish(f'toggle_boot_{i + 1}', coll, f @ Matrix.Rotation(math.radians(25), 4, 'X'))

    # The start lever in its gate, with a big colour chip per detent beside it.
    length = math.hypot(BACK[0] - FRONT[0], BACK[1] - FRONT[1])
    f = on_slope(FRONT, BACK, LEVER_X, LEVER_T)
    for x in (-0.048, 0.048):
        b.box(DARK, (0.034, 0.055, 0.36), (x, -0.022, 0), m=f)
    for word, t, chip, ink in CHIPS:
        c = on_slope(FRONT, BACK, CHIP_X, t)
        plate(b, chip, c, -0.116, 0.116, -0.037, 0.037)
        lettering(b, ink, word, 0.060, c @ Matrix.Translation((0, -0.013, 0)))
        plate(b, chip, on_slope(FRONT, BACK, LEVER_X - 0.082, t), -0.020, 0.020, -0.020, 0.020, t=0.03)
    lv = Mesh()
    lv.cyl(STEEL, 0.046, 0.085, (0, 0, 0), axis='X', seg=10)
    lv.box(STEEL, (0.044, LEVER_LEN - 0.04, 0.044), (0, -(LEVER_LEN - 0.04) / 2, 0))
    # Cream with a black band: red means SCRAM.
    lv.revolve(CREAM, [(0.0, -0.088), (0.062, -0.062), (0.088, 0.0), (0.062, 0.062), (0.0, 0.088)], seg=12, centre=(0, -LEVER_LEN, 0))
    lv.cyl(RUBBER, 0.092, 0.046, (0, -LEVER_LEN, 0), seg=12)
    lv.finish('lever_start', coll, f @ Matrix.Rotation(math.radians(-DETENT), 4, 'X'))
    b.finish('start_stand_body', coll)


# ---------------------------------------------------------------- SCRAM

def edge_glow():
    """The interior's lit edge strip, same name and parameters, so no new material reaches the game."""
    name = 'starter_int_glow_edge'
    if name not in bpy.data.materials:
        interior.make_materials()
    return name


def build_scram(coll):
    b = Mesh()
    b.box(DARK, (0.48, 0.44, 0.07), (0, 0, 0.035))
    b.box(YELLOW, (0.34, 0.32, 0.86), (0, 0, 0.49))
    # Hazard stripes on the pedestal's front.
    for k in range(4):
        z = 0.11 + k * 0.175
        K.solid(b, DARK, [(x, y, zz) for y in (-0.172, -0.150) for x, zz in ((-0.17, z), (0.17, z + 0.11), (0.17, z + 0.20), (-0.17, z + 0.09))],
                [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3), (3, 7, 4, 0)])
    m = frame((0.172, 0.0, 0.50), rz=90.0) @ Matrix.Rotation(math.radians(-8), 4, 'Y')
    b.box(TEAL, (0.22, 0.016, 0.20), (0, 0, 0), m=m)
    rivets(b, m, 0.16, 0.14)
    # Self-lit strip round the pedestal, under the cage: finds the STOP with the lights out.
    b.box(edge_glow(), (0.356, 0.336, 0.036), (0, 0, 0.885))
    b.box(DARK, (0.46, 0.42, 0.09), (0, 0, 0.955))
    b.box(CREAM, (0.36, 0.02, 0.105), (0, -0.216, 0.953))
    lettering(b, RED, 'STOP', 0.078, frame((0, -0.228, 0.953)))
    b.cyl(DARK, 0.175, 0.03, (0, 0, 1.015), seg=16)
    b.ring(STEEL, 0.195, 0.172, 0.022, (0, 0, 1.039), seg=16)     # the socket the button drops into
    for x in (-0.19, 0.19):                                   # hinge lugs
        b.box(STEEL, (0.045, 0.06, 0.06), (x, 0.185, 1.03))
    b.finish('scram_body', coll)

    # The fat mushroom. The white collar under the cap shows that it is armed: pressed it sinks 45 mm
    # along its local -Y (glTF) and the collar is gone into the socket.
    btn = Mesh()
    btn.cyl(CREAM, 0.105, 0.055, (0, 0, 0.022), seg=14)
    btn.cyl(CREAM, 0.168, 0.016, (0, 0, 0.040), seg=16)
    btn.revolve(RED, [(0.09, 0.043), (0.152, 0.052), (0.152, 0.092), (0.112, 0.133), (0.0, 0.150)], seg=16)
    btn.finish('button_scram', coll, Matrix.Translation((0, 0, 1.02)))
    # A hazard cage over it, hinged along the back edge, with a fat striped lip to flip it by;
    # open -110 degrees about its x.
    cov = Mesh()
    for x in (-0.19, 0.19):
        tube(cov, YELLOW, [(x, 0.0, 0.0), (x, -0.03, 0.17), (x, -0.13, 0.205), (x, -0.32, 0.195), (x, -0.39, 0.02)], 0.022, n=6)
    for y, z in ((-0.03, 0.17), (-0.32, 0.195)):
        cov.cyl(YELLOW, 0.018, 0.38, (0, y, z), axis='X', seg=6)
    for k in range(7):
        cov.box(YELLOW if k % 2 == 0 else DARK, (0.0566, 0.06 - 0.002 * (k % 2), 0.075), (-0.1716 + k * 0.0572, -0.40, 0.012))
    cov.cyl(STEEL, 0.024, 0.44, (0, 0, 0), axis='X', seg=8)
    cov.finish('cover_scram', coll, Matrix.Translation((0.0, 0.19, 1.04)))


# ---------------------------------------------------------------- coolant pump

PUMP_PIVOT, PUMP_ARM, PUMP_ON = (0.27, -0.27, 0.68), 0.38, 36.0
PUMP_REST = 14.0                                 # tipped toward the player when off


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

    # The lever's gate and its two marks, left of the lever, which never covers them from
    # coolant_pump_use.
    b.box(DARK, (0.13, 0.07, 0.14), (PUMP_PIVOT[0], -0.245, PUMP_PIVOT[2] - 0.02))
    b.box(DARK, (0.22, 0.03, 0.36), (-0.005, -0.235, 0.89))
    for word, z, chip, ink in (('OFF', 0.99, CREAM, DARK), ('ON', 0.82, LIT, DARK)):
        b.box(chip, (0.19, 0.012, 0.11), (-0.005, -0.254, z))
        lettering(b, ink, word, 0.075, frame((-0.005, -0.262, z)))
    b.finish('coolant_pump_body', coll)

    # A fat T-bar. Rest pose OFF, upright; pulled toward the player it is on, and its green back
    # turns up into view.
    lv = Mesh()
    lv.cyl(STEEL, 0.052, 0.11, (0, 0, 0), axis='X', seg=10)
    lv.box(STEEL, (0.064, 0.040, PUMP_ARM), (0, 0, PUMP_ARM / 2))
    lv.box(LIT, (0.060, 0.016, PUMP_ARM - 0.10), (0, 0.026, PUMP_ARM / 2))
    lv.cyl(YELLOW, 0.052, 0.27, (0, -0.02, PUMP_ARM), axis='X', seg=12)
    for x in (-0.145, 0.145):
        lv.cyl(RUBBER, 0.060, 0.035, (x, -0.02, PUMP_ARM), axis='X', seg=12)
    lv.finish('lever_pump', coll, Matrix.Translation(PUMP_PIVOT) @ Matrix.Rotation(math.radians(PUMP_REST), 4, 'X'))


# ---------------------------------------------------------------- junction box JB-1

def jb_glow(name, colour, strength):
    """A material of its own for a part the game lights."""
    R.MATERIALS.setdefault(name, ('ffffff', 0.4, 0.0, 0.0, 1.0))
    material(name)
    p = bpy.data.materials[name].node_tree.nodes['Principled BSDF']
    for key in ('Base Color', 'Emission Color'):
        p.inputs[key].default_value = (*colour, 1.0)
    p.inputs['Emission Strength'].default_value = strength
    return name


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
    lettering(b, CREAM, 'ENGINES', 0.06, frame((-0.24, -d - 0.010, 0.47)))
    b.box(DARK, (0.14, 0.014, 0.19), (-0.24, -d - 0.004, 0.62))
    b.cyl(DARK, 0.065, 0.03, (0, -d - 0.008, 0.68), axis='Y', seg=14)
    # The cable foot, down where a case slides: a squat cabinet under the box with three fat glands
    # that run into the deck. It belongs to the box and is what a loose case hits.
    b.box(CASE, (0.62, 0.27, 0.26), (0, -0.135, 0.22))
    b.box(DARK, (0.66, 0.29, 0.04), (0, -0.145, 0.35))
    for k in range(7):
        b.box(YELLOW if k % 2 == 0 else DARK, (0.0878, 0.012 - 0.002 * (k % 2), 0.07), (-0.2657 + k * 0.0886, -0.274, 0.245))
    for x in (-0.20, 0.0, 0.20):
        b.cyl(STEEL, 0.072, 0.05, (x, -0.155, 0.075), seg=8)
        b.cyl(RUBBER, 0.052, 0.06, (x, -0.155, 0.025), seg=8)
    # What is left of a guard: one thin bent bracket.
    tube(b, YELLOW, [(-0.45, -0.02, 1.30), (-0.52, -0.22, 1.27), (-0.53, -0.27, 0.92), (-0.46, -0.20, 0.62), (-0.45, -0.02, 0.60)], 0.012, n=5)
    # The unused group: a blank plate, taped on.
    m = frame((0.24, -d - 0.020, 0.63)) @ Matrix.Rotation(math.radians(5), 4, 'Y')
    b.box(CREAM, (0.25, 0.014, 0.37), (0, 0, 0), m=m)
    for x, z, roll in ((-0.10, 0.16, 42.0), (0.11, 0.15, -37.0), (-0.11, -0.16, -48.0), (0.10, -0.15, 33.0)):
        b.box(STEEL, (0.15, 0.008, 0.042), (0, 0, 0), m=m @ Matrix.Translation((x, -0.012, z)) @ Matrix.Rotation(math.radians(roll), 4, 'Y'))
    b.finish('junction_box_body', coll)

    door = Mesh()      # built in the hinge's frame: runs along +X from the hinge on its left edge
    door.box(CASE, (DOOR_W - 0.01, 0.03, dz1 - dz0 - 0.008), (DOOR_W / 2, -0.015, (dz1 - dz0) / 2))
    # The name, once, big, on the door.
    door.box(CREAM, (0.44, 0.008, 0.21), (0.31, -0.033, 0.20))
    lettering(door, DARK, 'JB-1', 0.15, frame((0.31, -0.039, 0.20)))
    door.box(STEEL, (0.035, 0.05, 0.16), (DOOR_W - 0.07, -0.052, (dz1 - dz0) / 2))
    door.box(YELLOW, (0.07, 0.008, 0.07), (DOOR_W - 0.13, -0.033, 0.20))
    door.finish('door', coll, Matrix.Translation((-DOOR_W / 2, -d, dz0)))

    t = Mesh()
    t.cyl(STEEL, 0.018, 0.10, (0, -0.05, 0), axis='Y', seg=8)
    t.cyl(RUBBER, 0.030, 0.045, (0, -0.10, 0), axis='Y', seg=10)
    # Rest pose OFF: tipped 25 degrees down; ON is -50 from rest.
    t.finish('toggle_1', coll, frame((-0.24, -d - 0.012, 0.58)) @ Matrix.Rotation(math.radians(25), 4, 'X'))
    material('lamp_group_1', 'lamp_off')
    lamp = Mesh()
    lamp.cyl('lamp_group_1', 0.034, 0.035, (0, -0.017, 0), axis='Y', seg=12)
    lamp.finish('lamp_group_1', coll, frame((-0.24, -d - 0.01, 0.76)))
    # The unused group keeps its nodes, empty, behind the blank plate.
    for name, at, rx in (('toggle_2', (0.24, -d - 0.012, 0.58), 25.0), ('lamp_group_2', (0.24, -d - 0.01, 0.76), 0.0)):
        empty = bpy.data.objects.new(name, None)
        empty.empty_display_size = 0.04
        empty.matrix_basis = frame(at) @ Matrix.Rotation(math.radians(rx), 4, 'X')
        coll.objects.link(empty)
    material('lamp_fault', 'lamp_off')
    lamp = Mesh()
    lamp.cyl('lamp_fault', 0.045, 0.045, (0, -0.022, 0), axis='Y', seg=14)
    lamp.finish('lamp_fault', coll, frame((0, -d - 0.022, 0.68)))

    # Damage, read from across the hold: the lower cover torn off and hanging out past the box, bare
    # metal peeled off its side, and glowing holes. Soot is not damage: see scorch_*.
    dent = Mesh()
    m = Matrix.Translation((0.30, -d - 0.20, 0.36)) @ Matrix.Rotation(math.radians(34), 4, 'Y') @ Matrix.Rotation(math.radians(-22), 4, 'X')
    dent.box(CASE, (0.62, 0.026, 0.42), (0, 0, 0), m=m)
    for k in range(5):
        dent.box(YELLOW if k % 2 == 0 else DARK, (0.122, 0.010 - 0.001 * (k % 2), 0.10), (-0.248 + 0.124 * k, -0.017, -0.13), m=m)
    dent.box(CREAM, (0.24, 0.026, 0.22), (0, 0, 0), m=m @ Matrix.Translation((0.36, -0.05, 0.12)) @ Matrix.Rotation(math.radians(38), 4, 'Z'))
    for z, ry, rz, h in ((1.22, -28.0, -40.0, 0.26), (0.86, 18.0, -55.0, 0.30)):          # peeled plates on the right
        dent.box(CREAM, (0.20, 0.022, h), (0.09, 0, 0),
                 m=Matrix.Translation((w / 2 - 0.02, -d - 0.02, z)) @ Matrix.Rotation(math.radians(rz), 4, 'Z') @ Matrix.Rotation(math.radians(ry), 4, 'Y'))
    dent.finish('dent', coll)

    def flat(mesh, mat, y, pts):
        K.solid(mesh, mat, [(x, y, z) for x, z in pts], [tuple(range(len(pts)))])

    glow = Mesh()
    mat = jb_glow('starter_jb_spark', (1.0, 0.42, 0.0), 2.4)
    # Where the cover came off the cable foot, a gash under the door and one along the top band.
    flat(glow, mat, -0.290, [(-0.26, 0.15), (-0.12, 0.23), (-0.02, 0.13), (0.14, 0.26), (0.27, 0.17), (0.22, 0.31), (0.05, 0.29), (-0.08, 0.34), (-0.16, 0.26)])
    flat(glow, mat, -d - 0.008, [(-0.10, 0.40), (0.02, 0.47), (-0.01, 0.55), (0.09, 0.66), (0.05, 0.78), (0.01, 0.66), (-0.07, 0.55), (-0.04, 0.48)])
    flat(glow, mat, -d - 0.008, [(-0.40, 1.25), (-0.26, 1.33), (-0.17, 1.27), (-0.09, 1.33), (-0.18, 1.255), (-0.27, 1.305), (-0.33, 1.245)])
    flat(glow, mat, -d - 0.008, [(0.12, 1.26), (0.24, 1.33), (0.40, 1.28), (0.38, 1.25), (0.25, 1.29), (0.17, 1.245)])
    # Inside: the burning guts, seen once the door hangs open.
    flat(glow, mat, -0.033, [(-0.30, dz0 + 0.03), (-0.05, dz0 + 0.11), (0.10, dz0 + 0.02), (0.34, dz0 + 0.14), (0.20, dz0 + 0.20),
                             (0.33, dz1 - 0.04), (0.04, dz1 - 0.11), (-0.20, dz1 - 0.03), (-0.14, dz0 + 0.20)])
    for k in range(3):                                   # bared bus bars
        glow.box(mat, (DOOR_W - 0.10, 0.03, 0.050), (0, -0.075, dz0 + 0.07 + k * 0.07))
    glow.finish('damage_glow', coll)

    # Burnt: soot, shown once the box has burned and kept after the repair. It lies on the bulkhead
    # and the case (child of the root) and on the cover (child of the door), under any lettering.
    def soot(mesh, mat, y, x, z, rx, rz, seed):
        """A ragged smoke mark, drawn out upward."""
        pts = []
        for k in range(20):
            a = 2 * math.pi * k / 20
            r = 0.82 + 0.18 * math.sin(seed + 3 * a) + 0.10 * math.sin(2 * seed + 7 * a)
            up = 1.0 + 0.55 * max(0.0, math.sin(a)) ** 3
            pts.append((x + rx * r * math.cos(a), z + rz * r * up * math.sin(a)))
        flat(mesh, mat, y, pts)

    burn = Mesh()
    for k, (x, z, rx, rz) in enumerate(((-0.46, 1.22, 0.30, 0.40), (0.44, 1.28, 0.28, 0.38), (0.0, 1.42, 0.34, 0.30), (-0.54, 0.66, 0.18, 0.34), (0.57, 0.64, 0.19, 0.30))):
        soot(burn, HAZE, -0.004 - 0.001 * k, x, z, rx, rz, k * 1.7)
        soot(burn, RUBBER, -0.010 - 0.001 * k, x * 0.95, z - 0.02, rx * 0.66, rz * 0.70, k * 2.9 + 1)
    for k, (x, z, rx, rz) in enumerate(((-0.34, 1.265, 0.12, 0.05), (0.30, 1.265, 0.15, 0.05), (-0.36, 0.45, 0.10, 0.09), (0.36, 0.76, 0.09, 0.14))):
        soot(burn, RUBBER, -d - 0.004 - 0.0007 * k, x, z, rx, rz, k + 2)          # on the case
    for k, (x, z, rx, rz) in enumerate(((-0.17, 0.22, 0.13, 0.08), (0.20, 0.17, 0.11, 0.09))):
        soot(burn, RUBBER, -0.283 - 0.0007 * k, x, z, rx, rz, k + 5)              # on the cable foot
    burn.finish('scorch_box', coll)

    lid = Mesh()       # in the door's frame
    for k, (mat, y, x, z, rx, rz) in enumerate(((HAZE, -0.0405, 0.62, 0.20, 0.13, 0.13), (RUBBER, -0.0415, 0.66, 0.24, 0.085, 0.085),
                                                (HAZE, -0.0425, 0.12, 0.30, 0.10, 0.06), (RUBBER, -0.0435, 0.09, 0.31, 0.065, 0.04),
                                                (RUBBER, -0.0445, 0.40, 0.05, 0.16, 0.035))):
        soot(lid, mat, y, x, z, rx, rz, k * 1.3)
    cover = lid.finish('scorch_door', coll, parent=coll.objects['door'])
    cover.matrix_parent_inverse = Matrix.Identity(4)

    # Overheated, on top of the damage: the cover itself glows. A child of the door, so it swings with it.
    heat = Mesh()
    mat = jb_glow('starter_jb_heat', (1.0, 0.025, 0.0), 1.3)
    w_door, h_door = DOOR_W - 0.02, dz1 - dz0 - 0.02
    # The whole panel, just behind the face of the name plate so the name stays on top.
    heat.box(mat, (w_door + 0.09, 0.002, h_door + 0.11), (w_door / 2, -0.034, h_door / 2 + 0.006))
    skin = heat.finish('heat_glow', coll, parent=coll.objects['door'])
    skin.matrix_parent_inverse = Matrix.Identity(4)

    # Where the game spawns sparks, smoke and fire: in the gap above the cover, clear of the door both
    # shut and sagging open (check_spark).
    spark = bpy.data.objects.new('spark_point', None)
    spark.empty_display_size = 0.05
    spark.matrix_basis = frame((0, -d - 0.07, 1.31))
    coll.objects.link(spark)


# States of the controls beyond the exported rest pose (all off, cover shut, button up), in the form
# of reactor.STATES: what the game drives and the review renders.
LIT_GLOW = ((0.35, 1.0, 0.30), 2.2)
_BOOT = {f'toggle_boot_{i + 1}': {'rx': -50.0} for i in range(3)}


def _primed(n):
    return {f'lamp_prime_{i + 1}': LIT_GLOW for i in range(n)}


POSES = {
    'start_stand': {'toggles_on': {'pose': _BOOT, 'glow': {}},
                    'prime_charging': {'pose': {**_BOOT, 'lever_start': {'rx': DETENT}}, 'glow': _primed(3)},
                    'run': {'pose': {**_BOOT, 'lever_start': {'rx': 2 * DETENT}}, 'glow': _primed(5)}},
    'scram': {'cover_open': {'pose': {'cover_scram': {'rx': -110.0}}, 'glow': {}},
              'pressed': {'pose': {'cover_scram': {'rx': -110.0}, 'button_scram': {'y': -0.045}}, 'glow': {}}},
    'coolant_pump': {'on': {'pose': {'lever_pump': {'rx': PUMP_ON}}, 'glow': {}}},
}


# The moving or pressed part behind each of hull_layout.AIMS, and its grip in the part's own frame.
GRIPS = {'start_lever_grip': ('lever_start', (0, -LEVER_LEN, 0)), 'toggle_boot_1': ('toggle_boot_1', (0, -0.115, 0)),
         'toggle_boot_2': ('toggle_boot_2', (0, -0.115, 0)), 'toggle_boot_3': ('toggle_boot_3', (0, -0.115, 0)),
         'scram_button': ('button_scram', (0, 0, 0.15)), 'pump_lever_grip': ('lever_pump', (0, -0.02, PUMP_ARM)),
         'junction_box_1_toggle_1': ('toggle_1', (0, -0.10, 0)), 'junction_box_1_toggle_2': ('toggle_2', (0, -0.10, 0))}


def check_spark(coll):
    """Nothing in front of `spark_point` (a 6 cm disc, 1 m out), the cover shut or sagging open."""
    bpy.context.view_layer.update()
    door = coll.objects['door']
    door.rotation_mode = 'QUATERNION'
    rest = door.rotation_quaternion.copy()
    at = coll.objects['spark_point'].matrix_world.translation.copy()
    ry, rz = (math.radians(DAMAGED['pose']['door'][k]) for k in ('ry', 'rz'))
    open_q = rest @ (Matrix.Rotation(ry, 4, 'Z') @ Matrix.Rotation(rz, 4, (0, -1, 0))).to_quaternion()
    for pose, q in (('shut', rest), ('damaged', open_q)):
        door.rotation_quaternion = q
        bpy.context.view_layer.update()
        hit = set()
        for o in coll.objects:
            if o.type != 'MESH':
                continue
            o.data.calc_loop_triangles()
            tree = BVHTree.FromPolygons([o.matrix_world @ v.co for v in o.data.vertices], [tuple(t.vertices) for t in o.data.loop_triangles])
            for r in (0.0, 0.03, 0.06):
                for k in range(12 if r else 1):
                    a = k * math.pi / 6
                    if tree.ray_cast(at + Vector((r * math.cos(a), 0.02, r * math.sin(a))), Vector((0, -1, 0)), 1.0)[0] is not None:
                        hit.add(o.name)
        if hit:
            print(f'PROBLEM: {sorted(hit)} in front of spark_point, cover {pose}')
        else:
            print(f'spark_point: free in front, cover {pose}')
    door.rotation_quaternion = rest
    bpy.context.view_layer.update()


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
    'junction_box_1': (build_junction_box, ['junction_box_body', 'door', 'toggle_1', 'toggle_2', 'lamp_group_1', 'lamp_group_2', 'lamp_fault', 'dent', 'damage_glow', 'heat_glow', 'spark_point']),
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
        if name == 'junction_box_1':
            check_spark(coll)
        path = os.path.join(a.out, f'{name}.glb')
        palette.export(list(coll.objects), path)


if __name__ == '__main__':
    main()
