"""Starter-ship hull layout (#366): every part in the GAME ship body frame, no Blender.

One list of parts feeds both the visible model and the collider manifest, so a floor the walker stands
on is the same box the eye sees. Parts that only shape the outside (wing chamfers, roof masses,
nacelles, keel loft) are drawn but do not collide; parts that collide but are hidden (under-stair
blocks) are not drawn.

Ship body frame: x starboard, y up, z aft (bow along -z), metres, origin on the support plane (the
bottom of the landing feet) under the main-deck centre. Blender (bow +X, port +Y, up +Z, origin at the
main-deck centre floor top) is reached with g2b: (x, y, z) -> (-z, -x, y - MAIN).

Silhouette after revision 4 (`art/ship/starting_ship.py`): low glazed nose, chunky wing masses on both
sides of the main deck, a stepped stern (spine hump, turret drum, engine block) and nacelles on pylons.
The interior is new: a straight broad stair in a double-height cargo bay replaces the study's ladder.
"""
import math

MAIN = 4.10          # main-deck floor top (study z 0)
LOWER = 1.20         # lower-deck floor top (study z -2.90)
SLAB = 0.25          # floor thickness
CEIL = 6.90          # main-deck ceiling (2.8 m clear, as in the study)
ROOF = 0.25          # inner roof slab
HW = 3.60            # inner half width of the spine (bridge, corridor, cargo bay, lower deck)
WALL = 0.20          # interior wall thickness
BOW = -14.0          # bridge glass line
CHAMFER_Z = -12.5    # bridge side walls turn into the glazed nose corners here
NOSE_HW = 2.4        # half width of the front glass
BRIDGE_AFT = -8.5    # aft face of the bridge portal bulkhead (bulkhead -8.7 .. -8.5)
PORTAL_HW, PORTAL_H = 1.8, 2.4
MESS = (-8.5, -2.5)  # mess alcove along z (port wing)
MESS_X = -6.4        # inner face of the mess outer wall
WING_X = 6.9         # outer face of the wing masses
WING_Z = (-8.7, 12.0)
LOWER_FWD = -2.0     # inner face of the lower deck's forward wall
BULK = 4.0           # bulkhead centre (3.9 .. 4.1), service doorway in it
DOOR_W, DOOR_H = 1.6, 2.2
MAIN_AFT = 4.6       # aft edge of the main deck: the gallery over the cargo bay
STERN = 14.0         # inner face of the stern wall
STERN_OUT = 14.25    # outer face: ramp hinge line
STAIR_X = (1.1, 3.6) # stair band (clear between rail and wall)
RAIL_X = (1.0, 1.1)
STAIR_FOOT = 10.0    # stair top face meets the lower floor here
STAIR_TH = 0.30
RAMP_W = 2.9
RAMP_LEN = 3.5       # length * sin(angle) = LOWER: the lowered leaf's top face reaches the ground
RAMP_TH = 0.12
OPEN_HW = 1.55       # stern opening half width (ramp 2.9 + 0.1 each side)
OPEN_TOP = LOWER + RAMP_LEN + 0.05
FEET = ((-4.6, -7.8), (4.6, -7.8), (-4.6, 10.6), (4.6, 10.6))  # (x, z) of the landing feet
# #378 precision landing: the front glass's posts sit beside the nose line, not on it, and the front
# and nose-corner glass reaches down to this sill so the pilot sees the ground ahead over the bow.
BOW_POSTS = (-0.6, 0.6)
BOW_SILL = MAIN + 0.05
# The helm console in two pods with a clear gap on the nose line (x, half widths from the centre).
CONSOLE_GAP_HW = 0.45
CONSOLE_HW = 1.0

# ---- the service space (#393): the reactor under an opening in the main deck, and its machines.
# Machine spots are floor points; their models face the given direction (glTF +Z).
REACTOR_AT = (0.0, LOWER, 0.2)
REACTOR_H = 5.05                # top at y 6.25, 2.15 m above the main deck, 0.65 m under its ceiling
REACTOR_R = 1.2                 # footprint radius, canister bay included
OPEN_X = 1.35                   # opening half width
OPEN_Z = (-1.15, 1.55)          # opening along z, centred on the reactor axis
OPEN_CHAMFER = 0.5              # its corners, cut for an octagonal look
AFT_BEVEL, AFT_LIP = 0.6, 0.04  # the aft edge's bevelled underside: length, and thickness left at the edge
RAIL_OUT = 0.03                 # the railing stands this far outside the slab edge
RAIL_H = 1.05
START_STAND_AT = (-1.9, LOWER, 1.55)
SCRAM_AT = (1.45, LOWER, 2.2)   # leaves a 1.1 m way between it and the reactor to the pump
PUMP_AT = (2.6, LOWER, -0.9)
JB_AT = (-2.6, LOWER, BULK + 0.1)       # on the bulkhead's cargo face
EXT_AT = (0.89, LOWER, 4.35)            # beside the service door, on the face of the under-stair block
# The extinguisher item in its bracket (#395): the box centre; its bottom is 0.925 m over the deck, so
# the handle meets the aim point `extinguisher_grip`.
EXT_HOOK = (EXT_AT[0], LOWER + 0.925 + 0.26, EXT_AT[2])
# The wrench on its board (#395), on the port side of the under-stair block: the hung item's box
# centre. The fire must not cut off its remedy: the hold fire (fire_core::hold) burns the deck x
# -3.6..-0.6, z 4.1..8.1 round JB-1 and hurts 0.4 m beyond it; board and standing spot are outside.
WRENCH_AT = (STAIR_X[0] - 0.06, LOWER + 1.35, 5.45)
GLAND_DEG = -79.6               # the reactor's power flange, port shoulder: seen from the service door
GLAND_R, GLAND_Y = 1.17, 0.95   # the flange's outer face, where the cable starts
# Canister slots on the reactor's starboard-aft flank: angle from +z toward +x, seat radius and
# height over the lower floor; the slot points out and 45 degrees up, so a seated canister sticks out.
SLOT_DEG = (50.0, 70.0)
SLOT_R, SLOT_Y, SLOT_TILT = 0.82, 0.94, 45.0


def octagon(off=0.0):
    """Plan (x, z) corners of the deck opening, grown outward by `off`, starting fore port, clockwise from above."""
    x, z0, z1 = OPEN_X + off, OPEN_Z[0] - off, OPEN_Z[1] + off
    c = OPEN_CHAMFER + off * (2 - math.sqrt(2))
    return [(-x + c, z0), (x - c, z0), (x, z0 + c), (x, z1 - c), (x - c, z1), (-x + c, z1), (-x, z1 - c), (-x, z0 + c)]


def in_opening(x, z, pad=0.0):
    """Is the plan point over the opening (grown by `pad`)?"""
    pts = octagon(pad)
    return all((b[0] - a[0]) * (z - a[1]) - (b[1] - a[1]) * (x - a[0]) >= 0 for a, b in zip(pts, pts[1:] + pts[:1]))


def polar(r, deg, y=0.0):
    """A point around the reactor axis: `deg` from +z (aft) toward +x (starboard), y over the lower floor."""
    a = math.radians(deg)
    return (REACTOR_AT[0] + r * math.sin(a), LOWER + y, REACTOR_AT[2] + r * math.cos(a))


def g2b(p):
    """Game ship frame -> Blender model frame (a proper rotation plus the deck offset)."""
    x, y, z = p
    return (-z, -x, y - MAIN)


# ---------------------------------------------------------------- small maths

def qmul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz)


def qrot(q, v):
    x, y, z, w = q
    vx, vy, vz = v
    # v' = v + 2w (q x v) + 2 q x (q x v)
    cx, cy, cz = y * vz - z * vy, z * vx - x * vz, x * vy - y * vx
    cx2, cy2, cz2 = y * cz - z * cy, z * cx - x * cz, x * cy - y * cx
    return (vx + 2 * (w * cx + cx2), vy + 2 * (w * cy + cy2), vz + 2 * (w * cz + cz2))


def quat_axis(axis, deg):
    h = math.radians(deg) / 2
    s = math.sin(h)
    return {'x': (s, 0.0, 0.0, math.cos(h)), 'y': (0.0, s, 0.0, math.cos(h)), 'z': (0.0, 0.0, s, math.cos(h))}[axis]


IDQ = (0.0, 0.0, 0.0, 1.0)

# ---------------------------------------------------------------- parts

PARTS = []      # dicts: name, kind (collider kind or None), mat, centre, size, rot | verts, faces, group
COLOUR = {'hull': 'hull', 'inner': 'inner', 'floor': 'floor', 'rib': 'inner', 'accent': 'accent',
          'glass': 'glass', 'dark': 'dark', 'repair': 'hull', 'ochre': 'accent', 'stripe': 'accent', 'stripe_dark': 'dark'}


def box(name, lo, hi, mat, kind=None, draw=True, group='main'):
    c = tuple((a + b) / 2 for a, b in zip(lo, hi))
    s = tuple(b - a for a, b in zip(lo, hi))
    assert min(s) > 0, (name, lo, hi)
    PARTS.append(dict(name=name, kind=kind, mat=mat, centre=c, size=s, rot=IDQ, draw=draw, group=group))


