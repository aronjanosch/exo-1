"""Starter-ship interior dressing (#370): every part in the GAME ship body frame, no Blender.

The hull (#366, hull_layout.py) owns the structure: floors, walls, glass, ribs, stair, sill. This file
adds what makes the old freighter readable on foot: the mess (table, benches, the coffee machine),
signs and arrows at the route's decisions, paired pipe runs, the power cables from the reactor
through junction box JB-1 to the engines, the fire extinguisher, a wide hazard band at the ramp, repair panels, lamp fixtures, emissive edge strips,
the local lights and the furniture colliders.

Same frame and helpers as hull_layout (x starboard, y up, z aft, origin on the support plane);
Blender is reached with hull_layout.g2b. Clear zones and walkways for the checks are listed here too.
"""
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import hull_layout as H  # noqa: E402

MAIN, LOWER, CEIL, HW = H.MAIN, H.LOWER, H.CEIL, H.HW
LC = H.MAIN - H.SLAB          # lower-deck ceiling (underside of the main floor)
LIFT = 0.005                  # decals stand this far off the surface they sit on (no z-fighting)

PARTS = []    # dicts: name, mat, centre, size, rot | verts, faces; collide: bool
SIGNS = []    # dicts: name, text, centre, n (normal toward the reader), t (text up), h (letter height), plate, arrow
LIGHTS = []   # dicts: name, at, colour, lumens, range, shadows


def box(name, lo, hi, mat, collide=False):
    c = tuple((a + b) / 2 for a, b in zip(lo, hi))
    s = tuple(b - a for a, b in zip(lo, hi))
    assert min(s) > 0, (name, lo, hi)
    PARTS.append(dict(name=name, mat=mat, centre=c, size=s, rot=H.IDQ, collide=collide))


def obox(name, centre, size, rot, mat, collide=False):
    PARTS.append(dict(name=name, mat=mat, centre=tuple(centre), size=tuple(size), rot=tuple(rot), collide=collide))


def mesh(name, verts, faces, mat):
    PARTS.append(dict(name=name, mat=mat, verts=list(verts), faces=list(faces), collide=False))


