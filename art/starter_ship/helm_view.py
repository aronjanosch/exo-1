"""Starter-ship helm (#369): the pilot's view from the seated eye, measured like the ship study (#266).

  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/helm_view.py -- \
      --hull content/ship/starter_trial/hull.glb --helm content/ship/starter_trial/helm.glb \
      [--seat 0,4.1,-11.8] [--json <out.json>]

Imports both glb files (Blender convention: hull origin at the main-deck centre floor top, helm origin
at the seat's floor point), casts rays from the seated eye against everything but glass and prints:
- the open share of the study's fan (azimuth -50..50, elevation -25..20, 5 deg steps, 60 m rays),
- the open share of the game's seated camera frustum (vertical FOV 75 deg at 16:9, pitch -6 deg),
- the steepest clear look-down ahead and to the sides, and from it where the ground shows ahead
  when parked, hovering level at 20 m and in a 10 deg nose-down approach at 20 m.
Comparison data only (the study had 83 % and 13.8 m); no pass/fail.
"""
import argparse
import json
import math
import sys

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

EYE_ABOVE_DECK = 1.35    # helm.rs EYE_ABOVE_DECK
EYE_AHEAD = 0.05         # helm.rs EYE_AHEAD
PITCH_DEG = -6.0         # helm.rs PITCH_DEG
MAIN_DECK = 4.10         # support plane is 4.10 m below the main deck


def load(path, dx=0.0):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.data.objects if o not in before]
    for o in new:
        if o.parent is None:
            o.location.x += dx
    bpy.context.view_layer.update()
    return [o for o in new if o.type == 'MESH']


def opaque_bvh(objs, drop=None):
    """drop: (min, max) Blender box; triangles of non-helm objects with their centre inside are left out."""
    verts, tris, owner = [], [], []
    for o in objs:
        glass = any(s.material and 'glass' in s.material.name.lower() for s in o.material_slots)
        me = o.data
        me.calc_loop_triangles()
        base = len(verts)
        verts.extend(o.matrix_world @ v.co for v in me.vertices)
        for t in me.loop_triangles:
            mat = o.material_slots[t.material_index].material if o.material_slots else None
            if glass and mat and 'glass' in mat.name.lower():
                continue
            if drop and not o.name.startswith('starter_helm'):
                c = sum((o.matrix_world @ me.vertices[i].co for i in t.vertices), Vector()) / 3
                if all(drop[0][k] <= c[k] <= drop[1][k] for k in range(3)):
                    continue
            tris.append((base + t.vertices[0], base + t.vertices[1], base + t.vertices[2]))
            owner.append(f'{o.name}/{mat.name if mat else "-"}')
    return BVHTree.FromPolygons(verts, tris), owner


def ray(bvh, e, az, el, dist=60.0):
    a, l = math.radians(az), math.radians(el)
    d = Vector((math.cos(a) * math.cos(l), math.sin(a) * math.cos(l), math.sin(l)))
    return bvh.ray_cast(e, d, dist)


