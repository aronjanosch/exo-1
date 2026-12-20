# Starting ship: walk study (#355, design proof for #266)

Measured with `art/ship/study_walk.py` on the committed `content/ship/starting-ship-study.glb`. Nothing in the hull, mass, flight, roles or `content/` changed. Renders are outside the repo (paths at the end). Rebuild and run:

```sh
blender -b -P art/ship/study_walk.py -- --stage rebuild --out <scratch>
blender -b -P art/ship/study_walk.py -- --stage walk --layout study --out <scratch> --renders <dir> --render
blender -b -P art/ship/study_walk.py -- --stage walk --layout alt   --out <scratch> --renders <dir> --render
```

## 1. Export against script, study against flying cabin

- The script rebuilt headless matches the committed `.glb`: same extent (x -16.46..14.70, y -12.07..13.44, z -4.04..5.79 m; 31.16 x 25.51 x 9.83), 27 054 against 27 061 vertices at 1 cm, 95/102 differing (rounding at the cm boundary). The `.glb` has 507 nodes, no node transforms, scale 1: one unit is one metre. `FOOT = 1.2` (plan stretch) is in the export.
- Axes: Blender bow +X, up +Z becomes glTF bow +X, up +Y, Blender +Y becomes glTF -Z. The flying cabin has its bow at -Z (front window at z -4.15), so the study is turned 90 degrees against it. `ship_showcase.rs` spawns the study at 30 m east, turn 0, lifts the root until the lowest vertex (skid, z -4.045) is 0.05 m above the terrain, and builds one trimesh of every mesh in the file (glass and the closed airlock door included).
- Floor heights (model z, terrain at -4.095): main deck 0.00 (all deck rooms), reactor level: cargo bay and ramp bay -2.90, tread -2.725, hall -2.55, plinth top -2.25. Deck is 4.1 m above the terrain, ceiling 2.8 m (3.4 m in the turret/lab/weapons centre, 3.8 m engine), reactor level 2.67 m (cargo) and 2.32 m (hall).
- Doors (ray scan at 0.95 m): 12 doors, all 2.2 m high. Declared 1.44 to 1.80 m, measured clear 1.51 to 1.56 m for the normal ones, 1.32 m `STORAGE 01/TURRET`, 1.15 m `STORAGE 02/LAB`. Cargo doorway 2.88 m wide (2.54 m measured at the jambs), 2.3 m high.
- Aft ramp: plate 2.88 m wide, 3.18 m long, 20.2 degrees, hinge at the cargo floor (-2.90). Its lowest walkable point stands 0.15 m above a flat terrain (risk, see 4).
- Collision gaps: a downward probe grid (0.25 m) found a floor in every room except the ladder opening in the turret deck (1.68 x 1.68 m, 42 probes, 2.9 m drop to the cargo bay) and 7 bridge rim probes at the chamfered corners that stay unexplained (probably wall footprint, no hole seen in the renders). The outer door of the airlock is part of the export (`Airlock outer door`), so the airlock is a closed chamber for a walker, not an exit to the ground.
- Flying cabin (`ship.rs`, read only): floor top y 0.30, inner x +-2.0 (4.0 m wide), z -4..4 (8 m, 32 m2), clear height 2.6 m (0.30 to 2.90, same as `cabin_contains`), ramp wedge 3.0 m wide to z 6.6 and y -0.5 (17.1 degrees), seat (0, 0.6, -3). The study deck is 363 m2: eleven times the cabin, with a 31 m length. A study ship replaces the cabin, it does not extend it.
- Walker (`content/tuning/walker.json`, `walker.rs`): capsule radius 0.35 m, height 1.8 m, eye 1.7 m, walk 5.0 m/s, floor angle 50 degrees. Held case (`grab.rs`, `hold_gap` 0.5): centre 0.5 + s/2 ahead of the body axis, top at eye height. There is no ladder code anywhere in `crates/`.

## 2. Routes (study, grid 0.1 m, case 0.5 m and 1.0 m, walk 5.0 m/s)

Ladder is an assumption: 0.8 m/s plus 1 s to grab on (TODO(initiator): the game has no ladder; this is the cost the study would need). Free hands means a person walking; a ladder needs both hands.

| Route | Hands | Length | Time | Narrowest feature (clear width) | Two pass? | Single points |
|---|---|---|---|---|---|---|
| R1a pad -> cargo C1, 0.5 m case | 2 | 10.2 m | 2.0 s | cargo doorway 2.54 m | yes | none |
| R1b pad -> cargo C2, 1.0 m case | 2 | 10.2 m | 2.0 s | cargo doorway 2.54 m (case needs 1.0) | yes, 2.54 >= 1.7 | none; swept case box clear at every pose |
| R2 cargo -> bridge (helm) | 0 | 22.8 m (2.9 m ladder) | 8.6 s | ladder top 1.5 m, doors LAB/TURRET and LAB/BRIDGE 1.74 m | no: ladder is single file | the ladder |
| R3 helm -> reactor service | 0 | 24.4 m (2.9 m ladder) | 8.9 s | same | no | the ladder, top and foot |
| R4 reactor service -> exit (ramp head) | 0 | 10.1 m | 2.0 s | reactor plinth gap 1.9 m | yes | none |
| R5 pump service -> exit | 0 | 11.4 m | 2.3 s | cargo doorway 2.54 m | yes | none |

