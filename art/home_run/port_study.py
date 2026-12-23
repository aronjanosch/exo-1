"""Two fast layout studies of the dispatch yard as blockout boxes, rendered from the same approach
camera and from the desk, to pick one before detailing (#351). Throwaway: the choice and the reason
are in the module docstring of port.py and in the lane report; nothing here is exported.

    blender -b -P art/home_run/port_study.py -- --renders DIR
"""

import argparse
import math
import os
import sys

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import port_preview as pv  # noqa: E402
import yardkit as yk  # noqa: E402
from yardkit import PALE, PALE_D, TEAL, TEAL_D, WARM  # noqa: E402

ck = yk.ck


def hoist(x, y, arm_x0, arm_x1, ay):
    return [(x - 4, y - 4, x + 4, y + 4, 0, 34, TEAL), (arm_x0, ay - 1.8, arm_x1, ay + 1.8, 31.5, 35.5, TEAL),
            (arm_x1 - 6, ay - 1.8, arm_x1, ay + 1.8, 30.4, 31.5, PALE_D)]


# A: pedestrian street east of the pad, hoist behind it, arm reaches west over a north-east apron.
STUDY_A = {
    "desk": (22.0, -11.4),
    "boxes": [(18, -13.5, 26, -6.5, 3.2, 3.9, PALE), (30, -14, 44, -1, 0, 12.7, PALE), (44, -10, 58, 5, 0, 19, PALE),
              (30, 1, 42, 10, 0, 9.9, PALE), (30, -23, 38, -15.5, 0, 4.2, PALE), (18, -4, 26, 7, 0, 4.9, PALE_D),
              (12, 12, 60, 42, 0, 0.1, PALE_D), (12, 22, 80, 28, 0.1, 0.2, TEAL_D),
              (46, 34, 58, 42, 0, 5.4, TEAL), (-2, -41.5, 4, -34.5, 0, 26, TEAL), (12, -41.5, 18, -34.5, 0, 26, TEAL),
              ] + hoist(40, 14, 14, 62, 14),
}
# B: a hoist wall behind the ship's nose, counter north of the pad looking south, apron north-west.
STUDY_B = {
    "desk": (1.0, 17.5),
    "boxes": [(-4, 16, 6, 24, 3.2, 3.9, PALE), (17, -4, 25, 7, 0, 4.9, PALE_D), (-62, -10, -40, 10, 0, 12, PALE),
              (-62, 10, -44, 30, 0, 19, PALE), (-40, -22, -28, -8, 0, 8.4, PALE), (-40, 26, 0, 50, 0, 0.1, PALE_D),
              (28, -41.5, 34, -34.5, 0, 26, TEAL), (40, -41.5, 46, -34.5, 0, 26, TEAL),
              ] + hoist(-52, 34, -62, -16, 34),
}


def build(study):
    col = ck.fresh_collection("study")
    p = yk.Part("study", "yard")
    for x0, y0, x1, y1, z0, z1, rgb in study["boxes"]:
        p.box((x0, y0, z0), (x1, y1, z1), rgb)
    p.build(col)
    pv.ship_stand_in(col)
    pv.walker(col, (study["desk"][0] + 2.0, study["desk"][1] + 0.5), "walker")
    g = bpy.ops.mesh.primitive_plane_add(size=2000, location=(0, 0, -0.01))
    g = bpy.context.active_object
    for c in g.users_collection:
        c.objects.unlink(g)
    col.objects.link(g)
    gm = bpy.data.materials.new("Ground")
    gm.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (*pv.GROUND, 1)
    g.data.materials.append(gm)
    return col


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:]
    ap = argparse.ArgumentParser()
    ap.add_argument("--renders", required=True)
    ap.add_argument("--views", default="approach_600m,desk_eye,top")
    args = ap.parse_args(argv)
    os.makedirs(args.renders, exist_ok=True)
    for name, study in (("study_A", STUDY_A), ("study_B", STUDY_B)):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        col = build(study)
        dx, dy = study["desk"]
        pv.VIEWS["desk_eye"] = ((dx, dy, 1.7), (0, 0, 1.6), 22, (960, 540))
        pv.render_all(col, {}, args.renders, args.views.split(","), moods=("day",), prefix=name + "_", samples=16)
