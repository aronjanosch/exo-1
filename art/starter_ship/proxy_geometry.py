"""Proxy geometry of the starter-ship trial (#365): boxes only, no Blender.

Writes the shared manifest `content/ship/starter_trial/geometry.json` in the format of
`content/ship/starter_trial/README.md`, so the code lanes can walk, fly and load cargo before the
Blender hull (#366, `art/starter_ship/hull.py`) exists. The hull script writes the same file
with the same names; this one stays as the fallback and as the reference for the format.

Ship body frame (game): x starboard, y up, z aft (the bow looks along -z), metres. Origin on the
support plane (bottom of the landing feet) under the main-deck centre. Main-deck floor top 4.10,
lower-deck floor top 1.20 (the study's 0 and -2.90, lifted by 4.10).

  python3 art/starter_ship/proxy_geometry.py --out content/ship/starter_trial/geometry.json
"""
import argparse
import json
import math
from pathlib import Path

MAIN = 4.10          # main-deck floor top
LOWER = 1.20         # lower-deck floor top
SLAB = 0.25          # floor thickness
CEIL = MAIN + 2.80   # main-deck ceiling
WALL = 0.25
HALF_W = 3.60        # inner half width
BOW = -14.0          # inner face of the bow wall
STERN = 14.0         # lower-deck aft edge = ramp hinge line
BULKHEAD = 4.0       # lower deck: reactor service forward of it, cargo bay aft of it
MAIN_AFT = 4.6       # aft edge of the main deck (the gallery over the cargo bay)
STAIR_X = (1.2, 3.6)  # stair band along the starboard wall
STAIR_FOOT = 10.0    # z of the stair foot on the lower deck
DOOR_W, DOOR_H = 1.6, 2.2
RAMP_W = 2.9
RAMP_LEN = 3.45
VOL_DROP = 0.3     # cabin volumes reach this far below their floor top


def box(name, lo, hi, kind, colour, draw=True, rot=None):
    c = [(a + b) / 2 for a, b in zip(lo, hi)]
    s = [b - a for a, b in zip(lo, hi)]
    d = {"name": name, "centre": [round(v, 4) for v in c], "size": [round(v, 4) for v in s], "kind": kind, "colour": colour, "draw": draw}
    if rot:
        d["rot"] = [round(v, 6) for v in rot]
    return d


def quat_x(deg):
    h = math.radians(deg) / 2
    return [math.sin(h), 0.0, 0.0, math.cos(h)]


