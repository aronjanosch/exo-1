# Starter-ship trial assets (#365)

Opt-in only: `cargo dev --trial=starter_ship`. A normal start never loads anything here.

## Ship body frame

Every position in this folder is in the **ship body frame**, the frame of the ship's Avian body:

- x starboard, y up, z aft; the bow looks along **-z** (the game's forward).
- Metres, scale 1.
- Origin on the **support plane** (the bottom of the landing feet) under the main-deck centre.
- Main-deck floor top y = `main_deck` (4.10), lower-deck floor top y = `lower_deck` (1.20).

Blender models are built with bow +X, up +Z, origin at the main-deck centre (study convention,
`art/ship/starting_ship.py`). glTF export turns that into bow +X, up +Y. Bevy places a model
with `model.offset` and `model.turn_y_deg` from the manifest, once, on the ship entity's child:
ship = RotY(turn_y_deg) * glTF + offset, i.e. turn 90 and offset (0, 4.10, 0) for the study
convention. Nothing else turns or moves a model.

## geometry.json

Written by a script, never by hand: `art/starter_ship/proxy_geometry.py` (boxes, fallback) or
`art/starter_ship/hull.py` (Blender, #366). One owner: the #366 lane.

| Key | Meaning |
|---|---|
| `version` | 1 |
| `source` | `proxy` or `blender` |
| `main_deck`, `lower_deck` | floor tops, m |
| `model` | `null`, or `{ "path": "ship/starter_trial/hull.glb", "offset": [x,y,z], "turn_y_deg": 90 }` (asset path relative to `content/`) |
| `boxes[]` | colliders: `name`, `centre` [x,y,z], `size` [x,y,z] full extents, optional `rot` quaternion [x,y,z,w], `kind`, `colour`, `draw` |
| `volumes[]` | cabin membership boxes: `name`, `min`, `max` (axis-aligned, ship frame); a point is inside the cabin when it is in any of them. The walker's feet enter at 0.2 m inside a volume and leave at 0.3 m outside, so each volume's `min.y` lies **0.3 m below its floor top**, and the stern face sits on the ramp hinge line |
| `anchors{}` | named spots: `at` [x,y,z], optional `forward` (unit, ship frame), optional `size` |

`kind`: `floor` (walkable, may carry crates), `stair` (walkable slope, continuous top face, no
treads in the collider), `wall`, `roof`, `rail`, `glass` (collides like a wall, drawn see-through),
`foot` (landing foot, touches the ground), `furniture`. `draw: true` draws the box in proxy mode;
with a `model` the boxes are colliders only. `colour`: `hull`, `inner`, `floor`, `glass`, `accent`, `dark`.

Moving parts (ramp leaf, service door leaf) are **not** in `boxes`: the mechanism code (#368)
spawns them from their anchors.

### Anchors (names are the contract; positions may move)

| Name | at | forward | size |
|---|---|---|---|
| `player_start` | on the ground (y 0 = terrain under it) | view direction | |
| `case_small`, `case_medium` | apron spots for the two cases (ground) | | |
| `seat` | pilot seat, floor point under the seat | view direction | |
| `seat_stand` | where the pilot stands after F | | |
| `pilot_eye` | optional: the seated pilot's eye (#378); without it the eye sits `helm.rs` EYE_ABOVE_DECK over the seat | view direction | |
| `ramp_hinge` | hinge line centre (lower-deck floor top at the stern) | outward (aft) | [width, length, thickness] |
| `ramp_lowered_deg` | `at[0]`: leaf angle below horizontal when lowered | | |
| `ramp_control_outside`, `ramp_control_inside` | control panel face centres (outside: on the stern plating beside the opening, clear of the leaf) | facing | |
| `door_service` | doorway bottom centre (cargo bay to reactor service) | normal, aft | [width, height, thickness] |
| `clamp` | the #371 one-case clamp's floor point; not mounted since #382 (deck rails, `rails.json`) | case front | |
| `window_mess`, `window_bridge` | glass centre | outward | [width, height, 0] |
| `stair_foot`, `stair_top`, `mess`, `reactor_service`, `cargo_bay` | route waypoints on the floor (`reactor_service`: aft of the reactor) | walking direction | |

### Machine anchors (#393)

For a machine, `at` is its model's **origin** and `forward` is its front (glTF +Z of the model), so the
model is placed with a yaw onto `forward` and nothing else. The `_use` spots are where a player stands:
on a floor, free for a walker (hull.py checks them), `forward` toward the machine.

| Name | at | forward | Model |
|---|---|---|---|
| `reactor` | floor point under the axis | aft | `reactor.glb` |
| `start_stand`, `start_stand_use` | floor point of the stand | aft | `start_stand.glb` |
| `scram`, `scram_use` | floor point of the pedestal | aft | `scram.glb` |
| `coolant_pump`, `coolant_pump_use` | floor point of the pump block | aft | `coolant_pump.glb` |
| `junction_box_1`, `junction_box_1_use` | on the bulkhead's cargo face, at floor height under the centre | aft | `junction_box_1.glb` |
| `extinguisher` | floor point under the bottle (part of `interior.glb`) | port | |
| `canister_1`, `canister_2`, `canister_use` | a slot's **mouth** (where one aims), outside every collider; the seat is node `slot_1`, `slot_2` | horizontal way out of the slot | in `reactor.glb` |

### Aim points

Where a player looks to use a control: `at` is the grip in its rest pose, `forward` is level, toward
the matching spot. hull.py checks each is outside all colliders and in sight from eye height 1.65 on
that spot, within 2.2 m (the canister mouths too).

| Name | Grip | Spot |
|---|---|---|
| `start_lever_grip`, `toggle_boot_1..3` | `start_stand.glb` | `start_stand_use` |
| `scram_button` | `scram.glb`, under the closed `cover_scram` | `scram_use` |
| `pump_lever_grip` | `coolant_pump.glb` | `coolant_pump_use` |
| `junction_box_1_toggle_1`, `junction_box_1_toggle_2` | `junction_box_1.glb` | `junction_box_1_use` |
| `extinguisher_grip` | the bottle's handle, `interior.glb` | `extinguisher_use` |

## Other files

| File | Owner | Content |
|---|---|---|
| `hull.glb` | #366 | structure, glass, static hull |
| `ramp.glb`, `door.glb` | #368 | moving leaves, origin on their hinge |
| `ramp_control.glb` | #376 | outside ramp panel on the stern plating, origin on the panel face centre, face aft |
| `helm.glb` | #369 | pilot chair, console, grab rail |
| `interior.glb` | #370 | dressing, lamps, signs |
| `interior_colliders.json` | #370 | furniture colliders, same `boxes[]` format |
| `reactor.glb` | #393 | the reactor, from `art/starter_ship/reactor.py` |
| `start_stand.glb`, `scram.glb`, `coolant_pump.glb`, `junction_box_1.glb` | #393 | the controls, from `art/starter_ship/controls.py` |
| `rails.json`, `rail_spot.glb` | #382 | deck rails: restraint spots (`id`, floor point `centre`, footprint `half` x/z), and the model placed on each spot (flush rails, marks, post with the node `latch`), both from `art/starter_ship/rails.py` |
| `clamp.glb` | #371 | the one-case clamp study; kept, no longer mounted in the trial |

## Service space (#393, greybox)

**The game does not spawn `reactor.glb` or the control models yet.** Their colliders are in
`geometry.json`, so until the loading code exists the shaft and the machine spots look empty.

An octagonal opening in the main deck (x ±1.35, z -1.15..1.55) sits over the reactor, railed all round.
The collider `shaft_catch` is an invisible lid at deck height inside the railing: the game's hull test
wants a floor under every main-deck probe, and a thrown case comes to rest there.
Power cables (`interior.glb`) run from the flange on the reactor's port shoulder through JB-1 to the
two `ENGINES` glands at the stern. The body is matte; the short bands about
every metre are `starter_int_power`, the material to light for flow.

Models: metres, front glTF +Z, origin as in the anchor table. Lamps and glows carry their own
material. Angles are glTF, about the node's own axis, from the exported rest pose.

### `reactor.glb`

Radius 1.2 m, height 5.05 m (top 2.15 m over the main deck). The rest pose is **running**; the other
states (`off`, `starting`, `hot`, `scram`) are offsets and glow colours in `reactor.py`, `STATES`.

| Node | What it does |
|---|---|
| `reactor_body` | everything static, one mesh |
| `core_glow` | the heart, a heart from all four sides; origin at its centre (scales with the prime level, may beat); material `starter_reactor_core` |
| `core_glass` | the glass column |
| `damper` | hazard collar on the glass: up y 0, `off` y -0.85, `scram` y -1.05 and tilted |
| `ring_1`, `ring_2` | tilted rings, spin about y; emitters `starter_reactor_ring_glow` |
| `vent_flap_1..3` | hinged on their local x; open x -70° |
| `vent_glow` | slots under the flaps; material `starter_reactor_vent` |
| `beacon` | lamp on the crown; material `starter_reactor_beacon` |
| `slot_1`, `slot_2` | canister sockets, local +y out of the slot; a seated canister takes the node's transform |
| `lamp_slot_1`, `lamp_slot_2` | ring round each socket, dark until lit |

The `starting` state is five levels, `starting_1..5` in `reactor.STATES`, one per prime lamp: `core_glow`
scales 0.5 to 1.0 and glows from dark blue toward the running blue (never red or orange: those mean
`hot` and `scram`), `damper` lifts from y -0.39 to -0.03, the rings tip out of level and
turn, the vent flaps open to -28°.

### Controls

Poses: `controls.POSES`. Green that shows up means "on" on all of them.

| Model | Node | Pivot axis, rest, travel |
|---|---|---|
| `start_stand.glb` | `toggle_boot_1..3` | x; rest OFF (25° toward the player), ON -50°. A green tongue comes out of the desk |
| | `lever_start` | x; rest OFF, +35° per detent to PRIME, RUN. OFF / PRIME / RUN chips left of the gate |
| | `lamp_prime_1..5` | fixed, bottom to top; own material each |
| `scram.glb` | `button_scram` | pressed: y -0.045 (the white neck disappears) |
| | `cover_scram` | x, hinge at the back; rest closed, open -110° |
| `coolant_pump.glb` | `lever_pump` | x; rest OFF (14° toward the player), ON +36° more. Its green back turns up |
| `junction_box_1.glb` | `door` | y, hinge left; rest closed, open -105° |
| | `toggle_1` | x; ENGINES. `toggle_2` and `lamp_group_2` are empties behind the taped blank plate |
| | `lamp_group_1`, `lamp_fault` | own material each |
| | `spark_point` | empty |
| | `dent`, `damage_glow` | show only while damaged (`starter_jb_spark`) |
| | `heat_glow` | child of `door`; show only while overheated, over the damage (`starter_jb_heat`) |

Overheated is `controls.OVERHEATED`: the damage, plus `heat_glow`, and `damage_glow` turns red. Damaged pose (`controls.DAMAGED`): `door` y -24°, z -13°; `lamp_fault` red; `lamp_group_1` dark.
Canister slots (`reactor.glb`): `slot_i` is the seat, `lamp_slot_i` lights when a canister sits in it.

## Lights out

Two marks stay visible without any light, both in `starter_int_glow_edge`: a strip round the STOP
pedestal (`scram.glb`, static part) and a ring round the extinguisher (in `interior.glb`).

## Materials

Every opaque, unlit surface of hull, interior, door, ramp, reactor and controls uses one material,
`starter_palette`, with its colour in the mesh (`COLOR_0`, `art/starter_ship/palette.py`). Only glass,
lamps, glows and power bands have materials of their own.

## Build and review

```sh
for s in hull interior reactor controls mechanisms; do
  extra=; case $s in hull|interior) extra=--no-renders;; esac
  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/$s.py -- --out content/ship/starter_trial $extra
done
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship --stats
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship --states --damaged
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship/controls --controls
```

`--no-fill` renders with the ship's own lights and glows only, `--dark` with self-lit marks only. `interior.py` reads the `geometry.json` that `hull.py` wrote, so keep the order. No `PROBLEM` line may print.
