"""Review renders for the relay: places the exported glbs by layout.json and shoots them.

    blender -b -P art/home_run/review_relay.py -- --content content/home_run --renders DIR
"""
import argparse
import json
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
ap.add_argument("--only")
args = ap.parse_args(argv)
os.makedirs(args.renders, exist_ok=True)
layout = json.load(open(f"{args.content}/relay/layout.json"))


def scene(dusk=False, case=True, carry=False):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    col = rk.kit.fresh_collection()
    for piece in layout["pieces"]:
        rk.kit.place(f"{args.content}/relay", piece["model"], *piece["at"], piece["turn_deg"], col)
    rk.cpu_render()
    if dusk:
        rk.sky((0.03, 0.03, 0.07), (4, 250), 0.5, (1.0, 0.55, 0.3), (0.12, 0.11, 0.1))
        # stand-ins for the game's lights: under the canopy, in the cell, beside the masts
        rk.point_light((0, -0.8, 2.3), (1.0, 0.7, 0.36), 350, 0.4)
        rk.point_light((0, 2.0, 1.2), (1.0, 0.7, 0.36), 120, 0.4)
        rk.point_light((-2.4, -2.4, 2.8), (1.0, 0.7, 0.36), 200, 0.2)
        rk.point_light((2.4, -2.4, 2.8), (1.0, 0.7, 0.36), 200, 0.2)
    else:
        rk.sky((0.42, 0.46, 0.6), (40, 235), 3.2, (1.0, 0.92, 0.82), (0.26, 0.22, 0.18))
    return col


def out(n):
    return f"{args.renders}/{n}.png"


want = set(args.only.split(",")) if args.only else None

if not want or "relay_three_quarter" in want:
    scene()
    rk.shoot(out("relay_three_quarter"), (-17, -19, 5.5), (0, 3.5, 7.0), 30)

if not want or "relay_approach" in want:
    scene()
    # 400 m out at 80 m altitude on the final heading (north), looking at the relay with both landings in view
    rk.shoot(out("relay_approach_400m"), (350, 194, 80), (25, 0, 12), 95)   # from Drip Rock, 400 m out
if not want or "relay_approach_close" in want:
    scene()
    rk.shoot(out("relay_approach_150m"), (131, 73, 45), (15, -3, 8), 40)

if not want or "relay_dusk" in want:
    col = scene(dusk=True)
    # a case held out in front of the camera at carry height, 0.6 m ahead, 1.1 m up
    rk.kit.place(f"{args.content}/cases", "case_instrument", 0.45, -3.3, 1.05, 20, col)
    rk.shoot(out("relay_dusk_carry"), (0.4, -4.6, 1.62), (0.1, 1.0, 1.1), 26)
