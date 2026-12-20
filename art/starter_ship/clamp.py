"""Cargo clamp of the starter ship (#371): a chunky yellow ratchet-strap frame for one 0.5 m case.

    clamp   floor plate, a back frame with a sign, two side posts and the node `latch`: a striped strap
            bar with its ratchet buckle that swings about a vertical pin on the left side post

Frame: origin on the floor under the case centre. The game turns the model's glTF -Z to the restraint's
forward (`restraint::mount_restraint`), so the open side (where the case goes in) is Blender +Y and the
back frame is Blender -Y. The case slot is 0.5 m with 0.07 m play to each side post.

Latch: closed (0 deg) it lies along +X over the middle of the case top; open (-90 deg about Blender +Z =
glTF +Y) it swings back over the left rail toward the back frame. `restraint::drive_latch` animates it.

Run: blender -b -t 2 --python-exit-code 1 -P art/starter_ship/clamp.py -- --out content/ship/starter_trial
     [--renders <dir outside the repo>]
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "home_run"))
import relay_kit as rk  # noqa: E402
from relay_kit import DARK, METAL, PALE, WARM, Part, PivotPart, colour, text  # noqa: E402

YELLOW = colour("#f2c230")
STRAP = colour("#e08a1e")
INK = colour("#23272c")

H = 0.25                     # half edge of the small case
FLOOR = 0.04                 # floor plate thickness
POST_X = 0.36                # side posts (the case is 0.25 + 0.07 play + 0.04 half post)
BACK_Y = -0.36               # back frame plane (Blender -Y = toward the wall)
BAR_Z = 0.58                 # strap bar height: just over the case top (0.50 + plate)
LATCH_PIVOT = (-POST_X, 0.0, BAR_Z)


def clamp():
    p = Part("clamp", "prop")
    p.box((-0.52, -0.42, 0), (0.52, 0.46, FLOOR), DARK)                           # floor plate
    for x0 in (-0.50, -0.30, -0.10, 0.10, 0.30):                                  # hazard chevrons on the plate lip
        p.box((x0, 0.38, FLOOR), (x0 + 0.1, 0.46, FLOOR + 0.006), YELLOW)
    # Back frame, outside the strap bar's swing: two tall posts, a top beam, a low panel with a sign.
    for sx in (-1, 1):
        p.box((sx * 0.46 - 0.035, BACK_Y - 0.035, FLOOR), (sx * 0.46 + 0.035, BACK_Y + 0.035, 0.785), YELLOW)
    p.box((-0.50, BACK_Y - 0.04, 0.74), (0.50, BACK_Y + 0.04, 0.80), YELLOW)
    p.box((-0.43, BACK_Y - 0.015, FLOOR), (0.43, BACK_Y + 0.015, 0.46), PALE)
    text(p, "STRAP IT", (0, BACK_Y + 0.016, 0.33), (1, 0, 0), (0, 0, 1), 0.075, INK)
    text(p, "OR LOSE IT", (0, BACK_Y + 0.016, 0.22), (1, 0, 0), (0, 0, 1), 0.06, INK)
    # Side posts: the pin (left) and the ratchet catch (right), low rails between them and the back.
    for sx in (-1, 1):
        cx = sx * POST_X
        p.box((cx - 0.04, -0.04, FLOOR), (cx + 0.04, 0.04, BAR_Z - 0.03), YELLOW)
        p.box((cx - 0.03, BACK_Y, FLOOR), (cx + 0.03, -0.04, 0.16), YELLOW)
    p.cylinder((-POST_X, 0, BAR_Z - 0.03), 0.022, 0.09, METAL, segments=8)        # hinge pin
    p.box((POST_X - 0.05, -0.05, BAR_Z - 0.04), (POST_X + 0.05, 0.05, BAR_Z - 0.03 + 0.005), DARK)  # catch saddle
    p.sphere((POST_X, 0, BAR_Z - 0.10), 0.025, WARM, "glow", segments=6)

    latch = PivotPart("latch", "latch", LATCH_PIVOT, hinge_axis_gltf=[0, 1, 0], hinge_axis_blender=[0, 0, 1],
                      closed_deg=0.0, open_deg=-90.0)
    latch.box((-0.04, -0.045, -0.02), (2 * POST_X + 0.04, 0.045, 0.025), STRAP)   # the strap over the case
    for k in range(6):                                                            # black stripes
        x0 = 0.08 + k * 0.1
        latch.box((x0, -0.048, -0.023), (x0 + 0.045, 0.048, 0.028), DARK)
    latch.box((0.42, -0.07, 0.02), (0.58, 0.07, 0.07), DARK)                      # ratchet buckle
    latch.box((0.44, 0.07, 0.03), (0.56, 0.16, 0.05), METAL)                      # its handle toward the walker
    latch.cylinder((0, 0, -0.02), 0.05, 0.06, DARK, segments=10)
    p.children.append(latch)
    return p


MODELS = {"clamp": (clamp, (-0.52, -0.42, 0.52, 0.46))}

rk.kit.run(MODELS, "content/ship/starter_trial")