def build():
    W = HALF_W
    boxes = []
    # Floors.
    boxes.append(box("lower_floor", [-W, LOWER - SLAB, -2.0], [W, LOWER, STERN], "floor", "floor"))
    boxes.append(box("main_floor", [-W, MAIN - SLAB, BOW], [W, MAIN, MAIN_AFT], "floor", "floor"))
    # Shell: sides over both levels, roof, bow, the lower deck's forward wall, stern wall around the ramp opening.
    for s, n in ((-1, "port"), (1, "stbd")):
        x0, x1 = (W, W + WALL) if s > 0 else (-W - WALL, -W)
        # The port side has the mess window: drawn as glass between 5.0 and 6.2 m, from z -6 to -1.
        if s < 0:
            boxes.append(box(f"side_{n}_aft", [x0, LOWER - SLAB, -1.0], [x1, CEIL + WALL, STERN + WALL], "wall", "hull"))
            boxes.append(box(f"side_{n}_lower", [x0, LOWER - SLAB, -2.0 - WALL], [x1, MAIN - SLAB, -1.0], "wall", "hull"))
            boxes.append(box(f"side_{n}_fwd", [x0, MAIN - SLAB, BOW - WALL], [x1, CEIL + WALL, -6.0], "wall", "hull"))
            boxes.append(box(f"side_{n}_sill", [x0, MAIN - SLAB, -6.0], [x1, 5.0, -1.0], "wall", "hull"))
            boxes.append(box(f"side_{n}_head", [x0, 6.2, -6.0], [x1, CEIL + WALL, -1.0], "wall", "hull"))
            boxes.append(box("window_mess", [x0 + 0.1, 5.0, -6.0], [x1 - 0.1, 6.2, -1.0], "glass", "glass"))
        else:
            boxes.append(box(f"side_{n}_aft", [x0, LOWER - SLAB, -2.0], [x1, CEIL + WALL, STERN + WALL], "wall", "hull"))
            boxes.append(box(f"side_{n}_fwd", [x0, MAIN - SLAB, BOW - WALL], [x1, CEIL + WALL, -2.0], "wall", "hull"))
    boxes.append(box("roof", [-W - WALL, CEIL, BOW - WALL], [W + WALL, CEIL + WALL, STERN + WALL], "roof", "hull"))
    # Bow: a sill and a lintel around the big bridge window, glass between.
    boxes.append(box("bow_sill", [-W, MAIN, BOW - WALL], [W, MAIN + 0.9, BOW], "wall", "hull"))
    boxes.append(box("bow_lintel", [-W, CEIL - 0.5, BOW - WALL], [W, CEIL, BOW], "wall", "hull"))
    boxes.append(box("window_bridge", [-W, MAIN + 0.9, BOW - WALL + 0.1], [W, CEIL - 0.5, BOW - 0.1], "glass", "glass"))
    boxes.append(box("lower_fwd_wall", [-W, LOWER, -2.0 - WALL], [W, MAIN - SLAB, -2.0], "wall", "hull"))
    # Belly under the main deck forward of the lower deck (outside, closes the hull's underside).
    boxes.append(box("belly_fwd", [-W - WALL, MAIN - SLAB - 0.3, BOW - WALL], [W + WALL, MAIN - SLAB, -2.0 - WALL], "wall", "hull"))
    # Stern wall with the ramp opening (x +-RAMP_W/2 + 0.1, from the lower floor to 4.5 m).
    op = RAMP_W / 2 + 0.1
    boxes.append(box("stern_port", [-W - WALL, LOWER, STERN], [-op, CEIL, STERN + WALL], "wall", "hull"))
    boxes.append(box("stern_stbd", [op, LOWER, STERN], [W + WALL, CEIL, STERN + WALL], "wall", "hull"))
    boxes.append(box("stern_head", [-op, 4.5, STERN], [op, CEIL, STERN + WALL], "wall", "hull"))
    # Bulkhead between cargo bay and reactor service, with the service doorway in the middle.
    hd = DOOR_W / 2
    boxes.append(box("bulkhead_port", [-W, LOWER, BULKHEAD - 0.1], [-hd, MAIN - SLAB, BULKHEAD + 0.1], "wall", "inner"))
    boxes.append(box("bulkhead_stbd", [hd, LOWER, BULKHEAD - 0.1], [STAIR_X[0] - 0.05, MAIN - SLAB, BULKHEAD + 0.1], "wall", "inner"))
    boxes.append(box("bulkhead_head", [-hd, LOWER + DOOR_H, BULKHEAD - 0.1], [hd, MAIN - SLAB, BULKHEAD + 0.1], "wall", "inner"))
    # The gallery rail at the main deck's aft edge, open where the stair arrives.
    boxes.append(box("gallery_rail", [-W, MAIN, MAIN_AFT - 0.08], [STAIR_X[0] - 0.05, MAIN + 1.1, MAIN_AFT + 0.08], "rail", "accent"))
    # Stair: one tilted slab with a continuous top face from the lower floor to the gallery edge.
    rise = MAIN - LOWER
    run = STAIR_FOOT - MAIN_AFT
    ang = math.atan2(rise, run)
    length = math.hypot(rise, run) + 0.6  # runs 0.6 m on below the lower floor at the foot
    th = 0.3
    # Top face passes through (STAIR_FOOT, LOWER) and (MAIN_AFT, MAIN); the slab hangs under it.
    mid_z = (STAIR_FOOT + MAIN_AFT) / 2 + 0.3 * math.cos(ang)
    mid_y = (LOWER + MAIN) / 2 - 0.3 * math.sin(ang)
    cy = mid_y - th / 2 * math.cos(ang)
    cz = mid_z - th / 2 * math.sin(ang)
    sx = STAIR_X[1] - STAIR_X[0]
    st = {"name": "stair", "centre": [round((STAIR_X[0] + STAIR_X[1]) / 2, 4), round(cy, 4), round(cz, 4)], "size": [round(sx, 4), th, round(length, 4)], "kind": "stair", "colour": "accent", "draw": True, "rot": [round(v, 6) for v in quat_x(math.degrees(ang))]}
    boxes.append(st)
    # Stair rail on its inboard side, 1.0 m over the treads (a tilted slab parallel to the stair).
    rail_c = [STAIR_X[0] - 0.05, mid_y + 0.55 * math.cos(ang), mid_z + 0.55 * math.sin(ang)]
    boxes.append({"name": "stair_rail", "centre": [round(v, 4) for v in rail_c], "size": [0.1, 1.1, round(math.hypot(rise, run) - 0.6, 4)], "kind": "rail", "colour": "accent", "draw": True, "rot": [round(v, 6) for v in quat_x(math.degrees(ang))]})
    # Landing feet: four pads from the support plane up to the hull.
    for x in (-3.0, 3.0):
        boxes.append(box(f"foot_fwd_{'p' if x < 0 else 's'}", [x - 0.4, 0.0, -10.4], [x + 0.4, MAIN - SLAB - 0.3, -9.6], "foot", "dark"))
        boxes.append(box(f"foot_aft_{'p' if x < 0 else 's'}", [x - 0.4, 0.0, 10.6], [x + 0.4, LOWER - SLAB, 11.4], "foot", "dark"))
    # Bridge furniture: the helm console (collides, low).
    boxes.append(box("helm_console", [-1.0, MAIN, BOW], [1.0, MAIN + 0.9, BOW + 0.9], "furniture", "inner"))

    # Volumes start VOL_DROP below their floor top: entering asks for feet 0.2 m inside a volume.
    volumes = [
        {"name": "lower_deck", "min": [-W, LOWER - VOL_DROP, -2.0], "max": [W, MAIN - SLAB, STERN]},
        {"name": "cargo_bay", "min": [-W, LOWER - VOL_DROP, BULKHEAD], "max": [W, CEIL, STERN]},
        {"name": "main_deck", "min": [-W, MAIN - VOL_DROP, BOW], "max": [W, CEIL, MAIN_AFT]},
    ]
    ramp_drop = math.degrees(math.asin(LOWER / RAMP_LEN))
    anchors = {
        "player_start": {"at": [7.0, 0.0, 31.0], "forward": [-0.2, 0.0, -1.0]},
        "case_small": {"at": [2.6, 0.0, 22.5], "forward": [0.0, 0.0, -1.0]},
        "case_medium": {"at": [-2.8, 0.0, 22.5], "forward": [0.0, 0.0, -1.0]},
        "seat": {"at": [0.0, MAIN, BOW + 2.2], "forward": [0.0, 0.0, -1.0]},
        "seat_stand": {"at": [0.0, MAIN, BOW + 3.4], "forward": [0.0, 0.0, -1.0]},
        "ramp_hinge": {"at": [0.0, LOWER, STERN + WALL], "forward": [0.0, 0.0, 1.0], "size": [RAMP_W, RAMP_LEN, 0.12]},
        "ramp_lowered_deg": {"at": [ramp_drop, 0.0, 0.0]},
        "ramp_control_outside": {"at": [2.75, 1.5, STERN + WALL + 0.12], "forward": [0.0, 0.0, 1.0]},
        "ramp_control_inside": {"at": [2.4, LOWER + 1.2, STERN - 0.15], "forward": [0.0, 0.0, -1.0]},
        "door_service": {"at": [0.0, LOWER, BULKHEAD], "forward": [0.0, 0.0, 1.0], "size": [DOOR_W, DOOR_H, 0.12]},
        "clamp": {"at": [-2.6, LOWER, 9.0], "forward": [1.0, 0.0, 0.0]},
        "window_mess": {"at": [-W, 5.6, -3.5], "forward": [-1.0, 0.0, 0.0], "size": [5.0, 1.2, 0.0]},
        "window_bridge": {"at": [0.0, MAIN + 2.1, BOW], "forward": [0.0, 0.0, -1.0], "size": [7.2, 1.4, 0.0]},
        "stair_foot": {"at": [2.4, LOWER, STAIR_FOOT + 0.8], "forward": [0.0, 0.0, -1.0]},
        "stair_top": {"at": [2.4, MAIN, MAIN_AFT - 0.8], "forward": [0.0, 0.0, -1.0]},
        "mess": {"at": [-2.0, MAIN, -3.5], "forward": [-1.0, 0.0, 0.0]},
        "reactor_service": {"at": [0.0, LOWER, 0.5], "forward": [0.0, 0.0, -1.0]},
        "cargo_bay": {"at": [0.0, LOWER, 9.0], "forward": [0.0, 0.0, -1.0]},
    }
    return {
        "_comment": "Starter-ship trial geometry (#365). Written by art/starter_ship/proxy_geometry.py (proxy) or art/starter_ship/hull.py (Blender). Format: content/ship/starter_trial/README.md. Do not edit by hand.",
        "version": 1,
        "source": "proxy",
        "main_deck": MAIN,
        "lower_deck": LOWER,
        "model": None,
        "boxes": boxes,
        "volumes": volumes,
        "anchors": anchors,
    }


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    Path(a.out).write_text(json.dumps(build(), indent=1) + "\n")
    print(f"wrote {a.out}")