- With a case in the hands R2 and R3 do not exist: the only link between the lower level (ramp, cargo, reactor, pump) and the deck (turret, bridge) is the ladder, so no case reaches the bridge level. The planner confirms: no route from C1 to the helm with hands full.
- Everything a delivery needs below the ladder (pad, ramp, cargo bay, reactor, pump, exit) is on one level and short: 10 to 11 m, 2 s.
- Round trip helm to cargo is 23 m and about 9 s each way, 4.6 s of it on the ladder.
- Risers: the ramp foot (0.18 m) and the hall tread (two risers of 0.175 m, measured up to 0.19 m) exceed what a capsule rides over without step-up: r(1 - cos 50 degrees) = 0.125 m, and `walker_core` has no step-up. TODO(initiator): try in play before trusting R1, R4 and R5.
- Visibility (seated eye 1.2 m above the bridge deck, a blockout helm desk 0.6 m high 0.9 m ahead, glass not counted as blocking): 83 % of a 100 x 45 degree fan is open; the steepest unblocked look-down is 21 degrees, so the terrain is visible from 13.8 m ahead of the eye (eye 5.3 m above the ground).

## 3. Clean-sheet alternative (simple boxes, same measurement code)

One deck, no ladder: aft ramp and hatch, cargo bay (6 x 7 m), a 2 m spine and a reactor room (with pump) and a crew room beside it, three doors (1.8 m centre, 1.6 m sides) at each of the two bulkheads, bridge at the bow with the seat 1.7 m behind the glass, floor 1.1 m above ground. Deck 145 m2, length 23 m. Doors 2.2 m high, ceiling 2.8 m, as in the study. It is a blockout, not a proposal for a hull: the numbers come from my own layout and prove only that the measurement agrees with the picture.

| Route | Hands | Length | Time | Narrowest feature | Two pass? | Single points |
|---|---|---|---|---|---|---|
| R1a pad -> C1, 0.5 m | 2 | 9.5 m | 1.9 s | aft ramp 2.9 m | yes | none |
| R1b pad -> C2, 1.0 m | 2 | 9.6 m | 1.9 s | aft ramp 2.9 m | yes | none |
| R2 cargo -> helm | 0 | 17.1 m | 3.4 s | bulkhead door 1.74 m | yes | none (three parallel routes) |
| R3 helm -> reactor | 0 | 10.5 m | 2.1 s | bridge door 1.62 m | yes | none |
| R4 reactor -> exit | 0 | 9.8 m | 2.0 s | cargo door 1.82 m | yes | none |
| R5 pump -> exit | 0 | 13.0 m | 2.6 s | cargo door 1.82 m | yes | none |

Seated look-down is the same 21 degrees (the helm desk decides it in both); the ground becomes visible from 6.0 m ahead (eye 2.3 m above the ground).

## 4. Recommendation

1. **Keep** the study for the delivery loop from pad to cargo to reactor to exit: short, wide (doorways 2.5 m and more, a 1.0 m case fits with room), one level, nothing blocks it except a case or person standing in the bay (and then the bay is wide enough to pass).
2. **Change** the vertical link before the study carries crew play: the single ladder is the only route between the cargo/reactor level and the bridge, it takes one person with free hands, and the game has no ladder. A stair or ramp wide enough for two (and for a case) in the cargo bay, or the helm and the cargo bay on one level, fixes R2 and R3 (23 m, 9 s now). A second link removes the single point.
3. **Check in play**, before anything else: the 0.175 to 0.19 m risers (ramp foot, hall tread) against the capsule, and where the exit is: the airlock door in the file is solid, so the exit is the aft ramp. The study's helm needs the desk and glass to be judged by eye; the look-down is limited by the helm desk in both layouts.
4. **Trade-off of the clean sheet**: 4 s instead of 9 s from helm to cargo, no single point, no ladder; but it drops the stepped silhouette and the deck stack the initiator picked in revision 4, and its numbers are those of my own boxes. Prefer the study with a stair over the alt unless the hull is replaced anyway; if it is, start from the spine layout.
5. Unrelated to this study: the study is 11 times the flying cabin's floor and its bow points to +X where the cabin's points to -Z. Replacing one by the other needs a rotation and a new restraint pose (cabin-frame floor top y 0.3 in the contract is the cabin's).

## 5. Limits

Grid 0.1 m (widths +-0.1 m); doors by ray scan, routes by grid clearance. Thin props (ladder rungs, rails) are not floors. The ladder is a link, not a measurement. Cases and the crew are not obstacles for each other. Walk times are `walk_speed` 5.0 m/s, a spike value.

## Renders

The helm screen blockout is overexposed in the helm views (white block over the desk); judge the frame and the glass posts, not the exposure.

`/tmp/claude-99/s/265890029845/scratchpad/r349/ship-study/renders/`: `study_plan_deck.png`, `study_plan_reactor_level.png`, `study_helm_level.png`, `study_helm_down25.png`, `study_apron_approach.png`, `study_carried_case_cargo_doorway.png` and `alt_*` for the same views (one plan). Identical camera: 20 mm on a 36 mm sensor, 960 x 540, 32 samples; the plans are orthographic at 40 m across.