def obox(name, centre, size, rot, mat, kind=None, draw=True, group='main'):
    PARTS.append(dict(name=name, kind=kind, mat=mat, centre=tuple(centre), size=tuple(size), rot=tuple(rot), draw=draw, group=group))


def seg(name, a, b, y0, y1, thick, mat, kind=None, draw=True, group='main'):
    """Upright wall from plan point a=(x,z) to b=(x,z), centred on the line."""
    dx, dz = b[0] - a[0], b[1] - a[1]
    L = math.hypot(dx, dz)
    ang = math.degrees(math.atan2(-dz, dx))   # RotY(ang) turns local +x onto the segment
    obox(name, ((a[0] + b[0]) / 2, (y0 + y1) / 2, (a[1] + b[1]) / 2), (L, y1 - y0, thick), quat_axis('y', ang), mat, kind, draw, group)


def mesh(name, verts, faces, mat, group='main', mats=None):
    """Free mesh in the game frame (drawn only). mats: material per face, else mat."""
    PARTS.append(dict(name=name, kind=None, mat=mat, verts=list(verts), faces=list(faces), mats=mats, draw=True, group=group))


def prism(name, poly, axis, a0, a1, mat, group='main'):
    """Polygon poly (2D, in the two other axes in x,y,z order) extruded along axis from a0 to a1."""
    def P(u, v, a):
        return {'x': (a, u, v), 'y': (u, a, v), 'z': (u, v, a)}[axis]
    n = len(poly)
    verts = [P(u, v, a0) for u, v in poly] + [P(u, v, a1) for u, v in poly]
    faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))] + [(i, (i + 1) % n, (i + 1) % n + n, i + n) for i in range(n)]
    mesh(name, verts, faces, mat, group)


def box_corners(p):
    hx, hy, hz = (s / 2 for s in p['size'])
    out = []
    for sx, sy, sz in [(-1, -1, -1), (1, -1, -1), (1, 1, -1), (-1, 1, -1), (-1, -1, 1), (1, -1, 1), (1, 1, 1), (-1, 1, 1)]:
        r = qrot(p['rot'], (sx * hx, sy * hy, sz * hz))
        out.append(tuple(c + d for c, d in zip(p['centre'], r)))
    return out


BOX_FACES = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]


def deck_half_width(z):
    """Inner half width of the main deck at z (the glazed nose corners cut it)."""
    if z >= CHAMFER_Z:
        return HW
    t = (z - (BOW - 0.125)) / (CHAMFER_Z - (BOW - 0.125))
    return NOSE_HW + t * (HW + WALL / 2 - NOSE_HW) - 0.15


def stair_geometry():
    rise, run = MAIN - LOWER, STAIR_FOOT - MAIN_AFT
    ang = math.atan2(rise, run)
    return rise, run, ang


def stair_top_y(z):
    _, _, ang = stair_geometry()
    return MAIN - (z - MAIN_AFT) * math.tan(ang)


# ---------------------------------------------------------------- build

def main_floor():
    """The main deck with the opening over the reactor: four strips and four corner pieces."""
    W, (z0, z1), x, c = HW, OPEN_Z, OPEN_X, OPEN_CHAMFER
    y0 = MAIN - SLAB
    # `main_floor` stays the name of the biggest piece: the game's hull test looks it up.
    box('main_floor', (-W, y0, BOW), (W, MAIN, z0), 'floor', 'floor', draw=False)
    box('main_floor_aft', (-W, y0, z1), (W, MAIN, MAIN_AFT), 'floor', 'floor', draw=False)
    box('main_floor_port', (-W, y0, z0), (-x, MAIN, z1), 'floor', 'floor', draw=False)
    box('main_floor_stbd', (x, y0, z0), (W, MAIN, z1), 'floor', 'floor', draw=False)
    # A corner piece is a box lying along the chamfer, reaching outward to the corner it cuts.
    depth = c / math.sqrt(2) + 0.02
    for sx, sz, tag in ((-1, -1, 'fp'), (1, -1, 'fs'), (-1, 1, 'ap'), (1, 1, 'as')):
        zc = z0 if sz < 0 else z1
        mid = (sx * (x - c / 2), zc - sz * c / 2)
        out = (sx / math.sqrt(2), sz / math.sqrt(2))
        centre = (mid[0] + out[0] * depth / 2, MAIN - SLAB / 2, mid[1] + out[1] * depth / 2)
        obox(f'main_floor_corner_{tag}', centre, (c * math.sqrt(2) + 0.7, SLAB, depth), quat_axis('y', 45.0 if sx * sz > 0 else -45.0), 'floor', 'floor', draw=False)
    fwd = [(-NOSE_HW, BOW), (NOSE_HW, BOW), (W, CHAMFER_Z + 0.1), (W, z0), (-W, z0), (-W, CHAMFER_Z + 0.1)]
    prism('main_floor_drawn', fwd, 'y', y0, MAIN, 'floor')
    # Aft of the opening the underside is bevelled away: from the service door the heart's lobes
    # would otherwise be behind the slab.
    hx, z2 = x - c, z1 + AFT_BEVEL
    prism('main_floor_drawn_aft', [(-W, z2), (W, z2), (W, MAIN_AFT), (-W, MAIN_AFT)], 'y', y0, MAIN, 'floor')
    for x0, x1, tag in ((-W, -hx, 'port'), (hx, W, 'stbd')):
        prism(f'main_floor_drawn_aft_{tag}', [(x0, z1), (x1, z1), (x1, z2), (x0, z2)], 'y', y0, MAIN, 'floor')
    prism('main_floor_drawn_bevel', [(MAIN - AFT_LIP, z1), (MAIN, z1), (MAIN, z2), (y0, z2)], 'x', -hx, hx, 'floor')
    for s, tag in ((-1, 'port'), (1, 'stbd')):
        poly = [(s * W, z0), (s * (x - c), z0), (s * x, z0 + c), (s * x, z1 - c), (s * (x - c), z1), (s * W, z1)]
        prism(f'main_floor_drawn_{tag}', poly, 'y', y0, MAIN, 'floor')
    # Invisible lid at deck height inside the railing: nobody can walk there, a thrown case rests
    # there instead of dropping into the reactor, and the game's floor survey finds no hole.
    box('shaft_catch', (-x, y0, z0), (x, MAIN - 0.01, z1), 'dark', 'furniture', draw=False)


def railing():
    """The shaft's edge: a bright fascia with a kick lip, posts, a mid bar and a yellow handrail."""
    edge, line = octagon(-0.02), octagon(RAIL_OUT)
    for i in range(8):
        a, b = edge[i], edge[(i + 1) % 8]
        deep = AFT_LIP if i == 4 else SLAB + 0.03      # side 4 is the aft edge: only the kick lip
        seg(f'shaft_fascia_{i}', a, b, MAIN - deep, MAIN + 0.12, 0.05 + 0.002 * (i % 2), 'accent', draw=True)
        a, b = line[i], line[(i + 1) % 8]
        seg(f'shaft_rail_mid_{i}', a, b, MAIN + 0.55, MAIN + 0.60, 0.04 + 0.002 * (i % 2), 'rib')
        seg(f'shaft_handrail_{i}', a, b, MAIN + RAIL_H - 0.08, MAIN + RAIL_H + 0.002 * (i % 2), 0.085, 'accent')
        # One collider per side and chamfer.
        seg(f'shaft_rail_{i}', a, b, MAIN, MAIN + RAIL_H, 0.08, 'accent', 'rail', draw=False)
    posts = list(line)
    for i in (2, 6):      # the long sides get a middle post
        posts.append(tuple((p + q) / 2 for p, q in zip(line[i], line[(i + 1) % 8])))
    for i, (x, z) in enumerate(posts):
        box(f'shaft_post_{i}', (x - 0.025, MAIN, z - 0.025), (x + 0.025, MAIN + RAIL_H - 0.04, z + 0.025), 'dark')


def machine_colliders():
    """Furniture boxes of the machines (their models are separate .glb files at the anchors)."""
    def solid(name, lo, hi):
        box(name, lo, hi, 'dark', 'furniture', draw=False, group='machine')

    x, y, z = REACTOR_AT
    # Fat base, slim column, wide crown, each two crossed arms and a square (an octagon near enough).
    # The canister slots stick out over the base and must stay in view.
    for part, lo, hi, arm, half, core in (('base', 0.0, 1.08, 1.18, 0.55, 0.9), ('column', 1.08, 4.1, 0.86, 0.36, 0.63),
                                          ('crown', 4.1, REACTOR_H, 1.1, 0.5, 0.82)):
        solid(f'reactor_{part}_x', (x - arm, y + lo, z - half), (x + arm, y + hi, z + half))
        solid(f'reactor_{part}_z', (x - half, y + lo, z - arm), (x + half, y + hi, z + arm))
        solid(f'reactor_{part}_block', (x - core, y + lo, z - core), (x + core, y + hi - 0.005, z + core))
    x, y, z = START_STAND_AT
    solid('start_stand', (x - 0.45, y, z - 0.28), (x + 0.45, y + 0.92, z + 0.26))
    solid('start_stand_desk', (x - 0.45, y + 0.92, z - 0.28), (x + 0.45, y + 1.1, z - 0.05))
    solid('start_stand_column', (x - 0.47, y + 1.15, z - 0.26), (x - 0.21, y + 2.12, z))
    x, y, z = SCRAM_AT
    solid('scram_pedestal', (x - 0.24, y, z - 0.22), (x + 0.24, y + 1.0, z + 0.22))
    x, y, z = PUMP_AT
    solid('coolant_pump', (x - 0.42, y, z - 0.3), (x + 0.42, y + 1.2, z + 0.3))
    x, y, z = JB_AT
    # The box and, down to the deck, its cable foot: what a sliding case touches.
    solid('junction_box_1', (x - 0.45, y + 0.35, z), (x + 0.45, y + 1.35, z + 0.24))
    solid('junction_box_1_foot', (x - 0.33, y, z), (x + 0.33, y + 0.37, z + 0.29))


