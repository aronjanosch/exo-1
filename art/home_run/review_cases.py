"""Review renders for the cases and the restraint: empty, loose, secured, damaged on a cabin floor.

    blender -b -P art/home_run/review_cases.py -- --content content/home_run --renders DIR
"""
import argparse
import math
import os
import sys

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relay_kit as rk  # noqa: E402

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
ap = argparse.ArgumentParser()
ap.add_argument("--content", default="content/home_run")
ap.add_argument("--renders", required=True)
args = ap.parse_args(argv)
os.makedirs(args.renders, exist_ok=True)
C = f"{args.content}/cases"

bpy.ops.wm.read_factory_settings(use_empty=True)
col = rk.kit.fresh_collection()
rk.cpu_render()
rk.sky((0.32, 0.33, 0.38), (55, 200), 0.6, (1, 0.95, 0.9), (0.30, 0.31, 0.34))   # a grey cabin floor
# cabin lights: soft area-like points from above
rk.point_light((-1.0, -1.5, 2.3), (1.0, 0.92, 0.8), 500, 0.5)
rk.point_light((1.5, -1.5, 2.3), (1.0, 0.92, 0.8), 500, 0.5)
# the cabin wall the restraints stand against
bpy.ops.mesh.primitive_cube_add(size=1, location=(0.3, 0.5, 1.2), scale=(8, 0.2, 2.4))
w = bpy.context.active_object
m = bpy.data.materials.new("wall")
m.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.55, 0.57, 0.6, 1)
w.data.materials.append(m)

fl = 0.035
rk.kit.place(C, "restraint", -1.7, 0, 0, 0, col)                                  # empty, latch open
for o in bpy.data.objects:
    if o.name.startswith("latch"):
        o.rotation_mode = "XYZ"
        o.rotation_euler = (0, 0, math.radians(-90))
        o.name = "latch_open"
new = rk.kit.place(C, "restraint", -0.4, 0, 0, 0, col)                            # secured: latch closed
rk.kit.place(C, "case_instrument", -0.4, 0.0, fl + 0.25, 0, col)
rk.kit.place(C, "case_instrument", 0.9, -0.6, 0.25, 28, col)                      # loose
rk.kit.place(C, "case_hardware", 1.7, -0.35, 0.25, -15, col)                      # loose
rk.kit.place(C, "case_instrument_damaged", 2.5, -0.6, 0.25, -35, col)             # damaged

R = args.renders
rk.shoot(f"{R}/cases_overview.png", (0.6, -4.3, 1.9), (0.3, -0.1, 0.35), 42)
rk.shoot(f"{R}/cases_secured_ramp_view.png", (-0.4, -4.2, 1.45), (-0.4, 0, 0.35), 40)       # ~4 m down the ramp
rk.shoot(f"{R}/cases_secured_closeup.png", (-1.5, -1.6, 1.0), (-0.9, 0, 0.3), 35)
rk.shoot(f"{R}/cases_3m_pictograms.png", (1.7, -3.2, 1.6), (1.7, -0.4, 0.2), 40)             # carry-distance read
rk.shoot(f"{R}/cases_lids.png", (1.7, -1.2, 2.3), (1.7, -0.4, 0.25), 38)
rk.shoot(f"{R}/cases_sides_damaged.png", (3.0, -2.0, 0.7), (2.5, -0.6, 0.3), 45)
rk.shoot(f"{R}/cases_latch_open.png", (-3.2, -2.6, 1.5), (-1.7, -0.1, 0.3), 40)
rk.shoot(f"{R}/cases_side_text.png", (3.2, 0.3, 0.9), (0.9, -0.5, 0.25), 38)       # the +X faces read from the east
rk.shoot(f"{R}/cases_side_text_west.png", (-0.3, -0.5, 0.9), (1.7, -0.35, 0.25), 38)   # the -X faces read from the west