def prism(name, poly, axis, a0, a1, mat):
    def P(u, v, a):
        return {'x': (a, u, v), 'y': (u, a, v), 'z': (u, v, a)}[axis]
    n = len(poly)
    verts = [P(u, v, a0) for u, v in poly] + [P(u, v, a1) for u, v in poly]
    faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))] + [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    mesh(name, verts, faces, mat)


def ngon(cx, cy, r, n=8, phase=22.5):
    return [(cx + r * math.cos(math.radians(phase + 360 * i / n)), cy + r * math.sin(math.radians(phase + 360 * i / n))) for i in range(n)]


def pipe(name, a, b, r, mat, n=6):
    """Axis-aligned pipe from a to b (game points that differ in one axis only), n-sided."""
    axis = [i for i in range(3) if abs(a[i] - b[i]) > 1e-9]
    assert len(axis) == 1, (name, a, b)
    ax = 'xyz'[axis[0]]
    others = [i for i in range(3) if i != axis[0]]
    poly = ngon(a[others[0]], a[others[1]], r, n, 0.0 if n != 8 else 22.5)
    lo, hi = sorted((a[axis[0]], b[axis[0]]))
    prism(name, poly, ax, lo, hi, mat)


def seg_strap(name, a, b, width, thick, mat):
    """A flat strap from game point a to b, width across (horizontal, perpendicular), thickness `thick`."""
    d = [b[i] - a[i] for i in range(3)]
    L = math.sqrt(sum(v * v for v in d))
    u = [v / L for v in d]
    # local z along the strap; local x horizontal across it; local y = z x x
    side = (u[2], 0.0, -u[0])
    sl = math.hypot(side[0], side[2]) or 1.0
    side = (side[0] / sl, 0.0, side[2] / sl)
    up = (u[1] * side[2] - u[2] * side[1], u[2] * side[0] - u[0] * side[2], u[0] * side[1] - u[1] * side[0])
    c = [(a[i] + b[i]) / 2 for i in range(3)]
    verts = []
    for sz in (-1, 1):
        for sy in (-1, 1):
            for sx in (-1, 1):
                verts.append(tuple(c[i] + sx * width / 2 * side[i] + sy * thick / 2 * up[i] + sz * L / 2 * u[i] for i in range(3)))
    # vertex index = (sz, sy, sx) bits
    faces = [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
    mesh(name, verts, faces, mat)


def bolt(name, x, y, z, r, h, mat='metal', axis='y'):
    """Oversized hex bolt head standing on a surface, axis along +axis (or -axis for negative h)."""
    lo, hi = sorted((0.0, h))
    if axis == 'y':
        prism(name, ngon(x, z, r, 6, 0.0), 'y', y + lo, y + hi, mat)
    elif axis == 'x':
        prism(name, ngon(y, z, r, 6, 0.0), 'x', x + lo, x + hi, mat)
    else:
        prism(name, ngon(x, y, r, 6, 0.0), 'z', z + lo, z + hi, mat)


def sign(name, text, centre, n, t=(0.0, 1.0, 0.0), h=0.16, plate=None, arrow=None, mat='sign_ink', plate_mat='sign_plate'):
    """A sign: optional plate (w, h) on the surface at `centre`, text and arrow on the plate's face.

    `n` points to the reader, `t` is the text's up. arrow: None, or a direction in the sign plane
    ('up', 'down', 'left', 'right' as the reader sees it) drawn after the text."""
    SIGNS.append(dict(name=name, text=text, centre=tuple(centre), n=tuple(n), t=tuple(t), h=h, plate=plate, arrow=arrow, mat=mat, plate_mat=plate_mat))


def light(name, at, colour, lumens, rng, shadows=False):
    LIGHTS.append(dict(name=name, at=[round(v, 4) for v in at], colour=colour, lumens=lumens, range=rng, shadows=shadows))


def lamp(name, at, size=(0.9, 0.08, 0.25), mat='lamp_warm'):
    """Ceiling lamp fixture: a dark housing with an emissive face below it (at = face centre)."""
    x, y, z = at
    sx, sy, sz = size
    box(name + '_housing', (x - sx / 2 - 0.04, y, z - sz / 2 - 0.04), (x + sx / 2 + 0.04, y + sy, z + sz / 2 + 0.04), 'dark')
    box(name + '_face', (x - sx / 2, y - 0.02, z - sz / 2), (x + sx / 2, y, z + sz / 2), mat)


# ---------------------------------------------------------------- build

def build():
    PARTS.clear()
    SIGNS.clear()
    LIGHTS.clear()
    mess()
    coffee_machine()
    cargo_bay()
    service_space()
    power()
    extinguisher()
    wrench_board()
    main_deck()
    signs()
    lights()


def mess():
    """Port side bay: a table set end-on to the side window, two benches, a notice board."""
    x0 = H.MESS_X            # inner face of the outer wall (window wall), -6.4
    zf = H.MESS[0]           # fwd wall inner face, -8.5
    # Table: pale top on one fat dark pedestal (reads as bolted down, not as a desk).
    tz = (-7.62, -6.92)
    tx = (x0 + 0.12, -4.45)
    box('mess_table_top', (tx[0], MAIN + 0.72, tz[0]), (tx[1], MAIN + 0.78, tz[1]), 'rib')
    box('mess_table_edge', (tx[0], MAIN + 0.69, tz[0] - 0.02), (tx[1], MAIN + 0.72, tz[1] + 0.02), 'dark')
    box('mess_table_post', ((tx[0] + tx[1]) / 2 - 0.12, MAIN, -7.39), ((tx[0] + tx[1]) / 2 + 0.12, MAIN + 0.69, -7.15), 'dark')
    box('mess_table_foot', ((tx[0] + tx[1]) / 2 - 0.4, MAIN, -7.45), ((tx[0] + tx[1]) / 2 + 0.4, MAIN + 0.05, -7.09), 'dark')
    PARTS.append(dict(name='mess_table', collide=True, collider_only=True, mat=None,
                      centre=((tx[0] + tx[1]) / 2, MAIN + 0.39, (tz[0] + tz[1]) / 2), size=(tx[1] - tx[0], 0.78, tz[1] - tz[0]), rot=H.IDQ))
    # Benches: one against the fwd wall, one on the aft side of the table (linked copies in Blender).
    for tag, (b0, b1), back in (('fwd', (zf + 0.02, zf + 0.42), True), ('aft', (-6.68, -6.28), False)):
        bx = (x0 + 0.12, -4.55)
        box(f'mess_bench_{tag}_seat', (bx[0], MAIN + 0.40, b0), (bx[1], MAIN + 0.47, b1), 'repair')
        for lx in (bx[0] + 0.15, bx[1] - 0.25):
            box(f'mess_bench_{tag}_leg_{lx:+.2f}', (lx, MAIN, b0 + 0.08), (lx + 0.1, MAIN + 0.40, b1 - 0.08), 'dark')
        if back:
            box(f'mess_bench_{tag}_back', (bx[0], MAIN + 0.55, zf + 0.02), (bx[1], MAIN + 0.95, zf + 0.10), 'repair')
        PARTS.append(dict(name=f'mess_bench_{tag}', collide=True, collider_only=True, mat=None,
                          centre=((bx[0] + bx[1]) / 2, MAIN + 0.235, (b0 + b1) / 2), size=(bx[1] - bx[0], 0.47, b1 - b0), rot=H.IDQ))
    # Notice board on the fwd wall above the bench, a few paper slips.
    box('mess_board', (-6.1, MAIN + 1.25, zf + 0.005), (-4.7, MAIN + 1.95, zf + 0.025), 'repair')
    for i, (px, py, w, h) in enumerate(((-5.95, 1.5, 0.25, 0.3), (-5.6, 1.35, 0.3, 0.22), (-5.55, 1.65, 0.2, 0.25), (-5.2, 1.45, 0.28, 0.35), (-4.9, 1.72, 0.18, 0.16))):
        box(f'mess_note_{i}', (px, MAIN + py, zf + 0.025), (px + w, MAIN + py + h, zf + 0.03), 'sign_ink')
    # Mismatched floor plate under the table (old repair): a lifted teal rectangle.
    box('mess_floor_patch', (-6.2, MAIN, -8.2), (-4.9, MAIN + LIFT, -6.4), 'repair_dark')


def annulus(name, u, v, r_in, r_out, a0, a1, mat, n=20, axis='z'):
    """A thick ring from a0 to a1 along `axis`, centred on (u, v): (x, y) for 'z', (x, z) for 'y'."""
    def P(p, q, a):
        return (p, q, a) if axis == 'z' else (p, a, q)
    verts = [P(u + r * math.cos(2 * math.pi * i / n), v + r * math.sin(2 * math.pi * i / n), a)
             for a in (a0, a1) for r in (r_in, r_out) for i in range(n)]
    faces = []
    for a, b in ((0, 2), (2, 3), (3, 1), (1, 0)):
        faces += [(a * n + i, a * n + (i + 1) % n, b * n + (i + 1) % n, b * n + i) for i in range(n)]
    mesh(name, verts, faces, mat)


COFFEE_SPOUT = (-6.04, -3.59)            # x, z of the pour
# The show, on the mess side of the machine (ship x, height over the deck, ...); coffee_machine.py
# hangs the moving parts there.
COFFEE_BUTTON = (-5.55, 0.76, -3.60)      # x, the socket's top, z
COFFEE_GAUGE = (-6.02, 1.45, 0.26)        # x, height, dial radius
COFFEE_FLAP = (-5.54, 1.53)               # x, its hinge line's height


def coffee_machine():
    """The one absurd item: an oversized espresso machine in the mess's aft corner, strapped and
    bolted down far harder than anything else on board."""
    x0, z1 = H.MESS_X, H.MESS[1]           # window wall (-6.4), aft wall inner face (-2.5)
    bx = (x0 + 0.05, x0 + 1.05)            # body x -6.35 .. -5.35
    bz = (z1 - 0.95, z1 - 0.05)            # body z -3.45 .. -2.55
    y0 = MAIN
    box('coffee_plinth', (bx[0] - 0.03, y0, bz[0] - 0.03), (bx[1] + 0.05, y0 + 0.12, bz[1]), 'dark')
    box('coffee_body', (bx[0], y0 + 0.12, bz[0]), (bx[1], y0 + 1.75, bz[1]), 'coffee')
    box('coffee_face', (bx[1], y0 + 0.75, bz[0] + 0.1), (bx[1] + 0.03, y0 + 1.6, bz[1] - 0.1), 'metal')
    # The parts that perform (button, hopper and lid, needle, flap, stream, steam) are in
    # coffee_machine.glb (art/starter_ship/coffee_machine.py). Here stays what they sit on. The show is
    # on the side that looks into the mess (z = bz[0]): the benches see the front face edge-on.
    face, side = bx[1] + 0.03, bz[0]
    for k in range(5):                                        # the front keeps a grille
        box(f'coffee_grille_{k}', (face, y0 + 1.22 + 0.055 * k, -3.2), (face + 0.012, y0 + 1.245 + 0.055 * k, -2.8), 'dark')
    # Spout and tray, on a cream backplate so the brown pour reads across the room.
    sx, sz = COFFEE_SPOUT
    box('coffee_backplate', (sx - 0.2, y0 + 0.64, side - 0.012), (sx + 0.2, y0 + 1.06, side), 'sign_ink')
    box('coffee_drip_tray', (sx - 0.19, y0 + 0.55, side - 0.27), (sx + 0.19, y0 + 0.60, side), 'metal')
    box('coffee_spout', (sx - 0.075, y0 + 1.05, sz - 0.06), (sx + 0.075, y0 + 1.13, side - 0.012), 'metal')
    box('coffee_spout_tip', (sx - 0.05, y0 + 0.95, sz - 0.045), (sx + 0.05, y0 + 1.05, sz + 0.045), 'metal')
    # Socket, tray and spout stick out of the mess side: one low box keeps a walker off them. Its top
    # stays under the button cap, which is aimed at from above.
    PARTS.append(dict(name='coffee_counter', collide=True, collider_only=True, mat=None,
                      centre=(-5.835, y0 + 0.38, side - 0.16), size=(0.83, 0.76, 0.26), rot=H.IDQ))
    # The plunger's socket: a fat ring on a bracket; the button's stem slides through it.
    bxx, bup, bzz = COFFEE_BUTTON
    annulus('coffee_socket', bxx, bzz, 0.075, 0.12, y0 + bup - 0.14, y0 + bup, 'accent', axis='y')
    box('coffee_socket_arm', (bxx - 0.06, y0 + bup - 0.13, bzz + 0.115), (bxx + 0.06, y0 + bup - 0.03, side), 'dark')
    # The pressure gauge's case and dial, big enough to read from the far bench; the needle moves.
    gx, gup, gr = COFFEE_GAUGE
    gy = y0 + gup
    annulus('coffee_gauge_bezel', gx, gy, gr - 0.02, gr + 0.025, side - 0.05, side, 'accent', axis='z')
    prism('coffee_gauge_face', ngon(gx, gy, gr - 0.015, 20), 'z', side - 0.02, side, 'sign_ink')

    def dial(name, a0, a1, r0, r1, z, mat):          # a0, a1: degrees clockwise from up, as the reader sees it
        pts = [(gx - math.sin(math.radians(a)) * r, gy + math.cos(math.radians(a)) * r) for a, r in ((a0, r0), (a0, r1), (a1, r1), (a1, r0))]
        prism(name, pts, 'z', z, side - 0.02, mat)
    for k in range(3):
        dial(f'coffee_gauge_red_{k}', 60 + 22 * k, 82 + 22 * k, 0.12, gr - 0.022, side - 0.023, 'alarm')
    for k in range(6):
        dial(f'coffee_gauge_tick_{k}', -123 + 36 * k, -117 + 36 * k, gr - 0.075, gr - 0.025, side - 0.024, 'dark')
    # The hatch behind the flap, and its hinge.
    fx, ftop = COFFEE_FLAP[0], y0 + COFFEE_FLAP[1]
    box('coffee_hatch', (fx - 0.14, ftop - 0.30, side - 0.006), (fx + 0.14, ftop - 0.02, side), 'stripe_dark')
    for k in (-1, 1):
        box(f'coffee_hinge_{k}', (fx + k * 0.19 - 0.025, ftop - 0.02, side - 0.05), (fx + k * 0.19 + 0.025, ftop + 0.022, side), 'dark')
    # The rubber collar the shaking hopper sits in (it lifts the hopper over the top strap).
    for k, (lo_x, hi_x, lo_z, hi_z) in enumerate(((0.17, 0.83, -3.28, -3.22), (0.17, 0.83, -2.78, -2.72), (0.17, 0.23, -3.22, -2.78), (0.77, 0.83, -3.22, -2.78))):
        box(f'coffee_collar_{k}', (bx[0] + lo_x, y0 + 1.75, lo_z), (bx[0] + hi_x, y0 + 1.79 + 0.001 * (k < 2), hi_z), 'dark')
    # Straps: two crossing over the front, to floor bolts in front of the machine; one over the top
    # into the wall. Hex bolts the size of a fist (r 0.07 .. 0.09).
    fy = y0 + 0.02
    for i, zz in enumerate((bz[0] + 0.06, bz[1] - 0.06)):
        # Two straps down the front edges (clear of the spout) to floor bolts in front of the machine.
        top = (bx[1] + 0.06, y0 + 1.72, zz)
        foot = (bx[1] + 0.42, fy, zz)
        seg_strap(f'coffee_strap_{i}', top, foot, 0.09, 0.02, 'strap')
        bolt(f'coffee_bolt_floor_{i}', foot[0], y0, foot[2], 0.09, 0.07)
        bolt(f'coffee_bolt_top_{i}', top[0], top[1] - 0.05, top[2], 0.06, 0.05, axis='x')
    seg_strap('coffee_strap_top', (x0 + 0.02, y0 + 1.77, -3.0), (bx[1] + 0.05, y0 + 1.77, -3.0), 0.12, 0.02, 'strap')
    box('coffee_strap_front', (bx[1] + 0.03, y0 + 1.6, -3.06), (bx[1] + 0.05, y0 + 1.78, -2.94), 'strap')
    for k, zz in enumerate((bz[0] - 0.02, -3.0)):
        bolt(f'coffee_bolt_wall_{k}', x0, y0 + 1.95 if k else y0 + 1.3, zz if k else -3.47, 0.07, 0.06, axis='x')
    # Floor brackets at the plinth corners.
    for k, (xx, zz) in enumerate(((bx[1] + 0.12, bz[0] - 0.02), (bx[1] + 0.12, bz[1] - 0.12))):
        box(f'coffee_bracket_{k}', (bx[1], y0, zz), (xx + 0.08, y0 + 0.1, zz + 0.1), 'dark')
        bolt(f'coffee_bracket_bolt_{k}', xx + 0.03, y0 + 0.1, zz + 0.05, 0.05, 0.04)
    PARTS.append(dict(name='coffee_machine', collide=True, collider_only=True, mat=None,
                      centre=((bx[0] + bx[1] + 0.5) / 2, y0 + 1.2, (bz[0] + bz[1]) / 2), size=(bx[1] + 0.5 - bx[0], 2.4, bz[1] - bz[0] + 0.06), rot=H.IDQ))


def cargo_bay():
    W = HW
    # Wide hazard band inside the stern opening, diagonal yellow/black stripes, lifted off the floor.
    z0, z1 = H.STERN - 0.85, H.STERN - 0.02
    xw = H.OPEN_HW
    box('ramp_band_base', (-xw, LOWER, z0), (xw, LOWER + LIFT, z1), 'stripe_dark')
    k = 0
    x = -xw - (z1 - z0)
    while x < xw:
        # parallelogram stripe: bottom edge at z1 from x..x+0.3, top edge at z0 shifted by the depth
        pts = [(x, z1), (x + 0.3, z1), (x + 0.3 + (z1 - z0), z0), (x + (z1 - z0), z0)]
        clipped = clip_poly_x(pts, -xw, xw)
        if len(clipped) >= 3:
            prism(f'ramp_band_stripe_{k}', [(px, pz) for px, pz in clipped], 'y', LOWER + LIFT, LOWER + 2 * LIFT, 'stripe')
        x += 0.6
        k += 1
    # Crate stack in the port aft corner: old freight that never left. Clear of JB-1 and the rail spots.
    stack = [((-W + 0.05, LOWER, 12.35), (-W + 1.15, LOWER + 1.1, 13.45), 'crate'),
             ((-W + 0.10, LOWER + 1.1, 12.55), (-W + 0.90, LOWER + 1.9, 13.35), 'repair'),
             ((-W + 0.08, LOWER, 13.47), (-W + 0.68, LOWER + 0.6, 13.80), 'repair')]
    for i, (lo, hi, m) in enumerate(stack):
        box(f'bay_crate_{i}', lo, hi, m, collide=True)
        # pale corner bands
        box(f'bay_crate_{i}_band', (lo[0] - 0.01, hi[1] - 0.12, lo[2] - 0.01), (hi[0] + 0.01, hi[1] - 0.04, hi[2] + 0.01), 'rib')
    # Tie-down rails on the floor along both sides (flat, lifted), the clamp sits between them.
    for s in (-1, 1):
        x = s * (W - 0.6)
        box(f'bay_tie_rail_{s:+d}', (x - 0.04, LOWER, 5.4), (x + 0.04, LOWER + 0.012, 13.0) if s < 0 else (x + 0.04, LOWER + 0.012, 9.8), 'metal')
    # Repair panels on the bay walls (mismatched teal, one darker).
    box('bay_patch_p', (-W + 0.005, LOWER + 2.6, 6.6), (-W + 0.025, LOWER + 4.1, 7.8), 'repair')
    box('bay_patch_s', (W - 0.025, LOWER + 3.9, 11.0), (W - 0.005, LOWER + 5.1, 12.8), 'repair_dark')


def clip_poly_x(pts, lo, hi):
    def clip(poly, keep, inter):
        out = []
        for i in range(len(poly)):
            a, b = poly[i - 1], poly[i]
            ka, kb = keep(a), keep(b)
            if kb:
                if not ka:
                    out.append(inter(a, b))
                out.append(b)
            elif ka:
                out.append(inter(a, b))
        return out

    def ix(xv):
        return lambda a, b: (xv, a[1] + (b[1] - a[1]) * (xv - a[0]) / (b[0] - a[0]))
    p = clip(pts, lambda q: q[0] >= lo, ix(lo))
    if p:
        p = clip(p, lambda q: q[0] <= hi, ix(hi))
    return p


def strut(name, a, b, r, mat, n=4):
    """A bar of radius r between any two points (square section for n=4)."""
    d = [b[i] - a[i] for i in range(3)]
    L = math.sqrt(sum(v * v for v in d))
    u = [v / L for v in d]
    ref = (0.0, 1.0, 0.0) if abs(u[1]) < 0.9 else (1.0, 0.0, 0.0)
    p = (u[1] * ref[2] - u[2] * ref[1], u[2] * ref[0] - u[0] * ref[2], u[0] * ref[1] - u[1] * ref[0])
    pl = math.sqrt(sum(v * v for v in p))
    p = [v / pl for v in p]
    q = (u[1] * p[2] - u[2] * p[1], u[2] * p[0] - u[0] * p[2], u[0] * p[1] - u[1] * p[0])
    ring = [(math.cos(2 * math.pi * (i + 0.5) / n), math.sin(2 * math.pi * (i + 0.5) / n)) for i in range(n)]
    verts = [tuple(e[i] + r * (c * p[i] + s * q[i]) for i in range(3)) for e in (a, b) for c, s in ring]
    faces = [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)] + [tuple(reversed(range(n))), tuple(range(n, 2 * n))]
    mesh(name, verts, faces, mat)


def cable(name, pts, r=0.075, band_every=1.0):
    """A matte power cable along the points, a knuckle at every bend, a short glowing band about every
    metre (the material the game lights to show flow) and a pale clamp every second one."""
    done = 0.0
    for i, (a, b) in enumerate(zip(pts, pts[1:])):
        strut(f'{name}_{i}', a, b, r, 'power_body', n=8)
        d = [b[k] - a[k] for k in range(3)]
        L = math.sqrt(sum(v * v for v in d))
        u = [v / L for v in d]

        def collar(tag, t, half, grow, mat):
            c = [a[k] + u[k] * t for k in range(3)]
            strut(f'{name}_{i}_{tag}', [c[k] - u[k] * half for k in range(3)], [c[k] + u[k] * half for k in range(3)], r + grow, mat, n=8)
        count = max(1 if L > 0.3 else 0, round(L / band_every))
        for j in range(count):
            collar(f'band_{j}', L * (j + 0.5) / count, 0.07, 0.008, 'power')
            done += 1
            if done % 2 == 0 and L / count > 0.6:
                collar(f'clamp_{j}', L * (j + 0.5) / count + 0.3, 0.035, 0.022, 'rib')
    for i, p in enumerate(pts[1:-1]):
        box(f'{name}_knee_{i}', tuple(v - r - 0.012 for v in p), tuple(v + r + 0.012 for v in p), 'power_body')


def power():
    """The power you can follow with your eyes: one colour, from the reactor's port gland up to the
    lower ceiling, aft through the bulkhead, down into JB-1, and from there along the port wall to the
    two engine glands at the stern."""
    W = HW
    up = LC - 0.16              # under the lower ceiling and its ribs
    bulk = H.BULK
    x_gland = H.REACTOR_AT[0] - H.REACTOR_R - 0.16
    gland = H.polar(H.GLAND_R, H.GLAND_DEG, H.GLAND_Y)
    y0, z0 = gland[1], gland[2]
    jx = H.JB_AT[0]
    top = LOWER + 1.35          # JB-1's top
    cable('power_feed', [gland, (x_gland, y0, z0), (x_gland, up, z0), (jx, up, z0),
                         (jx, up, bulk + 0.22), (jx, top - 0.02, bulk + 0.22)], r=0.085)
    # Bulkhead gland, both faces.
    for s in (-1, 1):
        lo, hi = sorted((bulk + s * 0.1, bulk + s * 0.15))
        box(f'power_gland_{s:+d}', (jx - 0.17, up - 0.17, lo), (jx + 0.17, up + 0.17, hi), 'dark')
    # Out of JB-1's top to the port wall and aft; one run ends at the port engine, one climbs over the
    # stern opening to the starboard engine.
    wx = -W + 0.13
    end = H.STERN - 0.14
    over = H.OPEN_TOP + 0.33
    for k, (dy, dz) in enumerate(((0.0, 0.0), (0.24, 0.16))):
        y = LOWER + 2.20 + dy
        start = [(jx - 0.20 - 0.14 * k, top - 0.02, bulk + 0.14 + dz), (jx - 0.20 - 0.14 * k, y, bulk + 0.14 + dz), (wx, y, bulk + 0.14 + dz)]
        if k == 0:
            cable('power_port', start + [(wx, y, end), (-3.0, y, end), (-3.0, y, H.STERN - 0.02)], r=0.065)
        else:
            cable('power_stbd', start + [(wx, y, end - 0.3), (wx, over, end - 0.3), (2.6, over, end - 0.3), (2.6, over - 0.55, end - 0.3),
                                         (2.6, over - 0.55, H.STERN - 0.02)], r=0.065)
    for tag, x, y in (('port', -3.0, LOWER + 2.20), ('stbd', 2.6, over - 0.55)):
        box(f'engine_gland_{tag}', (x - 0.2, y - 0.2, H.STERN - 0.09), (x + 0.2, y + 0.2, H.STERN - 0.005), 'dark')
        # Port: above its gland, the crate stack hides anything lower.
        sign(f'sign_engines_{tag}', 'ENGINES', (x, y + (0.42 if tag == 'port' else -0.42), H.STERN - 0.012), (0, 0, -1), h=0.13, plate=(0.86, 0.24), plate_mat='stripe', mat='stripe_dark')


def extinguisher():
    """A fat red bottle on a bracket beside the service door, on the under-stair block's port face."""
    x, y, z = H.EXT_AT
    face = H.STAIR_X[0] - 0.1
    prism('ext_bottle', ngon(x, z, 0.09, 10), 'y', y + 0.68, y + 1.28, 'alarm')
    prism('ext_shoulder', ngon(x, z, 0.055, 8), 'y', y + 1.28, y + 1.35, 'alarm')
    prism('ext_valve', ngon(x, z, 0.03, 6), 'y', y + 1.35, y + 1.43, 'dark')
    box('ext_handle', (x - 0.075, y + 1.41, z - 0.025), (x + 0.04, y + 1.445, z + 0.025), 'dark')
    box('ext_bracket', (face - 0.045, y + 0.75, z - 0.12), (face - 0.005, y + 1.20, z + 0.12), 'dark')
    prism('ext_band', ngon(x, z, 0.0905, 10), 'y', y + 0.92, y + 1.00, 'rib')
    # A lit ring, visible with the lights out (the same material as the edge strips: no extra draw).
    prism('ext_glow', ngon(x, z, 0.0925, 10), 'y', y + 1.08, y + 1.135, 'glow_edge')
    box('ext_foot', (x - 0.07, y + 0.64, z - 0.09), (face - 0.005, y + 0.675, z + 0.09), 'dark')
    sign('sign_fire', 'FIRE', (face - 0.012, y + 1.72, z), (-1, 0, 0), h=0.13, plate=(0.42, 0.26), plate_mat='alarm', mat='sign_ink')


def wrench_board():
    """Where the wrench lives (#395): a shadow board on the under-stair block, facing port, with a white
    wrench outline much larger than the tool, so it reads across the hold and the empty board says
    what is missing. Two pegs under the jaw head hold the tool; a lit strip shows the spot in the dark.
    The wrench itself is an item (wrench.glb), hung at the node and anchor `wrench_hook`."""
    _, y, z = H.WRENCH_AT
    wall = H.STAIR_X[0]

    def plate(name, u0, u1, v0, v1, depth, mat):      # u along the wall (aft), v up, from the hook
        box(name, (wall - depth, y + v0, z + u0), (wall, y + v1, z + u1), mat)

    def mark(name, u0, u1, v0, v1, depth, mat):      # a stripe of the outline: it starts at the board's face
        prism(name, [(y + v0, z + u0), (y + v1, z + u0), (y + v1, z + u1), (y + v0, z + u1)], 'x', wall - depth, wall - 0.020, mat)

    def disc(name, v, r, depth, mat):
        prism(name, ngon(y + v, z, r, 14, 0.0), 'x', wall - depth, wall - 0.020, mat)

    plate('wrench_board', -0.31, 0.31, -0.34, 0.34, 0.020, 'sign_plate')
    for k, (u0, u1, v0, v1) in enumerate(((-0.35, 0.35, 0.34, 0.38), (-0.35, 0.35, -0.38, -0.34), (-0.35, -0.31, -0.34, 0.34), (0.31, 0.35, -0.34, 0.34))):
        plate(f'wrench_board_frame_{k}', u0, u1, v0, v1, 0.027 + 0.003 * (k % 2), 'accent')
    # The white outline, then the dark inside it; each layer 3 mm further out, all behind the tool.
    disc('wrench_mark_head', 0.17, 0.115, 0.024, 'sign_ink')
    disc('wrench_mark_tail', -0.17, 0.090, 0.027, 'sign_ink')
    mark('wrench_mark_shaft', -0.062, 0.062, -0.16, 0.16, 0.030, 'sign_ink')
    disc('wrench_mark_head_in', 0.17, 0.076, 0.033, 'sign_plate')
    disc('wrench_mark_tail_in', -0.17, 0.052, 0.036, 'sign_plate')
    mark('wrench_mark_shaft_in', -0.034, 0.034, -0.15, 0.15, 0.0385, 'sign_plate')
    mark('wrench_mark_jaw', -0.036, 0.036, 0.17, 0.30, 0.0395, 'sign_plate')
    for s in (-1, 1):
        prism(f'wrench_peg_{s:+d}', ngon(y + 0.060, z + s * 0.034, 0.008, 8), 'x', wall - 0.085, wall - 0.020, 'metal')
    plate('wrench_glow', -0.31, 0.31, 0.40, 0.425, 0.022, 'glow_edge')


def service_space():
    """Lower deck forward of the bulkhead around the reactor (its own model): pipe runs along both
    walls, a workbench and lockers."""
    W = HW
    zf = H.LOWER_FWD           # fwd wall inner face, -2.0
    # Paired pipe runs along both walls (one live blue coolant colour, one pale dead line).
    for s in (-1, 1):
        for j, (dx, y, m) in enumerate(((0.16, LC - 0.32, 'pipe'), (0.38, LC - 0.32, 'rib'))):
            x = s * (W - dx)
            pipe(f'svc_pipe_{s:+d}_{j}', (x, y, zf + 0.02), (x, y, 3.88), 0.09, m, n=8)
        for z in (-1.6, 0.4, 2.4):
            box(f'svc_bracket_{s:+d}_{z:+.1f}', (min(s * W, s * (W - 0.5)), LC - 0.45, z - 0.04), (max(s * W, s * (W - 0.5)), LC - 0.42, z + 0.04), 'dark')
            box(f'svc_hanger_{s:+d}_{z:+.1f}', (min(s * (W - 0.03), s * (W - 0.06)), LC - 0.44, z - 0.03), (max(s * (W - 0.03), s * (W - 0.06)), LC, z + 0.03), 'dark')
    # A glowing seam under the shaft's edge, so the opening reads from below as well.
    edge = H.octagon(-0.06)
    for i in range(8):
        a, b = edge[i], edge[(i + 1) % 8]
        y = H.MAIN - H.AFT_LIP - 0.025 if i == 4 else LC - 0.045     # up in the bevel on the aft edge
        strut(f'shaft_glow_{i}', (a[0], y, a[1]), (b[0], y, b[1]), 0.02 + 0.002 * (i % 2), 'glow_edge')
    # Workbench (starboard, behind the door's swing zone) with a pegboard above.
    wb = (2.8, 1.4, 3.3)       # x0, z0, z1
    box('svc_bench_top', (wb[0], LOWER + 0.85, wb[1]), (W - 0.01, LOWER + 0.92, wb[2]), 'rib')
    box('svc_bench_body', (wb[0] + 0.05, LOWER, wb[1] + 0.05), (W - 0.01, LOWER + 0.85, wb[2] - 0.05), 'metal')
    PARTS.append(dict(name='svc_bench', collide=True, collider_only=True, mat=None,
                      centre=((wb[0] + W) / 2, LOWER + 0.46, (wb[1] + wb[2]) / 2), size=(W - wb[0], 0.92, wb[2] - wb[1]), rot=H.IDQ))
    box('svc_pegboard', (W - 0.025, LOWER + 1.2, wb[1] + 0.1), (W - 0.005, LOWER + 2.1, wb[2] - 0.1), 'repair')
    for i, z in enumerate((1.7, 2.05, 2.5, 2.9)):
        box(f'svc_tool_{i}', (W - 0.06, LOWER + 1.35 + 0.1 * (i % 2), z), (W - 0.025, LOWER + 1.85, z + 0.08), 'dark')
    # Lockers (port, forward of the start stand so the aisle past it stays open).
    for i, z0 in enumerate((-1.9, -1.2)):
        box(f'svc_locker_{i}', (-W + 0.01, LOWER, z0), (-W + 0.55, LOWER + 2.0, z0 + 0.65), 'metal', collide=True)
        box(f'svc_locker_{i}_handle', (-W + 0.55, LOWER + 1.0, z0 + 0.48), (-W + 0.58, LOWER + 1.25, z0 + 0.55), 'rib')
    # A dead gauge panel on the fwd wall: dark glass, no needles lit ("SERVICE" stencil next to it).
    box('svc_dead_panel', (1.4, LOWER + 1.2, zf + 0.005), (2.4, LOWER + 1.9, zf + 0.03), 'dark')
    box('svc_patch', (-2.8, LOWER + 1.0, zf + 0.005), (-1.6, LOWER + 2.2, zf + 0.02), 'repair_dark')


def main_deck():
    W = HW
    # Pale wall ribs between the ceiling ribs' ends and the floor (corridor), clear of doors and the mess.
    for z in (-4.0, -1.5, 2.6):
        for s in (-1, 1):
            if s < 0 and H.MESS[0] - 0.2 < z < H.MESS[1] + 0.2:
                continue
            lo, hi = sorted((s * W, s * (W - 0.06)))
            box(f'deck_rib_{z:+.1f}_{s:+d}', (lo, MAIN, z - 0.09), (hi, CEIL - 0.08, z + 0.09), 'rib')
    # Exposed cable tray under the starboard ceiling edge, aft of the bridge bulkhead.
    box('deck_cable_tray', (W - 0.4, CEIL - 0.3, H.BRIDGE_AFT + 0.1), (W - 0.06, CEIL - 0.22, H.MAIN_AFT - 0.3), 'dark')
    for i, x in enumerate((W - 0.33, W - 0.24, W - 0.15)):
        pipe(f'deck_cable_{i}', (x, CEIL - 0.18, H.BRIDGE_AFT + 0.12), (x, CEIL - 0.18, H.MAIN_AFT - 0.32), 0.035, ('pipe', 'strap', 'repair')[i], n=6)
    # Mismatched repair panels on the corridor walls.
    box('deck_patch_s', (W - 0.025, MAIN + 0.6, -2.9), (W - 0.005, MAIN + 1.7, -2.1), 'repair')
    box('deck_patch_p', (-W + 0.005, MAIN + 1.4, -1.35), (-W + 0.025, MAIN + 2.3, -0.3), 'repair_dark')
    # Emissive strips: gallery edge (in front of the rail base) and the stair head / stair foot.
    box('edge_gallery', (-W + 0.05, MAIN + LIFT, H.MAIN_AFT - 0.24), (H.RAIL_X[0] - 0.02, MAIN + LIFT + 0.008, H.MAIN_AFT - 0.14), 'glow_edge')
    box('edge_stair_top', (H.STAIR_X[0] + 0.05, MAIN + LIFT, H.MAIN_AFT - 0.12), (H.STAIR_X[1] - 0.05, MAIN + LIFT + 0.008, H.MAIN_AFT - 0.02), 'glow_edge')
    box('edge_stair_foot', (H.STAIR_X[0] + 0.05, LOWER + LIFT, H.STAIR_FOOT + 0.04), (H.STAIR_X[1] - 0.05, LOWER + LIFT + 0.008, H.STAIR_FOOT + 0.14), 'glow_edge')
    # Bridge: two slim cool strips along the ceiling lead the eye to the glass.
    for s in (-1, 1):
        box(f'bridge_ceiling_strip_{s:+d}', (s * 1.4 - 0.05, CEIL - 0.03, -13.3), (s * 1.4 + 0.05, CEIL - 0.005, -9.0), 'lamp_cool')


def signs():
    W = HW
    # Outside, over the stern opening: what this door is.
    sign('sign_cargo_out', 'CARGO', (0.0, H.OPEN_TOP + 0.62, H.STERN_OUT + 0.02), (0, 0, 1), h=0.36, plate=(2.2, 0.6))
    # Inside, over the opening on the stern liner: read by everyone walking out.
    sign('sign_mind_ramp', 'MIND THE RAMP', (0.0, H.OPEN_TOP + 0.75, H.STERN - 0.01), (0, 0, -1), h=0.3, plate=(3.6, 0.6), plate_mat='stripe', mat='stripe_dark')
    # Floor stencil just inside the band (reads when walking out, aft).
    sign('floor_mind_ramp', 'MIND THE RAMP', (0.0, LOWER + 2 * LIFT, H.STERN - 1.25), (0, 1, 0), t=(0, 0, 1), h=0.26, plate=None, mat='stripe')
    # Gallery rail, aft face, seen from the ramp and the whole bay: the way up.
    sign('sign_bridge_up', 'BRIDGE  MESS', (-1.3, MAIN + 0.62, H.MAIN_AFT + 0.015), (0, 0, 1), h=0.2, plate=(2.6, 0.42), arrow='up')
    # Bulkhead between JB-1 and the service door, cargo-bay side: what is in there.
    sign('sign_engine_bay', 'ENGINE', (-1.9, LOWER + 1.85, H.BULK + 0.115), (0, 0, 1), h=0.17, plate=(1.15, 0.36), arrow='right')
    # Hanging sign over the stair head on the main deck, both faces.
    sign('sign_hang_down', 'CARGO  ENGINE', (2.35, CEIL - 0.48, H.MAIN_AFT - 1.6 - 0.02), (0, 0, -1), h=0.17, plate=(2.3, 0.4), arrow='down')
    sign('sign_hang_up', 'BRIDGE', (2.35, CEIL - 0.48, H.MAIN_AFT - 1.6 + 0.02), (0, 0, 1), h=0.17, plate=(2.3, 0.4), arrow='up')
    box('sign_hang_rod_a', (1.6, CEIL - 0.35, H.MAIN_AFT - 1.62), (1.63, CEIL - 0.08, H.MAIN_AFT - 1.58), 'dark')
    box('sign_hang_rod_b', (3.07, CEIL - 0.35, H.MAIN_AFT - 1.62), (3.1, CEIL - 0.08, H.MAIN_AFT - 1.58), 'dark')
    # Second hanging sign at the mess opening, facing into the corridor (+x) and aft.
    sign('sign_mess', 'MESS', (-W + 0.25, CEIL - 0.45, -3.2), (0, 0, 1), h=0.2, plate=(1.0, 0.38), arrow='left')
    box('sign_mess_rod', (-W + 0.235, CEIL - 0.31, -3.22), (-W + 0.265, CEIL - 0.08, -3.18), 'dark')
    # Over the bridge portal (aft face of the bulkhead, above the frame).
    sign('sign_bridge', 'BRIDGE', (0.0, H.MAIN + H.PORTAL_H + 0.27, H.BRIDGE_AFT + 0.075), (0, 0, 1), h=0.15, plate=(1.2, 0.24))
    sign('sign_service_panel', 'SERVICE', (1.9, LOWER + 2.05, H.LOWER_FWD + 0.035), (0, 0, 1), h=0.11, plate=None, mat='rib')
    # Coffee machine face: the label it deserves.
    sign('sign_coffee', 'COFFEE', (-5.80, MAIN + 0.225, -3.456), (0, 0, -1), h=0.16, plate=None, mat='sign_ink')     # mess side, big


def lights():
    """Warm work light (Home Run WORK_LIGHT) everywhere, cool white on the bridge.

    An unshadowed light shines through walls and floors, so each range stops short of what lies
    beyond them: the ground under the hull (6.3 m under the ceiling lights, 3.6 m under the service
    lights) and the lower deck under the main-deck lights. The aft bay light is the one shadowed
    light: its range reaches the roof overhang over the stern opening, an outside face turned to it.
    The ceiling lights hang 0.55 m under their fixtures so the dark floors get light, not the ceiling."""
    hang = CEIL - 0.6
    for name, at, colour, lm, rng, shadows in (
        ('bay_fwd', (0.0, hang, 7.0), 'warm', 450_000.0, 6.2, False),
        ('bay_aft', (0.0, hang, 11.6), 'warm', 450_000.0, 6.2, True),
        ('bay_door', (0.0, LC - 0.2, 4.4), 'warm', 90_000.0, 3.5, False),
        ('service', (0.0, LC - 0.25, 3.3), 'warm', 220_000.0, 3.5, False),     # aft of the reactor
        ('deck_aft', (0.0, hang, 3.0), 'warm', 280_000.0, 5.0, False),           # aft of the shaft
        ('deck_fwd', (0.0, hang, -5.0), 'warm', 280_000.0, 5.0, False),
        ('mess', (-5.3, hang, -6.0), 'warm', 200_000.0, 4.5, False),
        ('bridge', (0.0, hang, -12.4), 'cool', 300_000.0, 4.2, False),     # between seat and console
    ):
        light(name, at, colour, lm, rng, shadows)
        x, _, z = at
        fy = at[1] + 0.12 if name == 'mess' else (LC - 0.05 if name in ('bay_door', 'service') else CEIL - 0.05)
        small = name in ('mess', 'bay_door')
        lamp('lamp_' + name, (x, fy, z), size=(0.45, 0.06, 0.2) if small else (0.9, 0.06, 0.22), mat='lamp_warm' if colour == 'warm' else 'lamp_cool')
    # The mess lamp hangs from a rod.
    box('lamp_mess_rod', (-5.32, hang + 0.18, -6.02), (-5.28, CEIL - 0.08, -5.98), 'dark')


# ---------------------------------------------------------------- checks (pure python)

def walkways():
    """Route segments (name, deck y, (x, z) a, b, half width): lanes the dressing and the machines
    must keep clear, y band from the deck to 2.1 m above it. Main routes are 1.2 m wide, the short
    ways up to one machine 0.8 m."""
    a = H.anchors()
    P = lambda n: (a[n]['at'][0], a[n]['at'][2])  # noqa: E731
    hinge = (0.0, H.STERN_OUT)
    bay_in = (0.0, a['cargo_bay']['at'][2] + 3.0)
    door = (0.0, H.BULK)
    lanes = [
        ('ramp_in', LOWER, hinge, bay_in),
        ('bay_to_stair', LOWER, bay_in, P('stair_foot')),
        ('bay_to_door', LOWER, bay_in, door),
        ('door_to_reactor', LOWER, door, P('reactor_service')),
        ('bay_to_clamp', LOWER, bay_in, (P('clamp')[0] + 1.0, P('clamp')[1])),
        ('stair_top_to_mess_fwd', MAIN, P('stair_top'), (P('stair_top')[0], H.OPEN_Z[0] - 1.2)),
        ('fwd_of_shaft_to_mess', MAIN, (P('stair_top')[0], H.OPEN_Z[0] - 1.2), P('mess')),
        ('stair_top_past_shaft', MAIN, P('stair_top'), (P('stair_top')[0], H.OPEN_Z[0] - 1.2)),
        ('past_shaft_to_portal', MAIN, (P('stair_top')[0], H.OPEN_Z[0] - 1.2), (0.0, H.BRIDGE_AFT)),
        ('mess_to_portal', MAIN, (-3.2, -5.5), (0.0, H.BRIDGE_AFT)),
        ('portal_to_seat', MAIN, (0.0, H.BRIDGE_AFT), P('seat_stand')),
        ('port_of_shaft', MAIN, (-2.4, 3.6), (-2.4, H.OPEN_Z[0] - 1.2)),
    ]
    lanes = [(*lane, 0.6) for lane in lanes]
    lanes += [(n, LOWER, door, P(f'{n}_use'), 0.4) for n in ('start_stand', 'scram')]
    # Starboard of the reactor, between it and the SCRAM pedestal: to the canisters and the pump.
    lanes += [('to_canister', LOWER, P('reactor_service'), (1.05, 1.55), 0.4), ('canister', LOWER, (1.05, 1.55), P('canister_use'), 0.4),
              ('to_pump', LOWER, P('reactor_service'), (1.3, 1.3), 0.4), ('coolant_pump', LOWER, (1.3, 1.3), P('coolant_pump_use'), 0.4),
              ('junction_box', LOWER, bay_in, P('junction_box_1_use'), 0.4),
              ('extinguisher', LOWER, bay_in, (0.35, 4.9), 0.35)]
    return lanes


def clear_zones():
    """Boxes (game frame lo, hi) around the other lanes' anchors that must stay free of dressing."""
    a = H.anchors()
    at = lambda n: a[n]['at']  # noqa: E731
    c, rc, d, s = at('clamp'), at('ramp_control_inside'), at('door_service'), at('seat')
    st, sf, ms, rs = at('stair_top'), at('stair_foot'), at('mess'), at('reactor_service')
    return [
        ('clamp', (c[0] - 1.0, c[1], c[2] - 1.4), (c[0] + 1.4, c[1] + 1.6, c[2] + 1.4)),
        ('ramp_control_inside', (rc[0] - 0.6, rc[1] - 0.9, rc[2] - 0.9), (rc[0] + 0.6, rc[1] + 0.9, rc[2] + 0.2)),
        ('door_service', (d[0] - 1.3, d[1], d[2] - 1.4), (d[0] + 1.3, d[1] + 2.5, d[2] + 1.4)),
        ('seat_sight_cone', (-H.NOSE_HW, MAIN + 0.9, H.BOW), (H.NOSE_HW, CEIL - 0.35, s[2] + 0.6)),
        ('seat_area', (-1.2, MAIN, s[2] - 0.6), (1.2, MAIN + 2.0, at('seat_stand')[2] + 0.6)),
        ('stair_top', (st[0] - 1.0, MAIN, st[2] - 1.0), (st[0] + 1.0, MAIN + 2.1, st[2] + 1.0)),
        ('stair_foot', (sf[0] - 1.0, LOWER, sf[2] - 1.0), (sf[0] + 1.0, LOWER + 2.1, sf[2] + 1.0)),
        ('mess_spot', (ms[0] - 0.45, MAIN, ms[2] - 0.45), (ms[0] + 0.45, MAIN + 2.1, ms[2] + 0.45)),
        ('reactor_service_spot', (rs[0] - 0.45, LOWER, rs[2] - 0.35), (rs[0] + 0.45, LOWER + 2.1, rs[2] + 0.45)),
        ('ramp_opening', (-H.OPEN_HW, LOWER + 0.02, H.STERN - 0.5), (H.OPEN_HW, H.OPEN_TOP, H.STERN_OUT + 0.5)),
        ('doorway', (-H.DOOR_W / 2, LOWER, H.BULK - 0.6), (H.DOOR_W / 2, LOWER + H.DOOR_H, H.BULK + 0.6)),
    ]


def part_aabb(p):
    if 'verts' in p:
        vs = p['verts']
    else:
        vs = H.box_corners(p)
    lo = tuple(min(v[i] for v in vs) for i in range(3))
    hi = tuple(max(v[i] for v in vs) for i in range(3))
    return lo, hi


def sign_part(sg):
    """A sign's plate as a part (for the checks): plate (w, h), 2 cm thick, behind the text."""
    n, t = sg['n'], sg['t']
    r = (t[1] * n[2] - t[2] * n[1], t[2] * n[0] - t[0] * n[2], t[0] * n[1] - t[1] * n[0])
    w, h = sg['plate']
    c = sg['centre']
    vs = []
    for su in (-1, 1):
        for sv in (-1, 1):
            for sw in (-0.02, 0.0):
                vs.append(tuple(c[i] + su * w / 2 * r[i] + sv * h / 2 * t[i] + sw * n[i] for i in range(3)))
    return dict(name=sg['name'], verts=vs, faces=[])


def seg_box_dist2d(a, b, lo, hi):
    """Smallest distance in plan (x, z) between segment a-b and the rectangle lo-hi (sampled)."""
    best = 1e9
    n = 60
    for i in range(n + 1):
        t = i / n
        px, pz = a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t
        dx = max(lo[0] - px, 0.0, px - hi[0])
        dz = max(lo[2] - pz, 0.0, pz - hi[2])
        best = min(best, math.hypot(dx, dz))
    return best


def check_layout():
    """Lines for the report; PROBLEM lines for real conflicts."""
    out = []
    flat = 0.04   # decals and wall-flat parts thinner than this stand on surfaces, they do not block
    H.build()
    machines = [p for p in H.PARTS if p['group'] == 'machine' or p['name'].startswith(('shaft_post', 'shaft_handrail'))]
    for p in PARTS + [sign_part(sg) for sg in SIGNS if sg['plate']] + machines:
        lo, hi = part_aabb(p)
        thin = min(hi[i] - lo[i] for i in range(3)) <= flat and (hi[1] - lo[1] <= flat)
        if thin:
            continue    # floor decals and strips
        for name, deck, a, b, half in walkways():
            if hi[1] <= deck + 0.03 or lo[1] >= deck + 2.1:
                continue
            d = seg_box_dist2d(a, b, lo, hi)
            if d < half:
                out.append(f'PROBLEM: {p["name"]} is {d:.2f} m from walkway {name} (needs {half:.2f})')
        for name, zlo, zhi in clear_zones():
            # The extinguisher and the wrench board hang beside the door on purpose; the doorway zone still holds for it.
            if name == 'door_service' and p['name'].startswith(('ext_', 'sign_fire', 'wrench_')):
                continue
            if all(lo[i] < zhi[i] and hi[i] > zlo[i] for i in range(3)):
                out.append(f'PROBLEM: {p["name"]} intrudes the clear zone {name}')
    return out


def collider_boxes():
    out = []
    for p in PARTS:
        if not p.get('collide'):
            continue
        d = {"name": p['name'], "centre": [round(v, 4) for v in p['centre']], "size": [round(v, 4) for v in p['size']],
             "kind": "furniture", "colour": "dark", "draw": False}
        if p['rot'] != H.IDQ:
            d["rot"] = [round(v, 6) for v in p['rot']]
        out.append(d)
    return out


def manifest():
    H.build()
    build()
    return {
        "_comment": "Starter-ship interior (#370): furniture colliders and local lights, ship body frame. Written by art/starter_ship/interior.py. Do not edit by hand.",
        "version": 1,
        "boxes": collider_boxes(),
        "lights": [dict(l) for l in LIGHTS],
        "model": {"path": "ship/starter_trial/interior.glb", "offset": [0.0, MAIN, 0.0], "turn_y_deg": 90},
    }


if __name__ == '__main__':
    import json
    m = manifest()
    print(json.dumps({k: (len(v) if isinstance(v, list) else v) for k, v in m.items()}, indent=1))
    for line in check_layout():
        print(line)