def build():
    PARTS.clear()
    W = HW
    # ---- floors (dark nonslip). The lower floor runs through the stern wall to the hinge line: no sill.
    box('lower_floor', (-W, LOWER - SLAB, LOWER_FWD), (W, LOWER, STERN), 'floor', 'floor')
    # Loading sill in the stern opening: yellow/black stripes, flush with the floor.
    n = 8
    for i in range(n):
        x0 = -OPEN_HW + 2 * OPEN_HW * i / n
        box(f'ramp_sill_{i}', (x0, LOWER - SLAB, STERN), (x0 + 2 * OPEN_HW / n, LOWER, STERN_OUT),
            'stripe' if i % 2 == 0 else 'stripe_dark', 'floor' if i == 0 else None)
    # One collider covers the whole sill (the striped boxes above draw it).
    PARTS[-n]['kind'] = None
    box('ramp_sill', (-OPEN_HW, LOWER - SLAB, STERN), (OPEN_HW, LOWER, STERN_OUT), 'floor', 'floor', draw=False)
    main_floor()
    box('mess_floor', (MESS_X, MAIN - SLAB, MESS[0]), (-W, MAIN, MESS[1]), 'floor', 'floor')

    # ---- spine side walls (inner grey). Port is open where the mess alcove is.
    T = WALL
    for s, nm in ((1, 'stbd'), (-1, 'port')):
        x0, x1 = sorted((s * W, s * (W + T)))
        if s > 0:
            box(f'side_{nm}_fwd', (x0, MAIN - SLAB, BRIDGE_AFT - 0.2), (x1, CEIL, LOWER_FWD - T), 'inner', 'wall')
        else:
            box(f'side_{nm}_fwd', (x0, MAIN - SLAB, MESS[1]), (x1, CEIL, LOWER_FWD - T), 'inner', 'wall')
            # Pillars at both ends of the mess opening (pale frames).
            for z in (MESS[0], MESS[1]):
                box(f'mess_pillar_{z:+.1f}', (x0 - 0.05, MAIN, z - 0.2 if z > -5 else z - 0.07), (x1 + 0.05, CEIL - 0.01, z + 0.07 if z > -5 else z + 0.2), 'rib')
        box(f'side_{nm}_aft', (x0, LOWER - SLAB, LOWER_FWD - T), (x1, CEIL, STERN), 'inner', 'wall')

    # ---- bridge: portal bulkhead, glazed nose
    for s in (-1, 1):
        x0, x1 = sorted((s * PORTAL_HW, s * W))
        box(f'bridge_bulkhead_{"p" if s < 0 else "s"}', (x0, MAIN, BRIDGE_AFT - 0.2), (x1, CEIL, BRIDGE_AFT), 'inner', 'wall')
    box('bridge_portal_head', (-PORTAL_HW, MAIN + PORTAL_H, BRIDGE_AFT - 0.2), (PORTAL_HW, CEIL, BRIDGE_AFT), 'inner', 'wall')
    for s in (-1, 1):
        box(f'bridge_portal_frame_{"p" if s < 0 else "s"}', (s * PORTAL_HW - 0.08, MAIN, BRIDGE_AFT - 0.25), (s * PORTAL_HW + 0.08, MAIN + PORTAL_H + 0.08, BRIDGE_AFT + 0.05), 'rib')
    box('bridge_portal_frame_top', (-PORTAL_HW - 0.08, MAIN + PORTAL_H, BRIDGE_AFT - 0.25), (PORTAL_HW + 0.08, MAIN + PORTAL_H + 0.12, BRIDGE_AFT + 0.05), 'rib')
    GL_SILL, GL_HEAD = MAIN + 0.25, CEIL - 0.30
    SZ = (CHAMFER_Z + 0.3, BRIDGE_AFT - 0.5)      # side glass along z
    for s in (-1, 1):
        tag = 'p' if s < 0 else 's'
        x0, x1 = sorted((s * W, s * (W + T)))
        box(f'bridge_side_{tag}_fwd', (x0, MAIN - SLAB, CHAMFER_Z), (x1, CEIL, SZ[0]), 'inner', 'wall')
        box(f'bridge_side_{tag}_aft', (x0, MAIN - SLAB, SZ[1]), (x1, CEIL, BRIDGE_AFT - 0.2), 'inner', 'wall')
        box(f'bridge_side_{tag}_sill', (x0, MAIN - SLAB, SZ[0]), (x1, GL_SILL, SZ[1]), 'inner', 'wall')
        box(f'bridge_side_{tag}_head', (x0, GL_HEAD, SZ[0]), (x1, CEIL, SZ[1]), 'inner', 'wall')
        box(f'window_bridge_side_{tag}', (x0 + 0.075, GL_SILL, SZ[0]), (x1 - 0.075, GL_HEAD, SZ[1]), 'glass', 'glass')
        f0, f1 = sorted((s * (W - 0.04), s * (W + T + 0.2)))   # 4 cm proud inside, 20 cm outside
        for z in (SZ[0], (SZ[0] + SZ[1]) / 2, SZ[1]):
            box(f'bridge_side_{tag}_mullion_{z:+.1f}', (f0, GL_SILL, z - 0.07), (f1, GL_HEAD, z + 0.07), 'ochre')
        for y in (GL_SILL, GL_HEAD):
            box(f'bridge_side_{tag}_frame_{y:.2f}', (f0, y - 0.07, SZ[0] - 0.07), (f1, y + 0.07, SZ[1] + 0.07), 'ochre')
    # Front: sill (hull), glass, header. The frame members are a muted ochre.
    box('bow_sill', (-NOSE_HW, MAIN - SLAB, BOW - 0.25), (NOSE_HW, BOW_SILL, BOW), 'hull', 'wall')
    box('bow_header', (-NOSE_HW, GL_HEAD, BOW - 0.25), (NOSE_HW, CEIL + ROOF, BOW), 'hull', 'wall')
    box('window_bridge', (-NOSE_HW, BOW_SILL, BOW - 0.15), (NOSE_HW, GL_HEAD, BOW - 0.10), 'glass', 'glass')
    for x in (-NOSE_HW, *BOW_POSTS, NOSE_HW):
        box(f'bow_mullion_{x:+.1f}', (x - 0.07, BOW_SILL, BOW - 0.22), (x + 0.07, GL_HEAD, BOW - 0.03), 'ochre')
    for y in (BOW_SILL, GL_HEAD):
        box(f'bow_frame_{y:.2f}', (-NOSE_HW - 0.07, y - 0.07, BOW - 0.22), (NOSE_HW + 0.07, y + 0.07, BOW - 0.03), 'ochre')
    # Nose corners: glazed diagonals from the side walls to the front glass.
    for s in (-1, 1):
        a, b = (s * (W + T / 2), CHAMFER_Z), (s * NOSE_HW, BOW - 0.125)
        tag = 'p' if s < 0 else 's'
        seg(f'nose_sill_{tag}', a, b, MAIN - SLAB, BOW_SILL, 0.25, 'hull', 'wall')
        seg(f'nose_header_{tag}', a, b, GL_HEAD, CEIL + ROOF, 0.25, 'hull', 'wall')
        seg(f'window_nose_{tag}', a, b, BOW_SILL, GL_HEAD, 0.05, 'glass', 'glass')
        for y in (BOW_SILL, GL_HEAD):
            seg(f'nose_frame_{tag}_{y:.2f}', a, b, y - 0.07, y + 0.07, 0.19, 'ochre')
        for p in (a, b):
            box(f'nose_post_{tag}_{p[1]:.1f}', (p[0] - 0.09, BOW_SILL, p[1] - 0.09), (p[0] + 0.09, GL_HEAD, p[1] + 0.09), 'ochre')
    # Helm placeholder (helm.glb draws the console): two low pods beside the nose line, so the pilot
    # sees down over the bow between them (#378).
    for s in (-1, 1):
        x0, x1 = sorted((s * CONSOLE_GAP_HW, s * CONSOLE_HW))
        box(f'helm_console_{"p" if s < 0 else "s"}', (x0, MAIN, BOW + 0.1), (x1, MAIN + 0.75, BOW + 0.9), 'dark', 'furniture')

    # ---- mess alcove (port): outer wall with the side window, fore and aft walls.
    MW = (MESS_X - 0.25, MESS_X)
    WIN_Z = (-7.5, -3.5)
    WIN_Y = (MAIN + 0.85, MAIN + 2.25)
    box('mess_wall_fwd_end', (MW[0], MAIN - SLAB, MESS[0]), (MW[1], CEIL, WIN_Z[0]), 'inner', 'wall')
    box('mess_wall_aft_end', (MW[0], MAIN - SLAB, WIN_Z[1]), (MW[1], CEIL, MESS[1]), 'inner', 'wall')
    box('mess_wall_sill', (MW[0], MAIN - SLAB, WIN_Z[0]), (MW[1], WIN_Y[0], WIN_Z[1]), 'inner', 'wall')
    box('mess_wall_head', (MW[0], WIN_Y[1], WIN_Z[0]), (MW[1], CEIL, WIN_Z[1]), 'inner', 'wall')
    box('window_mess', (MW[0] + 0.1, WIN_Y[0], WIN_Z[0]), (MW[1] - 0.1, WIN_Y[1], WIN_Z[1]), 'glass', 'glass')
    for z in (WIN_Z[0], (WIN_Z[0] + WIN_Z[1]) / 2, WIN_Z[1]):
        box(f'mess_mullion_{z:+.1f}', (MW[0] - 0.02, WIN_Y[0], z - 0.06), (MW[1] + 0.03, WIN_Y[1], z + 0.06), 'accent')
    for y in WIN_Y:
        box(f'mess_frame_{y:.2f}', (MW[0] - 0.02, y - 0.06, WIN_Z[0] - 0.06), (MW[1] + 0.03, y + 0.06, WIN_Z[1] + 0.06), 'accent')
    box('mess_wall_fwd', (MW[0], MAIN - SLAB, MESS[0] - 0.2), (-W, CEIL, MESS[0]), 'inner', 'wall')
    box('mess_wall_aft', (MW[0], MAIN - SLAB, MESS[1]), (-W, CEIL, MESS[1] + 0.2), 'inner', 'wall')
    box('mess_roof', (MW[0], CEIL, MESS[0] - 0.2), (-W - T, CEIL + ROOF, MESS[1] + 0.2), 'inner', 'roof')

    # ---- closed doors to the placeholder rooms (crew, lab: starboard; equipment: port)
    for name, s, z, stripe in (('door_crew', 1, -5.5, 'accent'), ('door_lab', 1, 0.8, 'accent'), ('door_equipment', -1, 0.8, 'accent')):
        x_in = s * W
        lo, hi = sorted((x_in, x_in - s * 0.04))
        box(name + '_leaf', (lo, MAIN, z - 0.75), (hi, MAIN + DOOR_H, z + 0.75), 'dark')
        lo2, hi2 = sorted((x_in - s * 0.04, x_in - s * 0.06))
        box(name + '_stripe', (lo2, MAIN + 1.0, z - 0.6), (hi2, MAIN + 1.2, z + 0.6), stripe)
        for dz in (-0.85, 0.85):
            box(f'{name}_jamb_{dz:+.1f}', (min(x_in, x_in - s * 0.08), MAIN, z + dz - 0.1), (max(x_in, x_in - s * 0.08), MAIN + DOOR_H + 0.1, z + dz + 0.1), 'rib')
        box(name + '_head', (min(x_in, x_in - s * 0.08), MAIN + DOOR_H, z - 0.95), (max(x_in, x_in - s * 0.08), MAIN + DOOR_H + 0.15, z + 0.95), 'rib')

    # ---- roof (inner face grey; the outside is covered by the roof masses)
    box('roof', (-W - T, CEIL, BOW - 0.25), (W + T, CEIL + ROOF, STERN_OUT), 'inner', 'roof', draw=False)
    box('roof_drawn', (-W - T, CEIL, CHAMFER_Z), (W + T, CEIL + ROOF, STERN_OUT), 'inner')
    prism('roof_nose', [(-NOSE_HW, BOW - 0.01), (NOSE_HW, BOW - 0.01), (W, CHAMFER_Z), (-W, CHAMFER_Z)], 'y', CEIL, CEIL + ROOF - 0.01, 'inner')

    # ---- lower deck: forward wall, bulkhead with the service doorway, stern wall with the ramp opening
    LC = MAIN - SLAB   # lower-deck ceiling
    box('lower_fwd_wall', (-W - T, LOWER - SLAB, LOWER_FWD - T), (W + T, LC, LOWER_FWD), 'inner', 'wall')
    hd = DOOR_W / 2
    box('bulkhead_port', (-W, LOWER, BULK - 0.1), (-hd, LC, BULK + 0.1), 'inner', 'wall')
    box('bulkhead_stbd', (hd, LOWER, BULK - 0.1), (W, LC, BULK + 0.1), 'inner', 'wall')
    box('bulkhead_head', (-hd, LOWER + DOOR_H, BULK - 0.1), (hd, LC, BULK + 0.1), 'inner', 'wall')
    for s in (-1, 1):
        jx0, jx1 = sorted((s * hd, s * (hd + 0.12)))
        box(f'service_jamb_{"p" if s < 0 else "s"}', (jx0, LOWER, BULK - 0.14), (jx1, LOWER + DOOR_H + 0.12, BULK + 0.14), 'accent')
    box('service_head_frame', (-hd - 0.1, LOWER + DOOR_H, BULK - 0.14), (hd + 0.1, LOWER + DOOR_H + 0.12, BULK + 0.14), 'accent')
    # Stern: inner liner (grey) and outer plate (hull), the opening between them as tall as the raised ramp.
    for s in (-1, 1):
        tag = 'port' if s < 0 else 'stbd'
        lo, hi = sorted((s * OPEN_HW, s * (W + T)))
        box(f'stern_{tag}', (lo, LOWER, STERN), (hi, CEIL, STERN + 0.1), 'inner', 'wall')
        lo2, hi2 = sorted((s * OPEN_HW, s * (W + T + 0.17)))
        box(f'stern_{tag}_outer', (lo2, LOWER - SLAB, STERN + 0.1), (hi2, CEIL + ROOF, STERN_OUT), 'hull', None)
        # Opening frame: chunky yellow posts beside the opening (outside the clear width).
        px0, px1 = sorted((s * OPEN_HW, s * (OPEN_HW + 0.18)))
        box(f'stern_post_{tag}', (px0, LOWER, STERN - 0.05), (px1, OPEN_TOP + 0.18, STERN_OUT + 0.06), 'accent')
    box('stern_head', (-OPEN_HW, OPEN_TOP, STERN), (OPEN_HW, CEIL, STERN + 0.1), 'inner', 'wall')
    box('stern_head_outer', (-OPEN_HW, OPEN_TOP, STERN + 0.1), (OPEN_HW, CEIL + ROOF, STERN_OUT), 'hull', None)
    box('stern_head_frame', (-OPEN_HW - 0.18, OPEN_TOP, STERN - 0.05), (OPEN_HW + 0.18, OPEN_TOP + 0.18, STERN_OUT + 0.06), 'accent')
    # The stern outer plates carry the collision of the stern liners' outer half too.
    for p in PARTS:
        if p['name'] in ('stern_port_outer', 'stern_stbd_outer', 'stern_head_outer'):
            p['kind'] = 'wall'

    # ---- stair: one sloped slab, top face from the lower floor (z STAIR_FOOT) to the gallery edge
    rise, run, ang = stair_geometry()
    deg = math.degrees(ang)
    q = quat_axis('x', deg)     # local +z runs aft and down the stair, local +y is the tread normal
    ext = 0.5                   # the slab runs on under the lower floor at the foot
    L = math.hypot(rise, run) + ext
    d = (0.0, -math.sin(ang), math.cos(ang))
    nrm = (0.0, math.cos(ang), math.sin(ang))
    top = (0.0, MAIN, MAIN_AFT)
    cx = (STAIR_X[0] + STAIR_X[1]) / 2
    c = (cx, top[1] + d[1] * L / 2 - nrm[1] * STAIR_TH / 2, top[2] + d[2] * L / 2 - nrm[2] * STAIR_TH / 2)
    obox('stair', c, (STAIR_X[1] - STAIR_X[0], STAIR_TH, L), q, 'floor', 'stair', draw=False)
    # Drawn: a solid wedge whose sloped face is the collider's top face, with yellow nosing stripes.
    prism('stair_body', [(LOWER - SLAB, MAIN_AFT), (LOWER - SLAB, STAIR_FOOT), (LOWER, STAIR_FOOT), (MAIN, MAIN_AFT)], 'x', STAIR_X[0], STAIR_X[1], 'floor')
    prism('stair_under_gallery', [(LOWER, BULK + 0.1), (LOWER, MAIN_AFT), (MAIN - SLAB, MAIN_AFT), (MAIN - SLAB, BULK + 0.1)], 'x', STAIR_X[0] - 0.1, STAIR_X[1], 'inner')
    steps = 9
    for i in range(1, steps):
        z = MAIN_AFT + run * i / steps
        y = stair_top_y(z)
        obox(f'stair_stripe_{i}', (cx, y + 0.004, z), (STAIR_X[1] - STAIR_X[0] - 0.1, 0.012, 0.10), q, 'accent')
    # Hidden blocks under the slab keep the walker from crawling under the stair.
    box('stair_under_gallery_block', (STAIR_X[0] - 0.1, LOWER, BULK + 0.1), (STAIR_X[1], MAIN - SLAB, MAIN_AFT), 'inner', 'wall', draw=False)
    nseg = 4
    for i in range(nseg):
        za = MAIN_AFT + run * i / nseg
        zb = MAIN_AFT + run * (i + 1) / nseg
        ytop = stair_top_y(zb) - STAIR_TH / math.cos(ang) - 0.02
        if ytop > LOWER + 0.2:
            box(f'stair_under_{i}', (STAIR_X[0], LOWER, za), (STAIR_X[1], ytop, zb), 'inner', 'wall', draw=False)
    # Inboard balustrade: a sloped solid panel 1.0 m over the tread line, handrail on top.
    rl = math.hypot(rise, run)
    rc = (sum(RAIL_X) / 2, top[1] + d[1] * rl / 2 + nrm[1] * 0.5, top[2] + d[2] * rl / 2 + nrm[2] * 0.5)
    obox('stair_rail', rc, (RAIL_X[1] - RAIL_X[0], 1.0, rl), q, 'rib', 'rail')
    hc = (sum(RAIL_X) / 2, top[1] + d[1] * rl / 2 + nrm[1] * 1.02, top[2] + d[2] * rl / 2 + nrm[2] * 1.02)
    obox('stair_handrail', hc, (0.16, 0.08, rl + 0.1), q, 'accent')
    # Stringer below the rail on the inboard side of the wedge (pale rib, visual).
    # Gallery rail along the main deck's aft edge, open where the stair arrives.
    box('gallery_rail', (-W, MAIN, MAIN_AFT - 0.12), (RAIL_X[0], MAIN + 1.05, MAIN_AFT), 'rib', 'rail')
    box('gallery_handrail', (-W, MAIN + 1.0, MAIN_AFT - 0.16), (RAIL_X[1], MAIN + 1.1, MAIN_AFT + 0.04), 'accent')
    box('gallery_fascia', (-W, MAIN - SLAB - 0.02, MAIN_AFT - 0.02), (W, MAIN + 0.02, MAIN_AFT + 0.04), 'accent')

    # ---- interior ribs (pale), cargo bay and main deck: visual only, a few cm proud of the walls
    for z in (6.0, 8.0, 10.0, 12.0):
        for s in (-1, 1):
            if s > 0 and z <= STAIR_FOOT:
                y0 = stair_top_y(z) + 0.02
            else:
                y0 = LOWER
            lo, hi = sorted((s * W, s * (W - 0.06)))
            box(f'rib_bay_{z:.0f}_{s:+d}', (lo, y0, z - 0.1), (hi, CEIL, z + 0.1), 'rib')
        box(f'rib_bay_roof_{z:.0f}', (-W, CEIL - 0.08, z - 0.1), (W, CEIL, z + 0.1), 'rib')
    for z in (-11.0, -6.5, -4.0, -1.5, 2.6):
        box(f'rib_deck_roof_{z:+.1f}', (-W, CEIL - 0.08, z - 0.1), (W, CEIL, z + 0.1), 'rib')
    for z in (-1.0, 1.0, 3.0):
        if not OPEN_Z[0] - 0.1 < z < OPEN_Z[1] + 0.1:
            box(f'rib_lower_roof_{z:+.0f}', (-W, LC - 0.08, z - 0.1), (W, LC, z + 0.1), 'rib')
            continue
        for s, tag in ((-1, 'p'), (1, 's')):
            lo, hi = sorted((s * (OPEN_X + 0.03), s * W))
            box(f'rib_lower_roof_{z:+.0f}_{tag}', (lo, LC - 0.08, z - 0.1), (hi, LC, z + 0.1), 'rib')

    railing()
    machine_colliders()
    build_exterior()


