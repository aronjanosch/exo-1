# Walker models

| File | Source | Used by |
|---|---|---|
| `crew_member.glb` | `art/walker/living_crew.py` | the living-ship trial |
| `pilot_seated.glb` | `art/walker/pilot_seated.py` | the seated crewmate in the starter ship |
| `crew_mate.glb`, `crew_mate.json` | `art/walker/crew_mate.py` | **nothing yet** (#41, stills first) |

## The crewmate (`crew_mate.glb`)

Rigid parts on named joints, no skinning. Figure space as the game's: x right, y up, **front -z** (no
mount turn, unlike `crew_member.glb`), origin between the feet. Standing, it fits the walker's
collision size (radius 0.35, height 1.8).

```sh
nice blender -b -t 2 --python-exit-code 1 -P art/walker/crew_mate.py -- --renders <dir outside git>
```

### Nodes

Every joint rests unrotated; its origin is its pivot.

```
CrewRoot
  Pelvis
    Torso
      Head
        EyeR, EyeL            each with PupilR/L (rotate = look) and LidR/L
        Mouth                 scale: x width, y open
        Antenna1 > Antenna2 > Antenna3 (ball)
        Lump                  hidden at rest
        Soot                  hidden at rest
      ArmUpperR/L > ArmLowerR/L > HandR/L > SocketHandR/L
      SocketCase              centre of a carried case
    LegUpperR/L > LegLowerR/L (boot)
```

`CrewRoot` to `HandR` and `LegLowerL` keep `crew_member.glb`'s names. The proportions differ, so code
that hardcodes its joint positions does not fit; read the rest pose from the file.

### Materials and colours

| Material | Use |
|---|---|
| `crew_suit` | **the player colour**: set its base colour per player (`FIGURE_COLOURS`). The vertex colours shade it (limbs, boots, seams), so one material covers every tone. The file holds player 1's |
| `crew_palette` | gloves, pupils, mouth, soot, plaster |
| `crew_eye` | eye whites, faintly emissive so they are found in smoke and dark |

### `crew_mate.json`

| Key | Meaning |
|---|---|
| `poses.<name>.nodes.<node>` | `rotation` deg (EulerRot::XYZ), `translation` m, `scale`: offsets from the rest pose; a node not named is at rest |
| `poses.<name>.show` | hidden nodes this pose shows (`Lump`) or that it is meant for (`Soot`) |
| `poses.<name>.item` | the held item the pose was made with |
| `items.<item>` | the item model's transform as a child of `SocketHandR`; the pose turns the socket |
| `faces.<name>` | eyes and mouth only, to lay over any pose: `open`, `squint`, `wide`, `shut`, `angry`, `worried`, `dazed` |
| `cycles.walk`, `cycles.run` | key poses in order, one `stride_m` per loop, interpolate between them; `thump` by `seconds` |
| `blink` | when and how long to lay `faces.shut` over the pose |

`Soot` is meant to stay after a fire whatever the pose does, like the junction box's scorch marks.

The arm angles of the reaching poses come from a two-bone solve in the script (palm onto a point), so
Code can also solve its own aim and keep the rest of the pose.