def main():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument('--hull', required=True)
    ap.add_argument('--helm')
    ap.add_argument('--seat', default='0,4.1,-11.8', help='seat anchor, game ship frame')
    ap.add_argument('--json')
    ap.add_argument('--no-hull-console', action='store_true', help="leave out the hull's helm_console placeholder (helm.glb replaces it)")
    ap.add_argument('--eye', type=float, default=EYE_ABOVE_DECK, help='eye above the deck, m')
    a = ap.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sx, sy, sz = (float(v) for v in a.seat.split(','))
    seat_b = Vector((-sz, -sx, sy - MAIN_DECK))   # game (x starboard, y up, z aft) -> Blender (x bow, y port, z up)
    objs = load(a.hull)
    if a.helm:
        before = set(bpy.data.objects)
        objs += load(a.helm)
        # The helm's origin is the seat: move its new roots there.
        for o in bpy.data.objects:
            if o not in before and o.parent is None:
                o.location += seat_b
        bpy.context.view_layer.update()
    drop = (seat_b + Vector((1.25, -1.05, -0.01)), seat_b + Vector((2.15, 1.05, 0.9))) if a.no_hull_console else None
    bvh, owner = opaque_bvh(objs, drop)
    out = {'hull_console_placeholder': 'left out' if drop else 'kept'}
    eye = seat_b + Vector((EYE_AHEAD, 0.0, a.eye))
    ground_below_eye = eye.z + MAIN_DECK
    out |= {'eye_blender': [round(v, 3) for v in eye], 'eye_above_ground_parked_m': round(ground_below_eye, 2)}

    # The eye itself: room around the head.
    near = min((bvh.find_nearest(eye)[3] or 99.0), 99.0)
    out['eye_clearance_m'] = round(near, 3)

    # Study fan.
    blockers = {}
    n = ok = 0
    for az in range(-50, 51, 5):
        for el in range(-25, 21, 5):
            n += 1
            hit = ray(bvh, eye, az, el)
            if hit[0] is None:
                ok += 1
            else:
                k = owner[hit[2]]
                blockers[k] = blockers.get(k, 0) + 1
    out['study_fan_open_share'] = round(ok / n, 3)
    out['study_fan_blockers'] = dict(sorted(blockers.items(), key=lambda kv: -kv[1]))

    # The game's seated camera frustum.
    vf = 75.0
    hf = math.degrees(2 * math.atan(math.tan(math.radians(vf / 2)) * 16 / 9))
    n = ok = 0
    az = -hf / 2
    while az <= hf / 2 + 1e-6:
        el = PITCH_DEG - vf / 2
        while el <= PITCH_DEG + vf / 2 + 1e-6:
            n += 1
            ok += ray(bvh, eye, az, el)[0] is None
            el += 2.5
        az += 2.5
    out['camera_frustum'] = {'hfov_deg': round(hf, 1), 'vfov_deg': vf, 'pitch_deg': PITCH_DEG, 'open_share': round(ok / n, 3)}

    # Look-down: steepest clear ray (0.5 deg steps) at a few azimuths, and where the ground shows.
    down = {}
    for az in (0, 5, 20, 40):
        last = 0.0
        el = 0.0
        while el <= 80.0:
            if ray(bvh, eye, az, -el)[0] is not None:
                break
            last = el
            el += 0.5
        def ground_at(h, nose_down):
            ang = math.radians(max(last + nose_down, 0.5))
            return round(h / math.tan(ang), 1)
        down[az] = {
            'steepest_clear_deg': last,
            'ground_visible_from_m_parked': ground_at(ground_below_eye, 0.0),
            'hover_20m_level': ground_at(20.0, 0.0),
            'approach_20m_nose_down_10deg': ground_at(20.0, 10.0),
        }
    out['look_down'] = down
    # What stops the look-down just past its steepest clear ray (blocker and hit point, Blender frame).
    probes = {}
    for az in (0, 5, 20, 40):
        el = -(down[az]['steepest_clear_deg'] + 0.5)
        hit = ray(bvh, eye, az, el)
        if hit[0] is not None:
            probes[f'az{az}_el{el}'] = {'by': owner[hit[2]], 'at': [round(v, 2) for v in hit[0]], 'dist': round(hit[3], 2)}
    out['look_down_blockers'] = probes

    # #378: ground blind zone ahead, from the bow glass line (game z -14.0, Blender x +14.0), parked
    # and hovering level at 10 m and 20 m of support-plane height. Over a narrow centre band
    # (az -4..4, 1 deg) the best azimuth counts: a thin post on the nose line does not hide the
    # ground behind it for a pilot who leans an inch. Unknown (None) when nothing looks down there.
    bow_x = 14.0
    def steepest(az):
        last, el = None, 0.0
        while el <= 85.0:
            if ray(bvh, eye, az, -el)[0] is not None:
                break
            last = el
            el += 0.5
        return last
    centre = [s for s in (steepest(az) for az in range(-4, 5)) if s is not None]
    best = max(centre) if centre else None
    def ahead_of_bow(support_h):
        if not best:
            return None
        return round((eye.z + MAIN_DECK + support_h) / math.tan(math.radians(best)) - (bow_x - eye.x), 1)
    out['blind_zone'] = {
        'centre_band_steepest_clear_deg': best,
        'ground_hidden_ahead_of_bow_m': {'parked': ahead_of_bow(0.0), 'hover_10m': ahead_of_bow(10.0), 'hover_20m': ahead_of_bow(20.0)},
    }
    # Open view fan per elevation: share of azimuths -90..90 (2.5 deg) that see out, and the
    # furthest open azimuth to port (+) and starboard (-) reached without a gap over 10 deg.
    fan = {}
    for el in (10, 0, -10, -20, -30):
        azs = [a * 2.5 for a in range(-36, 37)]
        open_ = {a: ray(bvh, eye, a, el)[0] is None for a in azs}
        def reach(sign):
            far, gap = 0.0, 0.0
            for a in (x * 2.5 * sign for x in range(0, 37)):
                if open_[a]:
                    far, gap = abs(a), 0.0
                else:
                    gap += 2.5
                    if gap > 10.0:
                        break
            return far
        fan[str(el)] = {'open_share': round(sum(open_.values()) / len(azs), 3), 'port_deg': reach(1), 'starboard_deg': reach(-1)}
    out['view_fan'] = fan
    up = 0.0
    while up <= 80.0 and ray(bvh, eye, 0, up)[0] is None:
        up += 0.5
    out['steepest_clear_look_up_deg'] = up - 0.5
    print('HELM_VIEW', json.dumps(out, indent=1))
    if a.json:
        with open(a.json, 'w') as f:
            json.dump(out, f, indent=1)


main()