def build_exterior():
    W, T = HW, WALL
    # ---- keel: one open-top loft under the decks, deepest under the lower deck, rising to a low nose
    keel_bottom = [(-14.5, 3.05), (-12.5, 2.65), (-6.0, 1.75), (-1.0, 0.55), (12.6, 0.55), (STERN_OUT, 0.95)]

    def interp(pts, z):
        if z <= pts[0][0]:
            return pts[0][1]
        for (z0, v0), (z1, v1) in zip(pts, pts[1:]):
            if z <= z1:
                return v0 + (v1 - v0) * (z - z0) / (z1 - z0)
        return pts[-1][1]

    def top_hw(z):
        if z < CHAMFER_Z:   # nose: the glazed corners narrow it
            t = (z - BOW) / (CHAMFER_Z - BOW)
            return NOSE_HW + 0.15 + t * (W + T - NOSE_HW + 0.05) if z >= BOW else NOSE_HW + 0.15
        if WING_Z[0] <= z <= WING_Z[1]:
            return WING_X - max(0.0, z - (WING_Z[1] - 1.2))
        return W + T + 0.15

    stations = sorted({-14.5, BOW, -13.25, CHAMFER_Z, -10.5, WING_Z[0] - 0.05, WING_Z[0], -6.0, -2.2, -1.0, 4.0, 8.0, WING_Z[1] - 1.2, WING_Z[1], WING_Z[1] + 0.05, 12.6, 13.4, STERN_OUT})
    rings = []
    for z in stations:
        tw = top_hw(z)
        yb = interp(keel_bottom, z)
        kw = W + T + 0.15                      # keel side face, just outside the lower-deck walls
        chine = max(yb + 0.55, 2.1)
        belly_y = MAIN - SLAB - 0.3 if tw > kw + 0.1 else MAIN - SLAB
        kb = max(1.6, kw - 1.0)
        pts = [(tw, MAIN - SLAB), (tw, belly_y), (kw, chine), (kw, yb + 0.35), (kb, yb)]
        if z < -12.4:   # nose: narrower keel
            pts = [(tw, MAIN - SLAB), (tw, MAIN - SLAB - 0.15), (tw - 0.2, chine), (tw - 0.4, yb + 0.2), (max(1.0, tw - 1.2), yb)]
        ring = pts + [(-x, y) for x, y in reversed(pts)]
        rings.append((z, ring))
    m = len(rings[0][1])
    verts, faces, mats = [], [], []
    for z, ring in rings:
        verts += [(x, y, z) for x, y in ring]
    # segment index j between ring point j and j+1 (open at the top: no segment from the last point to the first)
    for k in range(len(rings) - 1):
        for j in range(m - 1):
            faces.append((k * m + j, (k + 1) * m + j, (k + 1) * m + j + 1, k * m + j + 1))
            mats.append(['hull', 'hull', 'dark', 'dark', 'dark', 'dark', 'dark', 'hull', 'hull'][j])
    faces.append(tuple(range(m)))       # nose cap (closed across the top under the bridge floor)
    mats.append('hull')
    # stern cap below the floor: the bit of keel face under the ramp sill
    mesh('keel', verts, faces, 'hull', mats=mats)
    # Keel colliders: the walker on the apron bumps into the hull, not into thin air.
    KX = W + T + 0.15
    box('keel_lower', (-KX, 0.55, LOWER_FWD - T), (KX, LOWER - SLAB, STERN_OUT - 0.4), 'dark', 'wall', draw=False)
    for i, (z0, z1, y0) in enumerate(((-4.0, LOWER_FWD - T, 0.85), (-6.0, -4.0, 1.35), (-9.0, -6.0, 1.75), (BOW - 0.3, -9.0, 2.25))):
        box(f'keel_fwd_{i}', (-KX, y0, z0), (KX, MAIN - SLAB, z1), 'dark', 'wall', draw=False)
    # Outer skin where the spine wall is not covered by the wings (bridge flanks, stern flanks).
    for s in (-1, 1):
        lo, hi = sorted((s * (W + T), s * (KX - 0.01)))
        tag = 'p' if s < 0 else 's'
        sz = (CHAMFER_Z + 0.3, BRIDGE_AFT - 0.5)
        box(f'skin_{tag}_bridge_fwd', (lo, MAIN - SLAB - 0.3, CHAMFER_Z), (hi, CEIL + ROOF, sz[0]), 'hull')
        box(f'skin_{tag}_bridge_aft', (lo, MAIN - SLAB - 0.3, sz[1]), (hi, CEIL + ROOF, WING_Z[0]), 'hull')
        box(f'skin_{tag}_bridge_sill', (lo, MAIN - SLAB - 0.3, sz[0]), (hi, MAIN + 0.25, sz[1]), 'hull')
        box(f'skin_{tag}_bridge_head', (lo, CEIL - 0.30, sz[0]), (hi, CEIL + ROOF, sz[1]), 'hull')
        box(f'skin_{tag}_stern', (lo, LOWER - SLAB, WING_Z[1] + 0.04), (hi, CEIL + ROOF - 0.01, STERN + 0.09), 'hull')

    # ---- wings: chunky masses beside the main deck, the aft outer corners cut at 45 degrees
    CH = 1.2
    for s in (-1, 1):
        tag = 'p' if s < 0 else 's'
        x_in, x_out = W + T, WING_X

        def X(x):
            return s * x
        zf, za = WING_Z
        y0, y1 = MAIN - SLAB - 0.3, CEIL + ROOF
        if s < 0:
            # Port: the mess stretch is built from wall pieces around the side window, the rest is one mass.
            WZ = (-7.5, -3.5)
            WY = (MAIN + 0.85, MAIN + 2.25)
            for nm, lo, hi in (('fwd', (zf, y0), (WZ[0], y1)),
                               ('aft', (WZ[1], y0), (MESS[1] + 0.2, y1)),
                               ('sill', (WZ[0], y0), (WZ[1], WY[0])),
                               ('head', (WZ[0], WY[1]), (WZ[1], y1))):
                box(f'wing_{tag}_outer_{nm}', (X(x_out), lo[1], lo[0]), (MESS_X - 0.25, hi[1], hi[0]), 'hull')
            box(f'wing_{tag}_fwd_end', (X(x_out), y0, zf - 0.04), (X(x_in), y1 - 0.01, zf - 0.01), 'hull')
            z_start = MESS[1] + 0.2
        else:
            z_start = zf
        plan = [(X(x_in), z_start), (X(x_out), z_start), (X(x_out), za - CH), (X(x_out - CH), za), (X(x_in), za)]
        prism(f'wing_{tag}_mass', plan, 'y', y0, y1, 'hull')
        # Layered roof: an overhanging slab and a smaller raised plate on it.
        o = 0.08
        roof = [(X(x_in - 0.2), zf - o), (X(x_out + o), zf - o), (X(x_out + o), za - CH + 0.03), (X(x_out - CH + 0.03), za + o), (X(x_in - 0.2), za + o)]
        prism(f'wing_{tag}_roof', roof, 'y', y1, y1 + 0.22, 'hull', group='roof')
        i = 0.5
        top = [(X(x_in), zf + i), (X(x_out - i), zf + i), (X(x_out - i), za - CH - 0.2), (X(x_out - CH - 0.2), za - i), (X(x_in), za - i)]
        prism(f'wing_{tag}_roof_plate', top, 'y', y1 + 0.22, y1 + 0.42, 'hull', group='roof')
        box(f'wing_{tag}_roof_line', (min(X(x_out - i), X(x_out - i - 0.1)), y1 + 0.42, zf + i), (max(X(x_out - i), X(x_out - i - 0.1)), y1 + 0.45, za - CH - 0.3), 'accent', group='roof')
        # Accent stripe along the outer wall at knee height.
        box(f'wing_{tag}_stripe', (min(X(x_out), X(x_out + 0.03)), MAIN + 0.3, zf + 0.5), (max(X(x_out), X(x_out + 0.03)), MAIN + 0.5, za - CH - 0.2), 'accent')
        for z in (-5.5, 0.0, 5.5, 10.0):
            if s < 0 and -7.6 < z < -3.4:
                continue
            box(f'wing_{tag}_rib_{z:+.1f}', (min(X(x_out), X(x_out + 0.12)), y0, z - 0.12), (max(X(x_out), X(x_out + 0.12)), y1, z + 0.12), 'dark')

    # ---- roof masses: bridge (low nose), spine, turret drum, engine block (stepped stern)
    yr = CEIL + ROOF
    prism('bridge_roof', [(-NOSE_HW - 0.1, yr), (NOSE_HW + 0.1, yr), (NOSE_HW - 0.2, yr + 0.3), (-NOSE_HW + 0.2, yr + 0.3)], 'z', BOW - 0.31, BOW + 0.4, 'hull', group='roof')
    nose_poly = [(-NOSE_HW - 0.1, BOW - 0.35), (NOSE_HW + 0.1, BOW - 0.35), (W + T + 0.1, CHAMFER_Z - 0.1), (W + T + 0.1, WING_Z[0]), (-W - T - 0.1, WING_Z[0]), (-W - T - 0.1, CHAMFER_Z - 0.1)]
    prism('bridge_roof_slab', [(x, z) for x, z in nose_poly], 'y', yr, yr + 0.3, 'hull', group='roof')
    box('bridge_roof_plate', (-1.8, yr + 0.3, -12.8), (1.8, yr + 0.42, -9.4), 'repair', group='roof')
    sp = [(-3.9, yr), (3.9, yr), (3.9, yr + 0.5), (3.1, yr + 1.1), (-3.1, yr + 1.1), (-3.9, yr + 0.5)]
    prism('spine_roof', sp, 'z', WING_Z[0], STERN_OUT + 0.3, 'hull', group='roof')
    # Hatch field on the spine roof (decoration: cargo comes in over the ramp).
    for z0 in (-7.4, -5.2):
        for x0 in (-2.2, 0.2):
            box(f'roof_hatch_{z0:+.1f}_{x0:+.1f}', (x0, yr + 1.1, z0), (x0 + 2.0, yr + 1.18, z0 + 1.8), 'dark' if (x0 > 0) == (z0 > -6) else 'repair', group='roof')
    # Turret drum (octagon) on the spine, a turret on top.
    r = 2.4
    octo = [(r * math.cos(math.radians(22.5 + 45 * i)), 1.0 + r * math.sin(math.radians(22.5 + 45 * i))) for i in range(8)]
    prism('turret_drum', [(x, z) for x, z in octo], 'y', yr + 1.1, yr + 2.1, 'hull', group='roof')
    octo2 = [(0.8 * x, 1.0 + 0.8 * (z - 1.0)) for x, z in octo]
    prism('turret_drum_cap', octo2, 'y', yr + 2.1, yr + 2.3, 'dark', group='roof')
    box('turret_housing', (-0.65, yr + 2.3, 0.4), (0.65, yr + 2.8, 1.8), 'hull', group='roof')
    for x in (-0.25, 0.25):
        box(f'turret_barrel_{x:+.2f}', (x - 0.06, yr + 2.45, -1.4), (x + 0.06, yr + 2.57, 0.4), 'dark', group='roof')
    # Engine block: the highest step at the stern.
    eb = [(-4.0, yr + 0.5), (4.0, yr + 0.5), (4.0, yr + 1.6), (3.4, yr + 1.95), (-3.4, yr + 1.95), (-4.0, yr + 1.6)]
    prism('engine_block', eb, 'z', 8.2, STERN_OUT + 0.4, 'hull', group='roof')
    box('engine_block_line', (-4.0, yr + 1.2, 8.15), (4.0, yr + 1.32, STERN_OUT + 0.45), 'dark', group='roof')
    for i in range(4):
        z = 9.0 + i * 1.2
        box(f'radiator_fin_{i}', (-2.8, yr + 1.95, z - 0.06), (2.8, yr + 2.35, z + 0.06), 'dark', group='roof')
    box('engine_block_patch', (1.0, yr + 1.95, 11.6), (3.0, yr + 2.01, 13.6), 'repair', group='roof')
    # Comms mast and a dish, slightly crooked.
    box('mast', (-2.6, yr + 1.95, 13.4), (-2.5, yr + 3.2, 13.5), 'dark', group='roof')
    seg('dish', (-3.2, 13.0), (-1.9, 13.8), yr + 3.0, yr + 3.6, 0.08, 'rib', group='roof')

    # ---- stern face details (outside the ramp leaf's swing, which stays within x +-1.45)
    for x in (-3.2, -2.3, 2.3, 3.2):
        box(f'stern_rib_{x:+.1f}', (x - 0.12, LOWER - SLAB, STERN_OUT), (x + 0.12, CEIL + ROOF, STERN_OUT + 0.14), 'dark')
    for x in (-2.75, 2.75):
        box(f'stern_lamp_{x:+.2f}', (x - 0.18, 6.2, STERN_OUT), (x + 0.18, 6.5, STERN_OUT + 0.1), 'accent')
        box(f'stern_step_{x:+.2f}', (x - 0.35, LOWER - SLAB - 0.25, STERN_OUT - 0.3), (x + 0.35, LOWER - SLAB, STERN_OUT + 0.25), 'dark')
    for i in range(7):
        x0 = -OPEN_HW - 0.18 + i * (2 * OPEN_HW + 0.36) / 7
        box(f'stern_hazard_{i}', (x0, OPEN_TOP + 0.25, STERN_OUT), (x0 + (2 * OPEN_HW + 0.36) / 7, OPEN_TOP + 0.5, STERN_OUT + 0.03), 'accent' if i % 2 == 0 else 'dark')
    # Top aft edge: a chamfered bumper under the engine block overhang.
    prism('stern_top_chamfer', [(CEIL + ROOF - 0.6, STERN_OUT), (CEIL + ROOF, STERN_OUT), (CEIL + ROOF, STERN_OUT + 0.35)], 'x', -W - T - 0.17, W + T + 0.17, 'hull', group='roof')

    # ---- nacelles on pylons (octagonal prisms), exhaust rings at the stern
    NX, NY, NR = 10.0, 5.2, 1.75
    NZ = (6.0, 15.2)
    for s in (-1, 1):
        tag = 'p' if s < 0 else 's'
        oc = [(s * NX + NR * math.cos(math.radians(22.5 + 45 * i)), NY + NR * math.sin(math.radians(22.5 + 45 * i))) for i in range(8)]
        prism(f'nacelle_{tag}', oc, 'z', NZ[0], NZ[1], 'hull')
        nose = [(s * NX + 0.6 * (x - s * NX), NY + 0.6 * (y - NY)) for x, y in oc]
        vs = [(x, y, NZ[0] - 1.3) for x, y in nose] + [(x, y, NZ[0]) for x, y in oc]
        fs = [tuple(reversed(range(8)))] + [(i, (i + 1) % 8, (i + 1) % 8 + 8, i + 8) for i in range(8)]
        mesh(f'nacelle_{tag}_intake', vs, fs, 'hull')
        intake = [(s * NX + 0.45 * (x - s * NX), NY + 0.45 * (y - NY)) for x, y in oc]
        prism(f'nacelle_{tag}_intake_grille', intake, 'z', NZ[0] - 1.36, NZ[0] - 1.25, 'dark')
        ring = [(s * NX + 1.1 * (x - s * NX), NY + 1.1 * (y - NY)) for x, y in oc]
        for z in (NZ[0] + 0.6, NZ[1] - 1.0):
            prism(f'nacelle_{tag}_collar_{z:.0f}', ring, 'z', z, z + 0.4, 'dark')
        inner = [(s * NX + 0.72 * (x - s * NX), NY + 0.72 * (y - NY)) for x, y in oc]
        prism(f'nacelle_{tag}_nozzle', inner, 'z', NZ[1], NZ[1] + 0.45, 'dark')
        glow = [(s * NX + 0.52 * (x - s * NX), NY + 0.52 * (y - NY)) for x, y in oc]
        prism(f'nacelle_{tag}_glow', glow, 'z', NZ[1] + 0.4, NZ[1] + 0.47, 'accent')
        for k in range(6):
            z = 8.4 + k * 0.6
            box(f'nacelle_{tag}_vent_{k}', (s * NX - 0.75, NY + NR - 0.05, z - 0.1), (s * NX + 0.75, NY + NR + 0.12, z + 0.1), 'dark')
        lo, hi = sorted((s * (WING_X - 0.2), s * (NX - NR * 0.8)))
        box(f'pylon_{tag}_upper', (lo, NY + 0.4, 8.0), (hi, NY + 1.0, 12.5), 'dark')
        box(f'pylon_{tag}_lower', (lo, NY - 1.0, 8.5), (hi, NY - 0.5, 11.5), 'dark')
        px = s * (NX + NR * 0.93)
        lo, hi = sorted((px, px + s * 0.05))
        box(f'nacelle_{tag}_patch', (lo, NY - 0.6, 7.6 if s > 0 else 10.6), (hi, NY + 0.4, 9.6 if s > 0 else 12.4), 'repair')
        box(f'nacelle_{tag}_stripe', (lo, NY + 0.55, NZ[0] + 1.2), (hi, NY + 0.75, NZ[1] - 1.2), 'accent')
    # Starboard: a lashed-on spare tank, the kind of fix a working crew adds.
    prism('spare_tank', [(NX + 1.5 + 0.5 * math.cos(math.radians(45 * i)), 3.35 + 0.5 * math.sin(math.radians(45 * i))) for i in range(8)], 'z', 8.0, 12.0, 'repair')
    for z in (8.6, 11.4):
        box(f'tank_strap_{z:.1f}', (NX + 0.85, 2.7, z - 0.1), (NX + 2.1, 4.0, z + 0.1), 'dark')

    # ---- blind portholes of the closed crew and lab rooms (starboard wing): dark panes in yellow frames
    for z in (-6.2, -4.8, 0.8):
        box(f'porthole_frame_{z:+.1f}', (WING_X, MAIN + 0.95, z - 0.55), (WING_X + 0.05, MAIN + 1.95, z + 0.55), 'accent')
        box(f'porthole_pane_{z:+.1f}', (WING_X + 0.05, MAIN + 1.05, z - 0.45), (WING_X + 0.07, MAIN + 1.85, z + 0.45), 'dark')

    # ---- repair panels on the wings and hull (mismatched colour)
    box('patch_wing_s_1', (WING_X, MAIN + 0.7, -2.0), (WING_X + 0.03, MAIN + 2.1, 0.6), 'repair')
    box('patch_wing_p_1', (-WING_X - 0.03, MAIN + 0.9, 3.0), (-WING_X, MAIN + 2.4, 4.6), 'repair')
    box('patch_stern', (-3.6, 4.9, STERN_OUT), (-2.0, 6.3, STERN_OUT + 0.03), 'repair')

    # ---- inactive airlock shell on the port wing: a stub with a closed hatch and hazard stripes
    az = (4.0, 6.2)
    box('airlock_shell', (-WING_X - 0.9, MAIN - SLAB - 0.3, az[0]), (-WING_X, CEIL + 0.1, az[1]), 'hull')
    box('airlock_hatch', (-WING_X - 0.93, MAIN, az[0] + 0.35), (-WING_X - 0.9, MAIN + 2.2, az[1] - 0.35), 'dark')
    for i in range(5):
        y = MAIN + 0.15 + i * 0.45
        box(f'airlock_hazard_{i}', (-WING_X - 0.95, y, az[0] + 0.35), (-WING_X - 0.93, y + 0.2, az[1] - 0.35), 'accent')
    box('airlock_roof', (-WING_X - 1.0, CEIL + 0.1, az[0] - 0.1), (-WING_X, CEIL + 0.35, az[1] + 0.1), 'dark')

    # ---- landing feet: struts down to pads on the support plane (y 0)
    for x, z in FEET:
        tag = ('fwd' if z < 0 else 'aft') + '_' + ('p' if x < 0 else 's')
        top = 3.5 if z < 0 else 3.0
        box(f'foot_{tag}', (x - 0.45, 0.0, z - 0.45), (x + 0.45, 0.25, z + 0.45), 'dark', 'foot')
        box(f'foot_{tag}_strut', (x - 0.2, 0.25, z - 0.2), (x + 0.2, top, z + 0.2), 'rib', 'foot' if False else None)
        box(f'foot_{tag}_sleeve', (x - 0.32, top - 1.2, z - 0.32), (x + 0.32, top + 0.3, z + 0.32), 'hull')
        box(f'foot_{tag}_pad_top', (x - 0.35, 0.25, z - 0.35), (x + 0.35, 0.4, z + 0.35), 'accent')
    for x, z in FEET:
        tag = ('fwd' if z < 0 else 'aft') + '_' + ('p' if x < 0 else 's')
        top = 3.5 if z < 0 else 3.0
        # One collider per foot from the ground to the strut top (the strut itself is thin, a box is enough).
        for p in PARTS:
            if p['name'] == f'foot_{tag}':
                p['kind'] = 'foot'
        box(f'foot_{tag}_column', (x - 0.2, 0.25, z - 0.2), (x + 0.2, top, z + 0.2), 'rib', 'wall', draw=False)


