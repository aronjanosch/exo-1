"""Review renders for the dispatch yard: builds layout.json from the exported .glb files, adds stand-ins
for the ship (hull boxes from ship.rs) and a 1.8 m walker, and renders the fixed views in daylight and
at dusk. Writes nothing into the repo.

    blender -b -P art/home_run/port_preview.py -- --renders DIR [--content content/home_run/port] [--views a,b]
"""

import argparse
import json
import math
import os
import sys

import bpy
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import yardkit as yk  # noqa: E402

ck = yk.ck
ORANGE = yk.colour("#f28026")
GROUND = (0.30, 0.27, 0.22)

# name: (camera location, target, lens mm, size)
VIEWS = {
    "approach_600m": ((-420, -430, 120), (25, 5, 14), 70, (960, 540)),
    "final": ((-130, -120, 32), (22, 4, 8), 35, (960, 540)),
    "three_quarter": ((-62, -72, 16), (34, 6, 15), 24, (960, 540)),
    "counter_eye": ((22, -11.4, 1.7), (0, 0, 1.6), 22, (960, 540)),
    "counter_board": ((22, -11.4, 1.7), (22, -13.1, 1.9), 30, (960, 540)),
    "ramp_walk": ((7.0, 0.0, 1.7), (24, 1.0, 1.6), 24, (960, 540)),
    "street_north": ((27.5, -4.0, 1.7), (28.0, 14.0, 3.5), 24, (960, 540)),
    "top": ((26, 4, 130), (26, 4, 0), 35, (960, 540)),
    "beacon": ((-16, -70, 6), (8, -38, 14), 28, (960, 540)),
}


def ship_stand_in(col):
    """The ship as boxes: cabin 4.6 x 8 x 3.1 on the pad, nose west, ramp east (see ship.rs)."""
    p = yk.Part("ship_stand_in", "yard")
    p.box((-4.15, -2.3, 0.05), (4.15, 2.3, 3.2), ORANGE)
    p.box((-4.6, -1.5, 0.0), (-4.15, 1.5, 0.05 + 2.0), yk.colour("#27343a"), "glass")
    ramp = [(4.0, 0.3), (6.6, -0.5), (6.6, -0.3), (4.0, 0.5)]
    p.prism(ramp, -1.5, 1.5, yk.colour("#8d8d93"), plane="XZ")
    obj = p.build(col)
    return obj


def walker(col, at, name):
    p = yk.Part(name, "yard")
    p.cylinder((at[0], at[1], 0.0), 0.35, 1.8, yk.colour("#6fb8ff"), segments=12)
    p.sphere((at[0], at[1], 1.85), 0.2, yk.colour("#e0b090"))
    p.build(col)


def sky(scene, dusk):
    world = bpy.data.worlds.get("Sky") or bpy.data.worlds.new("Sky")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.05, 0.05, 0.13, 1) if dusk else (0.45, 0.55, 0.75, 1)
    bg.inputs["Strength"].default_value = 0.6 if dusk else 1.0
    scene.world = world


def sun(col, dusk):
    s = bpy.data.objects.new("Sun", bpy.data.lights.new("Sun", "SUN"))
    s.rotation_euler = (math.radians(78 if dusk else 52), 0, math.radians(-110 if dusk else -35))
    s.data.energy = 1.4 if dusk else 3.2
    s.data.color = (1.0, 0.55, 0.3) if dusk else (1.0, 0.96, 0.9)
    col.objects.link(s)


def work_lights(col, layout):
    """A handful of real lights, as the app will have: counter, shed, apron, hoist cab."""
    spots = [((22, -9.5, 3.0), 600), ((21.5, 1.5, 4.2), 700), ((30, 22, 7), 1500), ((36, 14, 24), 2500), ((14, 19, 7.5), 700)]
    for at, w in spots:
        light = bpy.data.objects.new("work_light", bpy.data.lights.new("work_light", "POINT"))
        light.data.energy = w
        light.data.color = (1.0, 0.7, 0.4)
        light.data.shadow_soft_size = 0.5
        light.location = at
        col.objects.link(light)


def render_setup(scene, samples):
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_denoising = True
    try:
        scene.cycles.denoiser = "OPENIMAGEDENOISE"
    except TypeError:
        pass
    scene.view_settings.view_transform = "AgX"


def build(content, with_stand_ins=True):
    col = ck.fresh_collection("yard")
    layout = json.load(open(os.path.join(content, "layout.json")))
    for pc in layout["pieces"]:
        ck.place(content, pc["model"], pc["at"][0], pc["at"][1], pc["at"][2], pc["turn_deg"], col)
    if with_stand_ins:
        ship_stand_in(col)
        a = layout["anchors"]
        walker(col, (a["pickups"][0]["at"][0] - 1.2, a["pickups"][0]["at"][1] + 0.5), "walker_a")
    ground = bpy.data.objects.new("ground", bpy.data.meshes.new("ground"))
    bpy.ops.mesh.primitive_plane_add(size=2000, location=(0, 0, -0.01))
    g = bpy.context.active_object
    for c in g.users_collection:
        c.objects.unlink(g)
    col.objects.link(g)
    gm = bpy.data.materials.new("Ground")
    gm.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (*GROUND, 1)
    g.data.materials.append(gm)
    bpy.data.objects.remove(ground)
    return col, layout


def shoot(col, path, loc, target, lens, size):
    cam = bpy.data.objects.new("Cam", bpy.data.cameras.new("Cam"))
    col.objects.link(cam)
    cam.location = loc
    cam.rotation_euler = (Vector(target) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    cam.data.lens = lens
    cam.data.clip_end = 4000
    scene = bpy.context.scene
    scene.camera = cam
    scene.render.resolution_x, scene.render.resolution_y = size
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(cam)


def render_all(col, layout, out, views, moods=("day", "dusk"), prefix="", samples=24):
    scene = bpy.context.scene
    render_setup(scene, samples)
    for mood in moods:
        dusk = mood == "dusk"
        for o in [o for o in col.objects if o.type == "LIGHT"]:
            bpy.data.objects.remove(o)
        sky(scene, dusk)
        sun(col, dusk)
        if dusk:
            work_lights(col, layout)
        for name in views:
            if dusk and name in ("approach_600m", "top", "ramp_walk", "street_north"):
                continue
            loc, target, lens, size = VIEWS[name]
            shoot(col, f"{out}/{prefix}{name}_{mood}.png", loc, target, lens, size)
            print(f"RENDER {out}/{prefix}{name}_{mood}.png")


if __name__ == "__main__":
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--renders", required=True)
    ap.add_argument("--content", default="content/home_run/port")
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--moods", default="day,dusk")
    ap.add_argument("--samples", type=int, default=24)
    args = ap.parse_args(argv)
    os.makedirs(args.renders, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    col, layout = build(args.content)
    render_all(col, layout, args.renders, args.views.split(","), args.moods.split(","), samples=args.samples)
