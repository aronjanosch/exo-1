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
| `stair_foot`, `stair_top`, `mess`, `reactor_service`, `cargo_bay` | route waypoints on the floor | walking direction | |

## Other files

| File | Owner | Content |
|---|---|---|
| `hull.glb` | #366 | structure, glass, static hull |
| `ramp.glb`, `door.glb` | #368 | moving leaves, origin on their hinge |
| `ramp_control.glb` | #376 | outside ramp panel on the stern plating, origin on the panel face centre, face aft |
| `helm.glb` | #369 | pilot chair, console, grab rail |
| `cockpit_ui.glb` | #399 | the helm's moving parts, each node placed by `starter_ship/terrain_table.rs`: ship model, frame of the terrain table (the game draws the pins), height dial with its hands; from `art/starter_ship/cockpit_ui.py` |
| `interior.glb` | #370 | dressing, lamps, signs |
| `interior_colliders.json` | #370 | furniture colliders, same `boxes[]` format |
| `rails.json`, `rail_spot.glb` | #382 | deck rails: restraint spots (`id`, floor point `centre`, footprint `half` x/z), and the model placed on each spot (flush rails, marks, post with the node `latch`), both from `art/starter_ship/rails.py` |
| `clamp.glb` | #371 | the one-case clamp study; kept, no longer mounted in the trial |