VOL_DROP = 0.3   # contract: a volume starts 0.3 m under its floor top (the walker enters with its feet 0.2 m inside)


def volumes():
    W, D = HW, VOL_DROP
    return [
        {"name": "lower_deck", "min": [-W, LOWER - D, LOWER_FWD], "max": [W, MAIN - SLAB, STERN_OUT]},
        {"name": "cargo_bay", "min": [-W, LOWER - D, BULK + 0.1], "max": [W, CEIL, STERN_OUT]},
        {"name": "main_deck", "min": [-W, MAIN - D, BOW], "max": [W, CEIL, MAIN_AFT]},
        {"name": "mess", "min": [MESS_X, MAIN - D, MESS[0]], "max": [-W, CEIL, MESS[1]]},
    ]


def ramp_lowered_deg():
    return math.degrees(math.asin(LOWER / RAMP_LEN))


def anchors():
    rise, run, ang = stair_geometry()
    sx = (STAIR_X[0] + STAIR_X[1]) / 2
    return {
        "player_start": {"at": [7.0, 0.0, 31.0], "forward": [-0.196, 0.0, -0.981]},
        "case_small": {"at": [2.6, 0.0, 22.5], "forward": [0.0, 0.0, -1.0]},
        "case_medium": {"at": [-2.8, 0.0, 22.5], "forward": [0.0, 0.0, -1.0]},
        "seat": {"at": [0.0, MAIN, -11.8], "forward": [0.0, 0.0, -1.0]},
        "seat_stand": {"at": [0.0, MAIN, -10.6], "forward": [0.0, 0.0, -1.0]},
        # Seated pilot eye (#378): 1.35 m over the deck, 5 cm ahead of the seat point (helm.rs reads it).
        "pilot_eye": {"at": [0.0, MAIN + 1.35, -11.85], "forward": [0.0, 0.0, -1.0]},
        "ramp_hinge": {"at": [0.0, LOWER, STERN_OUT], "forward": [0.0, 0.0, 1.0], "size": [RAMP_W, RAMP_LEN, RAMP_TH]},
        "ramp_lowered_deg": {"at": [round(ramp_lowered_deg(), 3), 0.0, 0.0]},
        # On the stern plating between the ribs at x 2.3 and 3.2, beside the opening and clear of the
        # leaf's sweep (x +-1.45); `at` is the panel face (0.12 m off the plating), chest high from the
        # ground (#376: replaces the ground post).
        "ramp_control_outside": {"at": [2.75, 1.5, STERN_OUT + 0.12], "forward": [0.0, 0.0, 1.0]},
        "ramp_control_inside": {"at": [2.4, LOWER + 1.2, STERN - 0.15], "forward": [0.0, 0.0, -1.0]},
        "door_service": {"at": [0.0, LOWER, BULK], "forward": [0.0, 0.0, 1.0], "size": [DOOR_W, DOOR_H, 0.12]},
        "clamp": {"at": [-2.6, LOWER, 9.0], "forward": [1.0, 0.0, 0.0]},
        "window_mess": {"at": [MESS_X - 0.125, MAIN + 1.55, -5.5], "forward": [-1.0, 0.0, 0.0], "size": [4.0, 1.4, 0.0]},
        "window_bridge": {"at": [0.0, (MAIN + 0.25 + CEIL - 0.30) / 2, BOW - 0.125], "forward": [0.0, 0.0, -1.0], "size": [2 * NOSE_HW, round(CEIL - 0.30 - MAIN - 0.25, 3), 0.0]},
        "stair_foot": {"at": [round(sx, 3), LOWER, STAIR_FOOT + 0.8], "forward": [0.0, 0.0, -1.0]},
        "stair_top": {"at": [round(sx, 3), MAIN, MAIN_AFT - 0.8], "forward": [0.0, 0.0, -1.0]},
        "mess": {"at": [-5.0, MAIN, -5.5], "forward": [-1.0, 0.0, 0.0]},
        "reactor_service": {"at": [0.0, LOWER, 2.5], "forward": [0.0, 0.0, -1.0]},
        **machine_anchors(),
        "cargo_bay": {"at": [0.0, LOWER, 9.0], "forward": [0.0, 0.0, -1.0]},
        # Extra anchors for the dressing and mechanism lanes (closed placeholder doors, portal, handholds).
        "bridge_portal": {"at": [0.0, MAIN, BRIDGE_AFT - 0.1], "forward": [0.0, 0.0, -1.0], "size": [2 * PORTAL_HW, PORTAL_H, 0.2]},
        "door_crew": {"at": [HW, MAIN, -5.5], "forward": [-1.0, 0.0, 0.0], "size": [1.5, DOOR_H, 0.04]},
        "door_lab": {"at": [HW, MAIN, 0.8], "forward": [-1.0, 0.0, 0.0], "size": [1.5, DOOR_H, 0.04]},
        "door_equipment": {"at": [-HW, MAIN, 0.8], "forward": [1.0, 0.0, 0.0], "size": [1.5, DOOR_H, 0.04]},
        "airlock_inactive": {"at": [-WING_X - 0.9, MAIN, 5.1], "forward": [-1.0, 0.0, 0.0], "size": [1.5, 2.2, 0.0]},
        "handhold_stair": {"at": [RAIL_X[1], round(stair_top_y((MAIN_AFT + STAIR_FOOT) / 2) + 1.0, 3), (MAIN_AFT + STAIR_FOOT) / 2], "forward": [0.0, round(-math.sin(ang), 4), round(math.cos(ang), 4)], "size": [0.0, 0.0, round(math.hypot(rise, run), 3)]},
    }


