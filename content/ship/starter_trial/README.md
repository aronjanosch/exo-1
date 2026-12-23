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
| `extinguisher` | floor point under the bottle's place (bracket, ring and sign are in `interior.glb`) | port | |
| `extinguisher_hook`, `wrench_hook` | box centre of the item hung there (not a floor point) | out of the wall | `extinguisher.glb`, `wrench.glb` |
| `wrench_hook_use` | floor point before the wrench board | toward the board | |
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
| `wrench_hook` | the board on the under-stair block (`interior.glb`) | `wrench_hook_use` |
| `extinguisher_grip` | the bottle's handle, `interior.glb` | `extinguisher_use` |

## Other files

| File | Owner | Content |
|---|---|---|
| `mug.glb`, `mug_holder.glb`, `coffee_machine.glb`, `coffee_machine.json` | #400 | see "The mug and the brew" |
| `hull.glb` | #366 | structure, glass, static hull |
| `ramp.glb`, `door.glb` | #368 | moving leaves, origin on their hinge |
| `ramp_control.glb` | #376 | outside ramp panel on the stern plating, origin on the panel face centre, face aft |
| `helm.glb` | #369 | pilot chair, console, grab rail |
| `interior.glb` | #370 | dressing, lamps, signs |
| `interior_colliders.json` | #370 | furniture colliders, same `boxes[]` format |
| `reactor.glb` | #393 | the reactor, from `art/starter_ship/reactor.py` |
| `start_stand.glb`, `scram.glb`, `coolant_pump.glb`, `junction_box_1.glb` | #393 | the controls, from `art/starter_ship/controls.py` |
| `extinguisher.glb` | #395 | the extinguisher as an item model, from `art/starter_ship/extinguisher.py` (after `hull.py` and `interior.py`) |
| `wrench.glb` | #395 | the wrench as an item model, from `art/starter_ship/wrench.py` (after `interior.py`) |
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
| | `spark_point` | empty in the gap above the cover: spawn sparks, smoke and fire here |
| | `dent`, `damage_glow` | show only while damaged (`starter_jb_spark`) |
| | `heat_glow` | child of `door`; show only while overheated, over the damage (`starter_jb_heat`) |
| | `scorch_box`, `scorch_door` | soot: hidden until the box has burned, then kept, also after the repair. `scorch_door` is a child of `door` |

Overheated is `controls.OVERHEATED`: the damage, plus `heat_glow`, and `damage_glow` turns red. Damaged pose (`controls.DAMAGED`): `door` y -24°, z -13°; `lamp_fault` red; `lamp_group_1` dark.
Hide every node whose name starts with `scorch_` at spawn; every other state shows or hides the nodes above.

**Wrench** (`wrench.glb`, `art/starter_ship/wrench.py`): origin at the centre of the item box's bottom
face, length along Z, jaw head toward -Z, inside `content/items/wrench.json`'s extents. It hangs on a
board on the port side of the under-stair block, outside the hold fire's patch. Anchor `wrench_hook` (`geometry.json`): `at` is the hung item's
box centre, `forward` points out of the wall; the item's +Y is `forward`, its -Z is up. The empty node
`wrench_hook` in `interior.glb` is the model's own pose (origin and rotation).

**Extinguisher** (`extinguisher.glb`, `art/starter_ship/extinguisher.py`): origin at the centre of the
item box's bottom face, +Y up, handle toward +Z, hose toward -Z, inside
`content/items/extinguisher.json`'s extents. Anchor `extinguisher_hook`: `at` is the hung item's box
centre, `forward` points out of the wall; the item stands upright with its +Z along `forward`. The
empty node `extinguisher_hook` in `interior.glb` is the model's own pose. `extinguisher_grip` stays the
aim point at the handle.

**Extinguisher lamp** (`extinguisher_lamp.glb`, `art/starter_ship/extinguisher_lamp.py`): the green "go
for the light" sign, a shape to load in place of primitive meshes. It is not in `interior.glb`. Origin at
the mount point, anchor `extinguisher` + (0, 1.95, 0), front +Z: place it there with a yaw onto the
anchor's `forward`. Its stem reaches back to the bulkhead. One node `extinguisher_lamp`, two materials;
the lens, the arrow and nothing else carry the emissive `starter_extinguisher_glow`, which the game keeps
on with the mains off and draws unlit and without fog so smoke does not dim it. The point light stays in
code.

Canister slots (`reactor.glb`): `slot_i` is the seat, `lamp_slot_i` lights when a canister sits in it.

## The mug and the brew (#400)

**The game loads none of these yet.** Until it spawns `coffee_machine.glb`, the machine in the mess stands
without its button, hopper, needle and flap. From `art/starter_ship/mug.py` and `coffee_machine.py`.

### `mug.glb` (item model)

