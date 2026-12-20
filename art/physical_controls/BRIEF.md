# Physical Controls Kit (#360)

Original, chunky, goofy-industrial 3D controls exported from `controls_kit.py` into
`content/physical_controls/`.

## Assets

### `pump_panel.glb`
- **Mount**: top of `COOLANT_PUMP` (`PUMP_CONTROLS_AT = [-10.5, -17.18]`, `PUMP_CONTROLS_LIFT = 1.20`, `turn_deg = 180.0`, front faces north `+y` toward doorway).
- **Clearance**: sits strictly at `z >= 1.20 m`, well above the existing `PUMP_ID` screen (`z = 0.50..0.86`).
- **Dimensions**: `0.94 m` wide × `0.60 m` deep × `0.78 m` tall.
- **Named nodes**:
  - `PumpHousing` — chamfered industrial steel housing, top nameplate (`COOLANT PUMP`), lever arc bezel with mechanical stop lugs, dial bezel & face (`FLOW`), and lower plate (`OFF / LOW / HIGH`).
  - `LeverPivot` — side-to-side 3-detent lever (rotates around local glTF `+Z`: LEFT `+0.58 rad` = OFF, UP `0.0 rad` = LOW, RIGHT `-0.58 rad` = HIGH) with high-vis yellow-orange T-bar grip.
  - `FlowNeedlePivot` — broad dial needle (rotates around local glTF `+Z`: `+2.094 rad` = 0.0, `0.0 rad` = 0.5, `-2.094 rad` = 1.0) strictly reflecting real simulated flow.
  - `StatusLamp` — recessed indicator lens with dedicated material `LampLens` driven by `PumpLampState`.

### `preview_kit.glb`
- **Mount**: east wall bench (`PREVIEW_STAND_AT = [-9.25, -14.8]`, `lift = 0.0`, `turn_deg = -90.0`, front faces west into the engine room; back extends only `0.20 m` so it clears the east wall at `x = -9.00`).
- **Dimensions**: `1.20 m` wide × `0.42 m` deep × `1.48 m` tall.
- **Named nodes**:
  - `StandHousing` — pedestal cabinet, feet, side rails, top nameplate (`CONTROL KIT`), protective bezels, and English plates (`TOGGLE`, `GUARDED`, `KEY SLOT`).
  - `TogglePivot` — chunky toggle switch bat (rotates around local glTF `+X`: down = OFF, up = ON).
  - `GuardHingePivot` — open-frame amber safety cover hinged at top (rotates around local glTF `+X`: shut `0.0 rad`, lifted open `-1.85 rad`).
  - `PushButtonPlunger` — oversized red returning mushroom button (slides along local glTF `-Z` when pressed).
  - `KeyedSlotBay` — keyed brass receptacle collar.
  - `KeyedSlotItem` — removable high-vis brass/teal key cartridge.

## Triangle Target
- `pump_panel.glb`: < 2,500 tris
- `preview_kit.glb`: < 3,000 tris
- Orientation check: zero `PROBLEM` lines via `art/mesh_checks.py`.

## Rebuild Command
```sh
mise x blender@5.3.1 -- blender -b --python-exit-code 1 -P art/physical_controls/controls_kit.py -- --out content/physical_controls
```