SLOT_MOUTH = 0.30                 # from a slot's seat along its axis to the mouth one aims at
# What one aims at on each control: (model anchor, grip in the model's glTF frame, standing spot, the
# control's own colliders, which may cover it). controls.py checks the grips against its meshes.
AIMS = {
    'start_lever_grip': ('start_stand', (0.33, 1.424, -0.032), 'start_stand_use', ()),
    'toggle_boot_1': ('start_stand', (-0.11, 1.047, 0.242), 'start_stand_use', ()),
    'toggle_boot_2': ('start_stand', (0.02, 1.047, 0.242), 'start_stand_use', ()),
    'toggle_boot_3': ('start_stand', (0.15, 1.047, 0.242), 'start_stand_use', ()),
    'scram_button': ('scram', (0.0, 1.17, 0.0), 'scram_use', ()),
    'pump_lever_grip': ('coolant_pump', (0.27, 1.044, 0.381), 'coolant_pump_use', ()),
    'junction_box_1_toggle_1': ('junction_box_1', (-0.24, 0.538, 0.323), 'junction_box_1_use', ()),
    'junction_box_1_toggle_2': ('junction_box_1', (0.24, 0.538, 0.323), 'junction_box_1_use', ()),
    'extinguisher_grip': ('extinguisher', (-0.075, 1.43, 0.0), 'extinguisher_use', ()),
    'wrench_hook': (None, WRENCH_AT, 'wrench_hook_use', ()),      # no model: the point itself
}

