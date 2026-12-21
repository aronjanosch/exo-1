"""Cargo deck rails of the starter ship (#382): one restraint spot, placed once per spot by the game.

    rail_spot   two flush floor rails under the case, yellow corner marks around the legal footprint,
                a dashed edge toward the crew path, and a short post by the wall carrying the node
                `latch`: a striped "snapper" arm with a round paddle

Frame: authored in ship axes (x starboard, y up, z aft; `ship()` turns them into Blender's) with the
origin on the deck at the middle of the footprint. The post stands outboard (-x, toward the port
wall), outside the footprint, so the arm never touches a case.

Latch (node `latch`, pivot on top of the post, hinge about ship x): built secured, lying level and
pointing aft along the wall (0 deg); open it stands straight up (-90 deg about glTF +X). Two shapes a
walker reads across the bay: a raised arm = free, a lowered arm = holding. The game drives it and a
lamp on the post (`restraint::drive_rail_latches`).

The spots themselves (ids, positions, footprint) are written to `rails.json` next to the model, so the
game's rules and the drawn marks come from one place.

Run: blender -b -t 2 --python-exit-code 1 -P art/starter_ship/rails.py -- --out content/ship/starter_trial
     [--renders <dir outside the repo>]
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "home_run"))
import relay_kit as rk  # noqa: E402
from relay_kit import DARK, METAL, Part, PivotPart, colour  # noqa: E402

YELLOW = colour("#f2c230")
INK = colour("#23272c")
PADDLE = colour("#e0742f")

DECK = 1.20                  # lower-deck floor top, ship frame (geometry.json `lower_deck`)
HALF_X, HALF_Z = 0.70, 0.80  # legal footprint: a 1 m case with 0.2 m to spare across, 0.3 m along
WALL_GAP = 0.30              # port wall (x -3.6) to the footprint's outboard edge: room for the post
POST_X = -HALF_X - 0.15      # post centre, outboard of the footprint
POST_H = 1.20                # pivot height: the lowered arm stays in view over a 1 m (medium) case
ARM = 0.62                   # arm length: up, the paddle is at 1.8 m, head height
MARK = 0.006                 # paint thickness on the deck
RAIL_H = 0.012               # flush rails: lower than the walker's step, cases slide over them

# The bay's spots along the port wall, clear of the crate stack (z < 5.3), the bay net (z > 12.2),
# the crew path down the middle and the stair (x > 1.1). Ship frame, floor points.
SPOTS = [
    {"id": "fore", "centre": [round(-3.6 + WALL_GAP + HALF_X, 3), DECK, 7.0], "half": [HALF_X, HALF_Z]},
    {"id": "aft", "centre": [round(-3.6 + WALL_GAP + HALF_X, 3), DECK, 9.9], "half": [HALF_X, HALF_Z]},
]


def ship(x, y, z):
    """Ship axes (x starboard, y up, z aft) to Blender (x, y = -z, z = up); glTF export turns it back."""
    return (x, -z, y)


def sbox(p, lo, hi, rgb, mat="paint"):
    a, b = ship(*lo), ship(*hi)
    p.box(tuple(min(u, v) for u, v in zip(a, b)), tuple(max(u, v) for u, v in zip(a, b)), rgb, mat)


def rail_spot():
    p = Part("rail_spot", "prop")
    # Two flush rails under the case (dark steel, yellow end caps), along the wall.
    for x in (-0.42, 0.42):
        sbox(p, (x - 0.045, 0, -HALF_Z), (x + 0.045, RAIL_H, HALF_Z), DARK)
        for z in (-HALF_Z, HALF_Z - 0.08):
            sbox(p, (x - 0.05, 0, z), (x + 0.05, RAIL_H + 0.004, z + 0.08), YELLOW)
    # Corner marks of the footprint.
    for sx in (-1, 1):
        for sz in (-1, 1):
            cx, cz = sx * HALF_X, sz * HALF_Z
            sbox(p, (min(cx, cx - sx * 0.3), 0, cz - 0.03), (max(cx, cx - sx * 0.3), MARK, cz + 0.03), YELLOW)
            z0, z1 = cz - sz * 0.03, cz - sz * 0.3          # starts where the first leg ends: no overlap
            sbox(p, (cx - 0.03, 0, min(z0, z1)), (cx + 0.03, MARK, max(z0, z1)), YELLOW)
    # Dashed edge toward the crew path.
    z = -HALF_Z + 0.42
    while z + 0.16 < HALF_Z - 0.3:
        sbox(p, (HALF_X - 0.03, 0, z), (HALF_X + 0.03, MARK, z + 0.16), YELLOW)
        z += 0.28
    # Post by the wall: foot plate, stem, pin.
    sbox(p, (POST_X - 0.11, 0, -0.11), (POST_X + 0.11, 0.03, 0.11), DARK)
    sbox(p, (POST_X - 0.05, 0.03, -0.05), (POST_X + 0.05, POST_H, 0.05), YELLOW)          # stem up to the pin
    p.cylinder(ship(POST_X - 0.07, POST_H, 0), 0.03, 0.14, METAL, segments=8, axis="X")

    latch = PivotPart("latch", "latch", ship(POST_X, POST_H, 0), hinge_axis_gltf=[1, 0, 0], hinge_axis_blender=[1, 0, 0],
                      closed_deg=0.0, open_deg=-90.0)

    def lbox(lo, hi, rgb, mat="paint"):
        sbox(latch, lo, hi, rgb, mat)

    lbox((-0.035, -0.04, -0.04), (0.035, 0.04, ARM - 0.1), YELLOW)          # the arm, lying aft
    for k in range(3):                                                    # black stripes
        z0 = 0.1 + k * 0.15
        lbox((-0.04, -0.045, z0), (0.04, 0.045, z0 + 0.06), INK)
    latch.cylinder(ship(-0.025, 0, ARM - 0.06), 0.11, 0.05, PADDLE, segments=12, axis="X")   # round paddle at the tip
    latch.cylinder(ship(0.025, 0, ARM - 0.06), 0.05, 0.012, INK, segments=10, axis="X")   # its dot, inboard face
    latch.cylinder(ship(-0.05, 0, 0), 0.05, 0.1, DARK, segments=10, axis="X")              # hub on the pin
    p.children.append(latch)
    return p


def write_spots(out):
    os.makedirs(out, exist_ok=True)
    data = {
        "_comment": "Written by art/starter_ship/rails.py (#382): restraint spots of the cargo deck, ship frame, floor points; half = footprint half size x, z (m). The game reads it (starter_ship::cargo) and places rail_spot.glb on each.",
        "model": "ship/starter_trial/rail_spot.glb",
        "spots": SPOTS,
    }
    with open(os.path.join(out, "rails.json"), "w") as f:
        json.dump(data, f, indent=2)
        f.write("\n")


MODELS = {"rail_spot": (rail_spot, (POST_X - 0.15, -HALF_Z - 0.05, HALF_X + 0.05, HALF_Z + 0.05))}

if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--out") + 1] if "--out" in argv else "content/ship/starter_trial"
    write_spots(out)
    rk.kit.run(MODELS, "content/ship/starter_trial")
