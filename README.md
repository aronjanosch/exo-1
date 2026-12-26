# EXO-1

Working title. A co-op crew game in space: friends run one walkable ship together, each in a role, through a strange galaxy, and fly and land on procedural planets, in crews of about 2-5 players. The target is version 0.1 (`docs/VISION.md` in `exo-1-concept`, [First Playable](https://github.com/aronjanosch/exo-1/issues/348) and [roadmap](https://github.com/aronjanosch/exo-1/issues/257)). Written in Rust with Bevy 0.20 and Avian 0.8 (f64 positions). Built by the initiator and a few friends; code MIT, shipped assets CC0. The repo is public for a protected `main` and not announced yet. Vision, decisions and research live in the private repo `exo-1-concept`.

Status: turning towards version 0.1 of the crew ship. Flight, planets, walking inside a flying ship, crates and LAN co-op come from the spikes and the rounds so far. The crime-empire direction (loop D, round 6 smuggling run) is gone from the code; the state before it is the tag `archive/crime-era`. What stays is reworked for the crew ship: `production_core` becomes the scientist's lab, `jobs_core` and `gameplay_core` the captain's missions. Their data still holds leftovers of that direction (courier and family job templates, givers, unlocks, texts, lab content).

## Start here

1. Clone this repo and `exo-1-concept` side by side.
2. Open this repo in your coding agent and run the skill `exo-onboarding`. It sets up your machine, installs the skills and explains the workflow.
3. Rules for agents: `AGENTS.md`. Vision, decisions and spike reports: `exo-1-concept`.

## Layout

- `crates/planet_core`: planet generator (recipe, bake, height function, chunks), no Bevy types. The bake also routes the rain over the macro grid (#72, `drainage.rs`, mapgen4 style): erosion steps, lakes in deep sinks, river beds cut where enough rain gathers; two macro channels carry the cut and the water surface, so mesh, collision, scatter and the lake and river water agree.
- `crates/flight_core`: assisted-flight ship controller and planet field, no Bevy types.
- `crates/walker_core`: first-person walker with its own move-and-slide over a `World` trait (sweep, depenetrate), no Bevy types.
- `crates/grab_core`: crates and holding them (#80, #81): the crate size table, the hold regulator (force and speed caps by mass, falloff for hands and tool, break timer, throw, shared carry) and the crate body (falls, slides, sleeps; sweeps through a `BoxWorld` trait, lives in a frame like the walker), no Bevy types.
- `crates/warp_core`: planet registry (two planets), quantum drive state machine, speed curve, path and obstruction check, no Bevy types.
- `crates/daynight_core`: time of day (#48, #104): one star per system, the direction to it turns with each static planet's spin; local hour and elevation, light keys by sun elevation, the one light's direction near and far from a planet, no Bevy types.
- `crates/net_core`: snapshot format, interpolation buffer, clock sync, datagrams, replay matrix, no Bevy types and no sockets. For items (C2): `reliable` (a reliable, ordered message channel over datagrams: sequence numbers, acks piggybacked with a bit mask, resend on timeout and on a hole, duplicates dropped, big messages in frames) and `loose` (poses of moving loose items as datagrams, and their interpolation track); both are tested under `link`'s delay, jitter and loss.
- `crates/gameplay_core`: the kernel every gameplay system builds on (domain events, shared records, conditions, notices, save envelope, progress tracks), no Bevy types. `crates/jobs_core`: jobs, templates, givers, offers, objectives and licences. `crates/production_core`: the lab (mixing, stations, recipe book, ingredients). No Bevy types.
- `crates/display_core`: display panels: widgets (label, button, bar, toggle, slider, dial, trend, list, rows and columns) as plain data, screen tiers (S, M, L) on a plate with a header, a stack layout, the pointer's hover and clicks with action ids, the camera's view ray through the cursor onto a display's quad in the world and from there to panel pixels, and the look as data (`content/ui/displays.json`: colours, fonts, strokes, world redraw rate and texture scale, from the design system "EXO-1 Ship Displays"; dev builds reload it while running), no Bevy types. Fonts in `content/fonts/` (Chakra Petch, Share Tech Mono; SIL OFL).
- `crates/item_core`: items and the path every change takes, no Bevy types: item definitions from `content/items/*.json` (built from components: collected or carried, hands, stack size, own slots, use effect, shape), containers with slot rules (from the dev-area round), the action bar (eight slots, the selected one in the hand, two hands shared with carried cargo), and the request path: a client shows its request at once and sends it to the host, which owns loose items and every inventory and answers with events; a rejected request rolls back. Messages are serde data (`wire`) for the network: C2 (`exo_app/src/items_net.rs`) sends requests and events over `net_core`'s reliable channel, the host (slot 1) owns the items, a late joiner gets the state as events, and loose items send their poses only while they move (an `Event::Rest` says where one came to rest).
- `crates/exo_app`: the game. Bevy glue: terrain LOD and water, heightfield collision ring, ship body, walker on Avian queries, render origin, camera, HUD, UDP transport, scripted scenarios.
- `art/`: Blender Python scripts, the only source of models (`blender -b -P art/props/props.py -- --out content/props` writes the scatter props as `.glb`).
- `content/`: data and the Bevy asset root (`content/props/`: props from `art/`, `content/shaders/`: terrain and water, `content/look/viewpoints.json`: the look harness's viewpoints). `content/planet/<id>.json` is one surface recipe per planet (unknown fields rejected): macro fields and shape splines, height bands, the landform budget (stamps placed by the bake), biome rows (nearest row in parameter space, with palettes, scatter multipliers and quotas), scatter (storeys, groups, clusters, masks), terrain material, sky and water, drainage (rain, river and lake thresholds, erosion), site kinds with ground edits and kits; `content/system/system.json` the planets (recipe id, seed, radius, quantum travel radii, distance) and the drive settings. `content/daynight/daynight.json` the day and night (#48, all placeholders): per planet the day length and spin axis (sun height and spawn hour follow from the axis and the star's position in `system.json`), the distances where the light slides to the star's true direction, and light archetypes with sun, night light, ambient, sky and fog by the sun's elevation. `content/cargo/crates.json` is the crate size table (edges double from row to row; hands and holders per size), `content/cargo/budget.json` the object budget per category (cap, persistence cap, timeout, distance). `content/tuning/` holds the general feel: `ground.json` (the ground rules, #92), `walker.json`, `suit.json` (every field required, unknown fields rejected) and `bindings.json` (which key feeds which action, mouse sensitivities), `grab.json` (hands, grab tool, crate friction and sleep). `camera.json` holds the chase camera (offset, pitch) and its effects (field of view and speed dust by speed, look-ahead into turns, touchdown bump). Ship-specific values live in `content/ship/<type>/`: **Kackfass-1** (`kackfass_1`) has `type.json` (ID, name, hull layout) and six `sc_*.json` flight files; see `content/ship/README.md`. All are embedded at build time; dev builds also reload them while running: save a file and the change takes effect within a quarter second (a file that does not parse is reported, the old values stay). `--tuning-dir=<dir>` watches another content-root-shaped folder (`tuning/` and `ship/kackfass_1/`).

## Run

```sh
cargo run -p exo_app                                  # play (window)
cargo dev                                             # same with Bevy dynamic linking, about 1 s rebuilds
scripts/gate                                          # the gate: cargo t at low priority, one at a time on the machine
cargo t                                               # the same without the lock: all checks in parallel with cargo-nextest, every scenario headless (dynamic linking)
cargo ts scenario_swap                                # one app test by name, dynamic like the gate
cargo t -P perf                                       # the timing test perf.rs alone, once per round on a quiet machine
cargo scenario                                        # full scenario without a window, exits non-zero on a failed check (dynamic linking)
cargo check --workspace --all-targets                 # the static build compiles (no linking, no test binaries)
cargo run -p exo_app -- --headless --scenario=full    # full scenario headless, static build
cargo run -p exo_app -- --scenario=full               # same in a window, with screenshots
cargo run -p exo_app -- --hidden --scenario=full      # invisible window, screenshots still work
```

A change needs one proof: the test or scenario that covers it, run once; the full gate runs at the end of a big round (`AGENTS.md`, "Agent loop"). It needs cargo-nextest: `mise install` in the repo root (pinned in `mise.toml`); `.config/nextest.toml` leaves `perf.rs` out of the default run. Other scenarios with dynamic linking: `cargo dev --headless --scenario=<name>`.

Use `cargo dev` and `cargo t` for daily work to share Bevy between executables. Dev and
test builds keep line tables for our own crates only; backtraces show our source locations
and other crates' function names, and inspecting local variables needs an explicit
debug-info override.
Build output lives in one store per machine (`mr-boxington`, set up by `mise install`): a new
worktree takes Bevy and the other crates from there, and everything together stays under 40 GB.
`command -v cargo` must point into mise (`mise activate` in the shell), else write
`mise exec -- cargo dev`; `mbx cache stats` shows the use. Leave `CARGO_TARGET_DIR` unset.
Release builds strip symbols for distribution.

Scenarios (`--scenario=<name>`), reports and screenshots go to `--out=<dir>` (default `target/scenario`). Only the names the dispatch in `crates/exo_app/src/scenario/mod.rs` knows:

| Name | Purpose in one sentence |
| --- | --- |
| `walk` | Walker stands still 5 s, then runs 20 s. |
| `net` | Network bot: take off, cruise, turn, brake, land, repeat (see below). |
| `foreign` | A remote ship flies through the snapshot path; the walker stands and walks beside and in it, also at 1e6 m/s. |
| `foreign_warp` | A remote ship at warp speed next to the walker; the walk must match the run without it (#16). |
| `figure` | Another player's figure in front of the walker and in the cabin; with `--menu` and a window also menu screenshots. |
| `flight` | The flight feel: thrust and rotation ramps, virtual-joystick mouse and pad stick, boost, decoupled glide, camera and touchdown. |
| `coupled-loop` | Spin at rest, then hold throttle and pitch through low-altitude loops with both Comstab states; check rotation, clearance, G-safe and continued steering during gas-release braking. |
| `first-person-settings` | Mouse look at two sensitivities outside and in the cabin, sit/stand, vehicle mouse and camera isolation. |
| `boost-hud` | The boost capacitor drains, refills after the delay, and the minimal HUD readout stays correct. |
| `help` | F1 shows the walking keys on foot and the ship's switches seated; F1 again hides the panel. |
| `dev-menu` | The F10 dev menu's keys, from a new player's start. |
| `sc-linear` | The SC model's linear law at 400 m: strafe, boost cap, gravity compensation, NAV, speed limiter. |
| `sc-flight-hud` | The flight HUD: lift, strafe, speed tape, limiter mark, level horizon after release. |
| `camera-g` | Boost shake and lag of the chase camera, the forward G field of view, and their rest values after landing. |
| `slope-landing` | A ship set down on a slope stays where it touched down and lies on the slope. |
| `reload` | Edited tuning copies while running (dev builds): a changed value takes effect, a broken file is refused. |
| `warp` | Quantum drive between the two planets: refused starts, unknown planet id, cancel, flight, landing, emergency exit. |
| `planet-flight` | A repeatable flight on a big planet for frame spikes, headless in real time with the game's task pools; reports p99 and worst frame, LOD debt, the catch-up after each jump to a leg's start, and ends with a table per leg (frames, chunk build times, lattice share) and the first playable frame. Below each leg's row, `jobs:` lines give per kind of streaming job (collision, terrain, plants) the rate, the wait for a pool thread and the work time, then pool load, chunk delays and frames without collision ground under or ahead of the ship, counted within 60 m and within 100 m of the ground. `--flight-regions` adds legs through badlands, needles and a massif (needs those terrain pieces), with `coasts` a level run at 350 m/s along a cliff coast, and two level runs, at 150 and 350 m/s, into the highest wall those regions have. The height over the ground is planned before each leg within 10 m/s² (`scenario/flight_path.rs`). `EXO_FLIGHT_PROBE=1` writes the motion of ship and chase camera to `motion-ticks.csv` and `motion-frames.csv`. |
| `lod-morph` | A slow descent on a big planet with geomorphing, to check the LOD morph and its frame goal. |
| `swap` | Three planet swaps by warp and an emergency drop; the departed planet leaves nothing behind and the swap frame builds its root chunks. |
| `crate-ride` | A crate on the cabin floor through take-off, flight, warp and landing stays put; a pushed crate keeps the ship velocity. |
| `interact` | One tap (F) picks up a crate and sits at the seat; the HUD prompt names the target. |
| `crate-carry` | Carrying by crate size (walking speed, no lift for the large one, grab tool, drop, throw). |
| `crate-lock` | Crates on the cabin plates lock and stay put in flight; grabbing unlocks, setting down locks again. |
| `crate-budget` | The object budget: spawn past the cap, sleeping crates cost nothing, persistence cap and timeouts hold. |
| `crate-unload` | A crate carried off the plates, down the ramp and out hands over to an Avian body without a jump. |
| `crate-ramp` | A crate on the parked ship's ramp stays a sweep crate and on the ground when the ship takes off. |
| `crate-hull` | A crate thrown at the hull stops outside it, never in the cabin. |
| `crate-wake-stream` | Crates 500 m away stay frozen; when the walker comes they wake as Avian bodies with no drop below ground. |
| `town` | The first city stands on its plot, its buildings stop the walker, the characters stand at their spots. |
| `dev_area` | The dev area: level ground, the walker starts on it (the unrevised rooms are empty: bridge, turret room, lab, medbay; the storage room south of the corridor holds three crates, the mask and the extinguisher cabinet). |
| `items` | Items on the dev area: collect, hold, drop, throw, a second player's request, inventory drag, a wrench through take-off. |
| `hud` | The crew HUD: compass, vitals, credits fade, prompts, action bar dimming; with a window, pictures of its states. |
| `health` | The walker's health: burn, radiation, on fire and down, on the host at the dev area. |
| `engine_room` | The engine room: corridor, the engine door and the bridge door by F alone (no door screens), air, and the alarm. |
| `airlock` | The airlock (#309): PUSH on the chamber's panel runs the cycle in (outer door shuts, air fills, inner door opens) and out; every tick the doors are never open together, none is open during a cycle, and the cycles make no air. |
| `equipment` | The equipment room (#311): take a suit from its locker, put it on in the worn place, swap its air canister for a full one from a canister box (the old one fills there with power), cycle out through the airlock on the suit's air, an empty canister gives no air, back in, take the suit off and store it; nothing lost or duplicated on the way. |
| `reactor` | The reactor in the engine room: temperature band, faults, the junction toggles' load, manual mode and the injection slider on the reactor's main screen, the pump as an ask (no pump screen), the core eject by cover and lever. |
| `reactor_room` | The reactor model's parts (#316 to #319): SCRAM and eject covers, the canister slots by F, the start-up stand (toggles, START lever, prime lamps) from cold and after a SCRAM, the main and supply screens. |
| `coolant` | The coolant tank on the engine room's east wall (#331): it drains while the reactor runs; a coolant canister held at it (LMB, 3 s) raises the level by a canister's share and is used up; a full tank refuses and keeps the canister; a dry tank is no flow and the core climbs; a refill brings the flow back; E-COOL. With a window a picture of the half full tank from 4 m. |
| `canisters` | Antimatter canisters by hand: from the rack, F at a reactor slot loads, the brake pull at a hot core burns the hand and keeps the canister's life. |
| `blast` | The implosion blast reaches a walker two metres off and not one at 25 m. |
| `reactor_end` | The reactor's bad end (#325): the dev menu makes the core critical and the countdown runs; thrown out, it implodes outside and hurts a walker near it, spares one beyond the safe distance, no blast and no hull damage; left aboard, it ends the game. |
| `faults` | Faults (#328): JB-2 breaks, the corridor and the equipment room go dark (engine room and bridge not), the canister boxes lose power; a repair try is refused until a fuse is fitted (one fuse used up, a fuse on a sound box comes back), then the repair brings the lights back; the director on a short wait opens exactly one incident at a time. |
| `hand_lamp` | The hand lamp (#329): given to the walker, LMB through `Controls` switches it on (state and a spot light for the walker, JB-2 blown), another slot selected puts it away (off, no light), selecting it again leaves it off until the next click; a remote player whose status says lamp on gets a light too. A picture in a window run: the dark corridor, the lamp on, pointed at the blown box. |
| `interior_look` | The mini ship's interior lighting (#328 follow-up): with the reactor running every box passes and the lamps are at full level; in a window run seven pictures (engine room, corridor, storage room, equipment room, airlock lit, then JB-2 blown: corridor and storage room). |
| `fire` | Fires in the engine room, sprayed out with the extinguisher. |
| `fire_grid` | The cell model of the engine-room fire, switched on (fire model Grid), catches the corridor. |
| `extinguisher` | The extinguisher's supply: wear, empty, refill at the corridor rack. |
| `dig` | The dig run (#324): cut a chunk of ore with the welder, pick it up, store it in Crate B; no breath inside the dig site without a suit, none lost outside. |
| `fabricator` | The fabricator (#326): ore into the input places through the container path, F on the push button, a fuse in the output place and the inputs gone; one ore is no recipe and the button refuses; a power cut pauses a run and it resumes. |
| `sniffer` | The sniffer and the fizz pockets (#333): the signal rises from 15 m to 6 m to 0.5 m from a pocket, a hold of LMB away from it opens nothing, a hold on it opens the vent, F with an empty jar fills one three times (a fourth is refused, the pocket is spent and a new hidden one lies elsewhere), two fizz jars make a full extinguisher at the fabricator. Pictures in a window run: the sniffer held with the bar about half, a puffing vent from 3 m. |
| `ore_tub` | The ore tub (#327): fill the standing tub through the container window, carry it (no window, no Open while carried), a full tub walks slower than an empty one, the load survives a save, the object budget keeps tubs, empty it into Crate B; nothing lost. |
| `orders` | The dispatch chute (#334), fixed seed: the first order on the slate; SEND on an empty chute is refused and the lever springs back; one too few leaves the line unmet, the rest plus one extra meets it; SEND takes exactly the order's counts (the extra stays), `done` 1, the next order differs; save, reset and load bring back `done` and the order; picture in a window run: order 3 half filled. |
| `repair` | Repair at the junction box by holding, with the ring off (the pump has no housing now). |
| `savefile` | Save, restart, load: the state that must survive comes back. |
| `licence` | The seat refuses without the flight licence; the exam at the flight school passes and the seat works. |
| `map` | The map's pins and M to open and close it; with a window a screenshot. |
| `planet-look` | The planet look harness: atlases, bake statistics and fixed viewpoint screenshots per planet (`EXO_LOOK=<planet>[:<viewpoint>,...]` for a subset). |
| `home_run` | The whole home-run trial through the controls: accept at the desk (F), carry two cases aboard, secure one, set the parked ship down at the relay (travel shortcut, the flight is not flown), hand both in at the receiver, receipt and wallet, replay, a stray crate, a far trip, abandon, a second payout. Run with `--trial=home_run`. |
| `home_run_look` | Fixed camera views over the home-run port (`content/home_run/views.json`, with dusk variants), shots `shot-NN-<id>.png` in `--out`; run with `--trial=home_run`. Headless: checks the views convert. |
| `starter_ship` | The starter-ship trial route: lower the ramp, board, both decks, sit, stand, back out; board again, fly to 40 m, walk around the cabin in flight, reseat, land, walk out. Its name selects `--trial=starter_ship`. `starter_ship_turned`: the same with the ship parked at 135°. |
| `starter_ship_crew_host`, `starter_ship_crew_guest` | #390, two processes: the guest boards over the ramp and walks both decks, the host meets them, flies two half turns with rolls and lands, the guest walks out; each writes the guest's position per tick (compare: `scripts/crew_pose_error.py <host>/pose_host.csv <guest>/pose_guest.csv`). `cargo ts scenario_starter_ship_crew` runs both in one process. The guest lowers the ramp and works the service door at the panels, the host raises the ramp before flying, the guest lowers it after landing. |
| `starter_ship_crew_delivery_host`, `starter_ship_crew_delivery_guest` | #391, two processes with `--delivery`: the guest accepts the order and lowers the ramp, both carry a case aboard and secure it, the host flies to the relay, both release, carry and hand in; each log ends with cases, condition, order state and receipt. `cargo ts scenario_starter_ship_crew` runs it in one process. |
| `starter_ship_crew_reactor_host`, `starter_ship_crew_reactor_guest` | #394, two processes, both imply `--cold-start`: the guest starts the dark ship by hand, the host takes off, the guest presses STOP at 80 m, the thrust drops on the host, the guest restarts, the host lands. `cargo ts scenario_starter_ship_crew` runs it in one process. |
| `starter_ship_reactor_shots` | #394, window: the STOP and the restart in pictures, from the service space, the reactor's console, the corridor above and the bridge |
| `starter_ship_reactor_fall` | #394: what a STOP in flight costs from 40, 80 and 200 m, hands off or Space held, with somebody at the start stand after 8 s, 14 s or never (lines `FALL …`) |
| `starter_ship_loose_cargo_host`, `starter_ship_loose_cargo_guest` | #398, two processes: two loose cases and the guest in the Rustbucket's hold; the host takes off gently, flies a sideways burst and brakes, the guest secures the small case on a rail spot, the host does it again, then walks down to look. Both print what they saw per case (`CASE`) and where the cases rest (`REST1`, `REST2`, must agree). `cargo ts scenario_starter_ship_loose_cargo` runs both in one process. Pictures: one side in a window (`EXO_WINDOW=960x540`), the other `--headless`. |
| `starter_ship_field` | #392: fixed manoeuvres from gentle to hard, both cases loose and then secured; writes what the cases and the ship did to `field_table.csv` and `field_table.md`, to compare two builds. |
| `starter_ship_physics` | The trial hull's colliders and cabin volumes probed with rays, rolls to 93° with the walker aboard, four landings in a row, stepping off the ramp. |
| `starter_ship_mech` | Ramp and service door: spam, reversal, obstruction, the interlock (no lowering in flight, no lift-off with the ramp open), boarding over the ramp foot after a landing. `_shots` adds screenshots, `_refusal` the refused cases. |
| `starter_ship_helm` | Sit, fly, stand up in flight and reseat; the safe stand-up spot (refused when cargo blocks every spot); no thrust left after standing up. |
| `starter_ship_cargo` | One case the whole way: apron, ramp, stair and back, clamp, flight, release, carried out and secured again; a loose case beside it for comparison. |
| `starter_ship_verify`, `starter_ship_cycles`, `starter_ship_routes`, `starter_ship_tour` | Verification for #372: blocked doors and ramp, repeated take-offs and landings, timed walking routes against the #266 study, a walk-through with screenshots in a window. |
| `starter_ship_access` | #375: the interactive path without the scenario licence grant: from the spawn over the ramp to the helm, sit and lift off, once with an empty profile and once with a returning trial save holding old jobs; no licence notice, no old job. |
| `starter_ship_support`, `starter_ship_ramp_shots` | #376: the ramp's support decision (the landing feet carry the ship) on one approach: drop, low hover, descent, lift-off, keel on a rock, flips of the new and the old rule side by side; `_ramp_shots` takes window shots through ramp close and lift-off. |
| `starter_ship_model_smoke` | #399: the junction box's damage on the ship model at the helm (stuttering engines, smoke, fire, group off) and its dents; pictures only. |
| `starter_ship_speed_dial` | #399: the speed dial at the helm, high and fast, with the debug key, low and slow. |
| `starter_ship_table_jam` | #399: a hard landing jams a corner of the terrain table, F at its frame frees it. |
| `starter_ship_desk` | #399, #162: START and the landing gear through the pilot's keys: no take-off without START, a belly landing, feet that wait for room, and a landing on them; looking around in the seat and clicking the GEAR switch. |
| `starter_ship_helm_power` | #399: a reactor STOP seen from the helm in the air: running, the pins down, on batteries, running again, and on batteries by night; pictures only. |
| `starter_ship_table`, `starter_ship_table_night` | #399: one landing on the pad with the terrain table, switched (F12) against the old overlay and scope at 40, 10 and 3 m and on the ground. |
| `starter_ship_view`, `starter_ship_approach` | #378: L (exterior view) and K (landing scope) keep the flight controls, free look does not steer; a fixed approach to the pad with the first-person, scope and exterior views over it, then touchdown. |
| `starter_ship_move` | #380: the same first-person route aboard empty-handed, with the small and with the medium case (taps, ramp seam, ramp edge, stair, portal turn), then fly, land and press F at the cases; a per-tick `move-trace.csv`. |
| `starter_ship_rails`, `starter_ship_rails_shots` | #382: both cases on the deck rails, secured against loose on the same flight (gentle, hard brakes, roll, rough touchdown): displacement, impacts, condition; `_shots` takes eye-height pictures of open and secured latches. |
| `starter_ship_map` | #383: the local map on the polar plot and near the relay: default and route views, zoom steps, stale terrain builds rejected, pole and origin-shift continuity; with a window a few pictures. |
| `flight_compare` | #381: the same scripted manoeuvres (brake, yaw and pitch taps, lateral pulse, seat exit, decoupled coast, hop) at one pose; `--trial=starter_ship [--handling=freighter\|heavy]` for the trial hull, without it the Kackfass-1. `METRIC` lines in `<out>/flight_compare.txt`. |
| `ship_crash` | The ship hits the ground gliding, nose first and in a drop (`--trial=starter_ship --handling=heavy`); `CRASH` lines trace speed, spin and tilt. |
| `starter_ship_delivery_secured`, `_loose`, `_rules`, `_shots` | #384 (`--delivery` is implied): the whole trip with real flight inputs: accept at the shed, carry both cases aboard, secured or loose, fly 4.5 km to Ridge Relay, land on the pad or the freighter apron, hand in, receipt, retry; `_rules` checks one payment, no duplicate case and a recoverable wrong crate. |
| `starter_ship_quiet_hud` | #399: the HUD on foot in the hold (calm, after a slot key) and outside; pictures only. |
| `starter_ship_light` | #400: mess, bridge and hold with the planet's ambient light and with the cabin's own, by day, and the bridge by night; pictures only. |
| `starter_ship_look`, `cabin_cost` | Fixed viewpoints of the trial ship with screenshots; the cost of the cabin (entities, colliders) against the old ship. |
| `site-walk` | The walker walks from outside a ruin into it and stands on its flattened pad. |
| `daynight` | One day runs in 12 s on every planet: sun against `daynight_core`, brightness order, night light, lit side agrees with the star. |
| `space` | Fly to space, stop, walk out of the ship and drift, the suit, and back into the cabin. |
| `crew_approach` | Crew flight trial (#339): the open-space approach with the engines on the reactor; uncoupled stop, A healthy, a power cut and its return, a coast then a burn, 180 s of routine flight, B (worn pump) unattended, E-COOL first and repair first, a retry with stale input. Prints one `ROW` per run. |
| `full` | The whole run: walk, board, take off, fly to space and back, land, walk out and in. |

Other options: `--radius=<m>` (first planet, overrides the file), `--start=<place>` (start beside a place's pad instead of the dev area, e.g. `drip_rock`; a run without a scenario starts on the dev area: a small level test ground with the devices, displays, a warm reactor and the ship models beside it), `--system-seed=<u64>` (debug: fly a generated star system instead of the file; `--system-kind=<harbour|normal|hostile>`, default normal, picks its template), `--record=<file>` (write the run's ship and walker path for the replay matrix), `--no-vsync` (frame-time measurements; with vsync every frame reads the display's period).

### Performance (`--perf`)

`--render-scale=0.75` draws the world with that share of the window's pixels per axis, sharpened, under a full-resolution HUD (`scripts/play` sets it). `--offscreen` draws the whole picture without a window. With `--no-vsync` it measures: unpaced frames that each wait for the GPU, whose time lands in `gpu_ms` of the flight CSV, e.g. `cargo dev --offscreen --no-vsync --mute --scenario=planet-flight --radius=30000 --atmosphere=10000 --flight-regions --terrain-pieces=…`. `EXO_WINDOW=1470x920` sets the logical size, drawn at twice that.

`cargo dev --headless --scenario=full --perf` writes `<out>/perf-full.json`: per scenario phase the simulation step time (p50, p95, max; FixedFirst to FixedLast, physics included), the terrain patch build times, the resident memory (Linux) and, in a window, the frame time (vsync off, screenshot frames left out). Headless runs give step times only; render times need a desktop run with a window.

If a baseline exists, every phase whose step p95 exceeds the baseline's by more than the tolerance fails the scenario (default 50 % plus 0.5 ms, `--perf-tolerance=<share>`). The baseline belongs to one machine: by default it is `target/perf/baseline-<scenario>-<headless|window>.json`, `--perf-baseline=<file>` picks another. To refresh it, run on an idle machine with `--perf-save-baseline` (same command otherwise). `--perf-slow=<ms>` makes every step sleep that long (the test that a slow step fails).

**Starter-ship trial** (#365, opt-in): `cargo dev --trial=starter_ship` puts you on the Hearth pole plot beside the walkable freighter (`content/ship/starter_trial/`, layout and anchors in its `README.md`); the dev area and the old Kackfass-1 are left out. `--airborne` starts seated at the helm 40 m up instead. `--cold-start` starts with the reactor off (#394): in the service space, F on the three switches, the lever to PRIME, and when all five lamps are lit, the lever to RUN; STOP is under the cover on the reactor's console; F at its screen gives the pointer for CONTROL and HISTORY. `--trial` takes one trial (`home_run` or `starter_ship`); two different ones, `--airborne` without the starter trial, or the starter trial with `--living-ship`/`--start` stop with a message. In the ship: F at a ramp post lowers or raises the ramp (posts outside by the stern and inside at the ramp head; it only lowers when landed, and the ship does not lift off while it is open), F at the service door opens or closes it, F at a case set down on a deck-rail spot in the cargo bay secures or releases it (two spots, both delivery cases at once, #382), F at the helm sits and stands; seated, the usual ship keys fly it. The flight instruments show only in the seat. In the trial the helm is lent to whoever sits (no flight licence needed, none is written) and the old jobs and offers stay out (#375). The ramp follows the landing feet: it lowers only while they carry the ship (#376); the outside ramp panel sits on the stern plating starboard of the opening. Seated, K raises the landing scope beside the console and L switches to the exterior view (#378).

**GPU time**: `EXO_GPU_DIAG=1 cargo dev ...` measures each frame's GPU time, on Macs too: beside the frame meter, on spike lines, per leg of `planet-flight` and in the summary at exit. GPU time close to the frame time means the GPU sets the pace, main-thread time close to it means the CPU does. `EXO_GPU_DIAG=stages` splits it into shadows, opaque, transparent and post. An optimised build needs `--features gpu_time`.

`--profile=<dir>` keeps a player run's saves in `<dir>/saves` and its settings in `<dir>/settings` (an isolated tester profile; the same command again is the returning profile); a real `saves/` folder is not touched. `--frame-meter` shows the frame meter from the start (`.` or F2 toggles it); every run writes a bounded `frame-report.txt` at exit (save folder for player runs, `--out` for scripted ones) with cold start and warm play apart, worst frames by stage, and each distinct warning once. `--spike-ms=<ms>` sets the threshold for spike lines (coalesced: the first few in full, then counts every 30 s).

`--delivery` (only with `--trial=starter_ship`) adds the opt-in delivery (#384): a shed counter beside the parked ship offers one order to Ridge Relay, 4.5 km away; the two real cases travel in the hold, the map shows the route with pad, freighter apron, receiver and ramp side, and the receiver pays once with the condition breakdown. Its save lives in `saves/trial-starter_ship-delivery`. `--handling=freighter` (only with the starter trial) swaps in slower, more damped turn rates for the trial hull for an A/B against the default `stock` (#381). At junction box 1 in the hold the left switch cuts the engines, the right one the cabin's power: on batteries the dark cabin leaves more for the lift, enough for an empty ship to stay up. `--handling=heavy` flies it as a 60 t ship with its own air model (hull plates: lift, drag, stall, gliding); `,` (comma) switches between that and the light flight at any time, and a debug build reads `content/ship/starter_trial/handling/heavy/` again when a file there changes. `cargo run --release -p flight_core --example flight_bench` prints both side by side, `--example feel` how each answers the stick. Two players: `cargo dev --trial=starter_ship --delivery --net-host` and `cargo dev --trial=starter_ship --delivery --net-connect=<host-ip>:17441 --slot=2`; either one accepts, carries and hands in, the host pays itself once, and a guest without `--delivery` (or with it against a host without) is refused.

## Co-op (LAN)

Players start in the menu: **Host**, or **Join** with the host's address (type it, `ip:port`) and a slot (2 to 8, one per player), **Settings**, **Quit**. Escape in game opens the pause menu (the world keeps running). Other players show as chunky figures with a name tag ("Pilot <slot>").

Settings (mouse sensitivity, field of view, volume (default 50 %), sound on/off) and rebound keys are saved in `settings/` where the game runs (`settings.json`, `bindings.json`; `--settings-dir=<dir>` picks another). A broken file falls back to the defaults with a message. Scripted and headless runs ignore them.

The settings menu opens on **Sound** (volume, sound on/off). Tabs at the top group the other settings: **Display** (vertical FOV, horizontal equivalents, camera shake), **Controls** (mouse sensitivity), and **Keybinds** (all key assignments). Changing tabs cancels an unconfirmed numeric edit or pending key rebind.

First-person settings apply on foot, including inside a ship, and never while steering a vehicle. **Vertical FOV** is 40–90° (default 75°), with horizontal equivalents for 4:3, 16:9 and 21:9 shown live. **Mouse sensitivity** is 0.10–10.00 (default 1.00); yaw and pitch both use 0.022° per mouse count times sensitivity, independent of FOV and frame time. Drag either slider or click its number to type (dot or comma decimal separator). Enter confirms, Escape cancels; arrow keys, Home/End, Backspace/Delete and Ctrl+A edit the number. Slider changes apply immediately and save on release; typed values apply and save on confirmation. Ship steering and its camera keep their own tuning in `content/tuning/`.

Mouse look uses relative raw-device motion (Windows `WM_INPUT`), applied once per rendered frame before physics. The first-person camera uses the current look rotation without mouse smoothing or fixed-tick rotation interpolation, including frames with no physics tick. Position and the carrying ship still interpolate; horizon transitions, camera effects and held-crate turn resistance retain their existing behaviour. Scripted mouse input stays on the deterministic fixed-tick path.

The flags below skip the menu (scenarios, bots). One player hosts, the others connect. Each simulates its own walker and ship; the host relays snapshots (UDP port 17441).

```sh
cargo run -p exo_app -- --net-host                               # host, slot 1
cargo run -p exo_app -- --net-connect=192.168.1.20:17441 --slot=2 # client, slot 2..8, one slot per player
```

Options: `--port`, `--bind`, `--rate=<Hz>` (default 30), `--buffer=<ms>` (default 150), `--extrapolate=<ms>` (display-only extrapolation during an underrun, default 100, 0 = hold), `--bot` (fly the `net` scenario instead of the keyboard). Ships do not collide with each other; walking on another player's ship works.

Items (C2): the host owns every loose item and every inventory; each player's request goes to the host over a reliable channel, shows at once on the acting client and is rolled back if the host refuses. `--sim-delay=<ms>`, `--sim-jitter=<ms>` and `--sim-loss=<percent>` hold back and drop what a process receives, so a LAN or loopback behaves like the internet (set on both ends for each way). Two processes at 150 ms each way and 2 % loss:

```sh
cargo run -p exo_app -- --net-host --sim-delay=150 --sim-jitter=10 --sim-loss=2
cargo run -p exo_app -- --net-connect=127.0.0.1:17441 --slot=2 --sim-delay=150 --sim-jitter=10 --sim-loss=2
```

(The table stands in both worlds, but its items are the host's: they reach the client as events. Walk to the table and press F on an item in both windows, G drops, R throws, Tab opens the inventory.) `cargo ts items_net` plays the same with two app instances in one process on loopback.

Two players on one starter ship (#390): the host flies it, the guest has no ship of its own and starts beside the host on the apron (#391: both work the same ramp, service door, cases and deck rails, the host owns their state).

```sh
cargo dev --trial=starter_ship --net-host
cargo dev --trial=starter_ship --net-connect=<host-ip>:17441 --slot=2
```

### Crew flight trial (`--crew-approach`)

An opt-in two-person approach (#339): the host flies, a guest works the pump on the same ship, the engines draw on the ship's reactor. Normal starts are unchanged.

```sh
cargo dev --crew-approach=healthy                                              # solo, A
cargo dev --crew-approach=worn                                                 # solo, B (pump worn to 25/100)
cargo dev --net-host --crew-approach=healthy                                   # host (pilot)
cargo dev --net-connect=<host-ip>:17441 --slot=2 --crew-approach=healthy       # guest (engineer)
```

The host picks A or B (`healthy` or `worn`); the guest's value only switches the trial on there. The ship starts 3 km before a yellow beacon, gliding decoupled at 100 m/s; the pilot sits at the helm, the guest stands in the cabin with a wrench. Goal: within 100 m of the beacon below 5 m/s for 3 s; passing 100 m beyond it counts as an overshoot, a stop after that as a recovery. **F5** (host) starts the attempt again: ship, reactor, crew places, result. Panel (blue block, right side of the cabin): look at the upper half and press F to cycle the pump mode (High, Low, Off), the lower half for E-COOL (25 % of the tank, 10 s, 90 s cooldown). Pump (yellow block, left side): select the wrench and hold the left mouse button while looking at it. The pilot sees range, closing speed and the estimated stopping margin on the right; the engineer sees engine power, temperature, flow and the limit next to the panel. `cargo ts scenario_crew_approach` runs both starts headless; `crew_lan_host` and `crew_lan_guest` are the two-process check (`scenario/crew_lan.rs`).

## Controls

All keys at a glance, sorted into game and debug: [`KEYS.md`](KEYS.md). In the game F1 shows the keys that apply right now.

Walker: mouse look (click to grab, Escape releases), WASD, Shift run, Space jump, F interact: the one verb, the prompt below the screen centre says what it does (sit at the seat, pick up a crate in reach or pull one with the grab tool, set it down), R throw the held crate (a crate set down fully on the cabin's floor plates mag-locks and the plates light up; red plates: it rests partly off them; grabbing unlocks), Q/E turn it (a small crate takes one hand; a medium one both: walking at 60 %, no sprint, no jump; the large one needs two players; heavy crates lag and slow the view), G cabin gravity on/off (only in a landed ship; in flight it is always on), V debug fly mode.
Ship: the mouse is a virtual joystick: moving it puts the marker off centre and the ship turns at that deflection (dead-zone circle in the middle, full at the outer edge; `ship_mode: "direct"` in `bindings.json` turns by mouse movement instead). W/S forward/back, A/D strafe, Space/Ctrl up/down, Q/E roll, Shift boost (the capacitor), X firm brake, H gravity compensation, C coupled/decoupled (eases over 4 s; decoupled the ship keeps gliding), F stand up (the same interact key). Set down on ground no steeper than `landing_slope_limit` (`ground.json`), the ship keeps its spot until thrust (any input but down).
Suit (outside a ship in space, no gravity): mouse turns freely, W/S forward/back, A/D strafe, Space/Ctrl up/down, Q/E roll, Shift boost, X brake to rest.
Quantum drive (seated, above 1.5 times the planet's atmosphere height): J spool up and warp to the selected planet, J again cancels while spooling or calibrating, N selects the target. Every planet has a HUD marker with name and distance; the target's is larger and coloured. Point the nose at the ring in the sky while the gauge fills (within 5 degrees; beyond 8 degrees the jump is lost). During the flight, hold J for 1 s to drop out early (emergency exit).
Decoupled translation commands thrusters, not a target velocity: releasing input preserves drift in vacuum. The speed limiter refuses additional manual thrust beyond each ship-local velocity component's cap and linearly scales manual translation thrust (10% limiter = 10% thrust). Turning or lowering the limiter never corrects existing drift. X braking ignores this limiter and uses full available braking thrust, subject to G-safe when enabled.

Gamepad or joystick (the first one connected): left stick moves, right stick turns (ship) or looks (on foot), triggers up/down, bumpers roll, left stick click boost/run, A jump, B brake, X warp, Y sit/stand, D-pad assist/decoupled, Select warp target. The mapping is in `bindings.json` (`"Pad:<button>"`, `"pad": "<axis>"`, raw HOTAS axes as `"Axis<n>"`).
Sound: a thrust hum, wind in the atmosphere, a thud on touchdown and a click on toggles, all synthesized in code (`audio.rs`); headless runs have none.
O: orbit camera (debug). The crew HUD on foot is minimal (Crew HUD v3, sizes in the `hud` section of `content/ui/displays.json`): it shows what helps right now: the compass at the top centre only outdoors (seated: in the exterior view or with a tracked job), health bottom left only below full (oxygen and burn only while they apply, from the `Vitals` resource), the action bar at the bottom centre for a few seconds after a slot key, a pickup or a drop and while Tab is open, key hints bottom right, a reticle, the prompt 16 px above its target, credits for a moment after a change. F3: debug lines (frame time, chunks, patches, warp, network) under the HUD, and with them the old readout and the planet markers; seated, the readout shows mode, speed, altitude (AGL: height above the ground below 1000 m, ALT: above the planet's sphere higher up) and the boost gauge: in the ship the capacitor charge (Shift drains it, it refills after a short pause; dimmed below the charge a boost needs to start). **Kackfass-1** flies the SC model (`flight_core::sc`, its own values in `content/ship/kackfass_1/sc_*.json`; the HUD mode `SHIP SC` includes the model name; F3 shows its felt G, saturation and turn cap): thrust as a force on the ship's mass, and Star Citizen's flight switches: H gravity compensation, C coupled or decoupled, F8 G-safe, K landing, B master mode SCM or NAV, U comstab, P proximity assist, I wind compensation, Page Up and Page Down the speed limiter (keys TODO(initiator)). Until #206 the axis model flew beside it (F7); it is gone, and so are its keys (F6, F7, L). Set down on ground (`ground.json`, #92) the ground rules keep the ship on its spot; the SC model has no landing gear yet (#162). F9 switches the camera effects (trauma shake under boost and touchdown, spring lag of the chase camera, FOV from forward G; `camera_shake` in the settings scales the shake; values in `content/tuning/camera.json`, all placeholders). K: landing mode (by hand, as in Star Citizen; the HUD shows `LANDING`): near the ground the speed and the descent drop; without it only the descent is held to what the thrust can still stop above the ground.

## Windows build

Linux and Windows are supported; development happens on Linux. Cross build with [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on `PATH`:

```sh
rustup target add x86_64-pc-windows-gnullvm
cargo build --release -p exo_app --target x86_64-pc-windows-gnullvm
```

Ship `libunwind.dll` from llvm-mingw (`x86_64-w64-mingw32/bin/`) next to the exe. The workflow `.github/workflows/ci.yml` builds it when started by hand (GitHub CI is off otherwise).

## License

MIT, see `LICENSE`. Assets: original or CC0 only; fonts may also be SIL OFL, each with its `OFL.txt` (`content/fonts/`). Vendored agent skills: see `.agents/skills/VENDORED.md`.