# Anchors on a machine (its origin, or a point to aim at), not places to stand.
MACHINE_ANCHORS = ('reactor', 'start_stand', 'scram', 'coolant_pump', 'junction_box_1', 'extinguisher', 'extinguisher_hook', 'canister_1', 'canister_2', *AIMS)


def machine_anchors():
    def a(at, forward=(0.0, 0.0, 1.0)):
        return {"at": [round(v, 4) for v in at], "forward": [round(v, 4) for v in forward]}

    canister = polar(1.7, sum(SLOT_DEG) / 2)
    out = {
        "reactor": a(REACTOR_AT),
        "start_stand": a(START_STAND_AT),
        "start_stand_use": a((START_STAND_AT[0], LOWER, 2.35), (0.0, 0.0, -1.0)),
        "scram": a(SCRAM_AT),
        "scram_use": a((SCRAM_AT[0], LOWER, 2.9), (0.0, 0.0, -1.0)),
        "coolant_pump": a(PUMP_AT),
        "coolant_pump_use": a((PUMP_AT[0], LOWER, -0.1), (0.0, 0.0, -1.0)),
        "junction_box_1": a(JB_AT),
        "junction_box_1_use": a((JB_AT[0], LOWER, 5.2), (0.0, 0.0, -1.0)),
        "extinguisher": a(EXT_AT, (-1.0, 0.0, 0.0)),
        "extinguisher_use": a((0.1, LOWER, EXT_AT[2] + 0.4), (1.0, 0.0, 0.0)),
        "extinguisher_hook": a(EXT_HOOK, (-1.0, 0.0, 0.0)),
        "wrench_hook_use": a((0.45, LOWER, WRENCH_AT[2]), (1.0, 0.0, 0.0)),
        "canister_use": a(canister, (-math.sin(math.radians(60.0)), 0.0, -math.cos(math.radians(60.0)))),
    }
    for i, deg in enumerate(SLOT_DEG, start=1):
        reach = SLOT_MOUTH * math.sin(math.radians(SLOT_TILT))
        rise = SLOT_MOUTH * math.cos(math.radians(SLOT_TILT))
        out[f"canister_{i}"] = a(polar(SLOT_R + reach, deg, SLOT_Y + rise), (math.sin(math.radians(deg)), 0.0, math.cos(math.radians(deg))))
    # The aim points: `forward` is level, toward whoever stands on the matching spot.
    for name, (model, grip, use, _) in AIMS.items():
        base = out[model]["at"] if model else (0.0, 0.0, 0.0)
        at = [base[i] + grip[i] for i in range(3)]
        to = (out[use]["at"][0] - at[0], out[use]["at"][2] - at[2])
        n = math.hypot(*to)
        out[name] = a(at, (to[0] / n, 0.0, to[1] / n))
    return out