Origin at the bottom centre, +Y up, the print (PROBABLY FINE) faces -X, the handle points -Z.
0.202 high, foot radius 0.086, handle out to z -0.157. 4 primitives; `mug_glass` (material
`starter_mug_glass`, alpha) should cast no shadow.

| Node | What the game does |
|---|---|
| `mug_body`, `mug_glass` | nothing |
| `coffee_column` | origin at its bottom (y 0.032); set `scale.y` = level `s`; it never tilts |
| `coffee_surface` | origin at the surface centre; `translation.y` = 0.065 + 0.100 `s`; rotate about its origin by the spring's tilt, **at most 25 deg** |

| Level | `s` | surface y |
|---|---|---|
| full | 1.0 | 0.165 |
| half | 0.57 | 0.122 |
| empty | hide `coffee_column` and `coffee_surface` (the dregs ring is part of the body) | |

Below `s` 0.25 the coffee is behind the printed foot, so count sips between 1.0 and 0.3.

### `mug_holder.glb`

Same frame and mount as `helm.glb` (origin at the `seat` anchor). A clamp on the port grab rail with a
gooseneck that holds the mug in the pilot's lower left view (no collider).

| Node | |
|---|---|
| `holder_body` | static |
| `mug_dock` | empty; a docked mug takes its **whole transform** (at glTF (0.80, 0.90, -0.66), yawed 41 deg: print toward the pilot) |
| `stain_1`, `stain_2`, `stain_3` | hidden at first; show one more per spill and keep the earlier ones. On the port pod's front face, grab rail, gooseneck and floor; none on the pod top (the console's left dial) |

A second player reaches the mug from beside the chair on the port side.

### `coffee_machine.glb` and `coffee_machine.json`

Ship body frame, mounted **exactly like `interior.glb`** (turn 90, offset (0, 4.10, 0)). The static
machine and its collider stay in `interior.glb` / `interior_colliders.json`. Node origins are the pivots;
in node axes +X points toward the bow, which is **out of the side face that looks into the mess** (ship
z -3.45). Button, gauge, flap, spout, tray and brewed mug are all on that side, so the benches see them. Aim
point for brewing: the button cap, ship (-5.55, 5.10, -3.60). Plunger, socket and tray (static parts in
`interior.glb`) stick out up to 0.27 m from that side; the low box
`coffee_counter` (`interior_colliders.json`) keeps walkers off them. `coffee_machine.py` checks the aim
point from a spot at (-5.55, 4.10, -4.45).

| Node | Pivot, motion |
|---|---|
| `button` | the plunger cap's underside; drops 18 cm into its socket, stays down while brewing, pops up |
| `hopper` | foot centre; crouches, jumps, shakes 11 deg |
| `hopper_lid` | child of `hopper`, hinged at its aft edge; clacks open about Z |
| `beans` | in the hopper's mouth; hidden at rest, spat out of the lid |
| `gauge_needle` | dial centre; turns about X (negative = clockwise), rest points to empty |
| `flap` | hinge line; turns about Z (positive = open), rests 12 deg ajar and never closes (3 deg at least) |
| `stream` | the spout tip; grows down by scale; hidden at rest |
| `splash` | on the tray under the spout; hidden at rest |
| `steam_1..2` | the flap's mouth; hidden at rest; material `starter_coffee_steam` |
| `steam_3` | over the hopper's mouth; hidden at rest |
| `mug_drop` | empty; where the brewed mug stands on the tray, a little crooked |

`coffee_machine.json`: `duration` 6 s; `tracks.<node>.<translation|rotation|scale>` = keys `[t, x, y, z]`,
linear between keys, **offsets from the node's rest pose** (translation added, rotation = rest *
Euler XYZ in degrees, scale multiplied); `cues[] {t, name}` for sound. Code must:

- hide the `hidden_at_rest` nodes while no brew runs (and whenever their scale is 0);
- spawn or show the mug (full) at `mug_shown_at` (4.90 s) and play the `mug_drop` track on it, relative to
  the `mug_drop` node; after the last key it stays at `mug_drop`;
- start the timeline on the button press, the same on host and guest.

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
for s in extinguisher extinguisher_lamp wrench mug coffee_machine; do       # after interior.py and helm.glb: both check against them
  nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/$s.py -- --out content/ship/starter_trial
done
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/coffee_review.py -- --renders <dir outside git>
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship --stats
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship --states --damaged
nice blender -b -t 2 --python-exit-code 1 -P art/starter_ship/service_review.py -- --renders build/starter_ship/controls --controls
```

`--no-fill` renders with the ship's own lights and glows only, `--dark` with self-lit marks only. `interior.py` reads the `geometry.json` that `hull.py` wrote, so keep the order. No `PROBLEM` line may print.
