"""Review sheets for the case condition states: both cases in all three states from 5 m, close up, resting
on a side, from the top and with the cabin lights out.

    blender -b -P art/home_run/review_states.py -- --content content/home_run --renders DIR
"""
import argparse
import math
import os
import sys

import bpy
import numpy as np
from mathutils import Euler, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relay_kit as rk  # noqa: E402

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
ap = argparse.ArgumentParser()
ap.add_argument("--content", default="content/home_run")
ap.add_argument("--renders", required=True)
args = ap.parse_args(argv)
R = os.path.abspath(args.renders)
os.makedirs(R, exist_ok=True)
STATES = ("state_intact", "state_battered", "state_wrecked")
CASES = (("case_instrument", 1.0), ("case_hardware", 2.0))   # the game draws the hardware case twice as big


def cabin(lights=True):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    col = rk.kit.fresh_collection()
    rk.cpu_render(samples=24, size=(1280, 720))
    rk.sky((0.32, 0.33, 0.38), (55, 200), 0.6 if lights else 0.02, (1, 0.95, 0.9), (0.30, 0.31, 0.34))
    if lights:
        rk.point_light((-1.0, -1.5, 2.3), (1.0, 0.92, 0.8), 160, 0.5)
        rk.point_light((1.5, -1.5, 2.3), (1.0, 0.92, 0.8), 160, 0.5)
    else:
        bpy.context.scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.01, 0.01, 0.015, 1)
    return col


def put(col, case, scale, state, x, y, turn, tip=(0, 0)):
    """One state of one case, resting on the floor; `tip` rolls it onto another face (degrees about x, y)."""
    new = rk.kit.place(f"{args.content}/cases", f"{case}_states", 0, 0, 0, 0, col)
    keep = None
    for o in new:
        if o.name.split(".")[0] == state:
            keep = o
        else:
            bpy.data.objects.remove(o)
    keep.name = f"placed_{state}"
    keep.scale = (scale,) * 3
    keep.location = (x, y, 0.25 * scale)
    tipped = Euler((math.radians(tip[0]), math.radians(tip[1]), 0)).to_matrix()
    keep.rotation_mode = "QUATERNION"
    keep.rotation_quaternion = (Euler((0, 0, math.radians(turn))).to_matrix() @ tipped).to_quaternion()


def sheet(files, path, columns):
    tiles = []
    for f in files:
        img = bpy.data.images.load(f)
        w, h = img.size
        a = np.empty(w * h * 4, dtype=np.float32)
        img.pixels.foreach_get(a)
        tiles.append(a.reshape(h, w, 4))
        bpy.data.images.remove(img)
    h, w = tiles[0].shape[:2]
    rows = (len(tiles) + columns - 1) // columns
    out = np.zeros((rows * h, columns * w, 4), dtype=np.float32)
    out[..., 3] = 1.0
    for i, t in enumerate(tiles):
        r, c = divmod(i, columns)
        y = (rows - 1 - r) * h                      # image rows run bottom up
        out[y:y + h, c * w:(c + 1) * w] = t
    img = bpy.data.images.new("sheet", columns * w, rows * h, alpha=True)
    img.pixels.foreach_set(out.ravel())
    img.filepath_raw = path
    img.file_format = "PNG"
    img.save()
    print("sheet", path)


def row_of_six(col, turn):
    for i, (case, scale) in enumerate(CASES):
        for k, state in enumerate(STATES):
            put(col, case, scale, state, (-2.9, -2.0, -1.1)[k] if i == 0 else (0.3, 1.65, 3.0)[k], 0.0, turn)


# From 5 m at 1.6 m eye height with the game's 45 degree vertical field (24.4 mm on this sensor).
for name, turn, lights in (("5m", 28, True), ("5m_back", 208, True), ("5m_night", 28, False)):
    col = cabin(lights)
    row_of_six(col, turn)
    rk.shoot(f"{R}/states_{name}.png", (0.0, -5.0, 1.6), (0.0, 0.0, 0.3), 24.4)

# Close up: one row per case, three-quarter and from the top.
tiles, tops = [], []
for case, scale in CASES:
    for state in STATES:
        col = cabin()
        put(col, case, scale, state, 0, 0, 30)
        t = (0, 0, 0.22 * scale)
        rk.shoot(f"{R}/{case}_{state}.png", (0.25 * scale, -1.7 * scale, 1.35 * scale), t, 50)
        rk.shoot(f"{R}/{case}_{state}_top.png", (0.0, -0.05 * scale, 2.4 * scale), t, 50)
        tiles.append(f"{R}/{case}_{state}.png")
        tops.append(f"{R}/{case}_{state}_top.png")
sheet(tiles, f"{R}/sheet_closeup.png", 3)
sheet(tops, f"{R}/sheet_top.png", 3)

# Tumbled: battered and wrecked resting on a side face, two different sides each.
tiles = []
for turn, tip in ((30, (90, 0)), (-35, (0, 90))):
    col = cabin()
    for i, (case, scale) in enumerate(CASES):
        for k, state in enumerate(STATES[1:]):
            put(col, case, scale, state, (-1.9, -0.95)[k] if i == 0 else (0.35, 1.9)[k], 0.0, turn, tip)
    path = f"{R}/side_{tip[0]}_{tip[1]}.png"
    rk.shoot(path, (0.0, -3.6, 1.6), (0.0, 0.0, 0.3), 30)
    tiles.append(path)
sheet(tiles, f"{R}/sheet_sides.png", 1)