def collider_boxes():
    out = []
    for p in PARTS:
        if p.get('kind') and 'size' in p:
            colour = p['mat'] if p['mat'] in ('hull', 'inner', 'floor', 'glass', 'accent', 'dark') else COLOUR.get(p['mat'], 'inner')
            d = {"name": p['name'], "centre": [round(v, 4) for v in p['centre']], "size": [round(v, 4) for v in p['size']],
                 "kind": p['kind'], "colour": colour, "draw": False}
            if p['rot'] != IDQ:
                d["rot"] = [round(v, 6) for v in p['rot']]
            out.append(d)
    return out


def manifest():
    build()
    return {
        "_comment": "Starter-ship trial geometry (#365). Written by art/starter_ship/hull.py (Blender, #366). Format: content/ship/starter_trial/README.md. Do not edit by hand.",
        "version": 1,
        "source": "blender",
        "main_deck": MAIN,
        "lower_deck": LOWER,
        "model": {"path": "ship/starter_trial/hull.glb", "offset": [0.0, MAIN, 0.0], "turn_y_deg": 90},
        "boxes": collider_boxes(),
        "volumes": [{"name": v["name"], "min": [round(a, 4) for a in v["min"]], "max": [round(a, 4) for a in v["max"]]} for v in volumes()],
        "anchors": {k: {f: ([round(c, 4) for c in v] if isinstance(v, list) else v) for f, v in a.items()} for k, a in anchors().items()},
    }
