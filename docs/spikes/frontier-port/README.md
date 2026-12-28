# Spike frontier-port: a small port that fits its ground and remembers a visit

Throwaway code on branch `spike/frontier-port`. Not for `main`. Boxes only.

A crew lands without a contract. The fizz dock is running short. Up the pipe stands a shed, and in
the shed the lamplighter keeps a lump: round, pale, humming, and thirsty for fizz. The crew can shut
the tap, open the fog catcher wide, ask the lamplighter first, or leave it alone. The port goes on
without them.

![Branches in the game](pictures/branches.png)

## Walk through it (about 5 minutes)

```sh
mise exec -- cargo dev --start=frontier_port --mute
```

You sit in the parked ship on the pad. One player only: the port is not shared over the network.

1. Leave the ship and follow the street to the red house, the fizz dock. The panel on the right
   shows what you notice as you get near things: the gauge, the price, what people say.
2. Follow the blue pipe uphill to the purple shed. At its door, `9` offers "knock at the shed and
   ask", then "shut the tap". At the blue tower, `9` cranks the sails wide.
3. `0` flies off for 10 days and comes back. Walk the port again: what is different, and who says why?
4. `F11` starts over from the same state. Try another choice.

| Choice | After 10 days |
|---|---|
| Leave it | Dock sells out by noon, people queue, the lump floats over a shed without a roof |
| Shut the tap | Cheap fizz, a banner, dark lamps, a slack lump under blankets |
| Ask, then shut the tap | Cheap fizz, the lump let go, a pale dot over the lookout |
| Widen the catcher | Cheap fizz for a while, the lump over its shed |
| Ask, then widen | The lump is the port's lantern over the plaza |

## Replay the numbers

`scripts/frontier <command>` builds once and runs. World `hearth` is the game's 5 km planet, seed 1337.

| Command | Gives |
|---|---|
| `compare --world=hearth --per-class=6 --layouts=4` | four layout methods on 42 sites (`compare-*.txt`; also `hearth30`, `cinder`) |
| `port --per-class=4 --out=DIR` | one accepted port per site as a labelled map (`maps/`, `failures/`) |
| `maps --per-class=2 --out=DIR` | every method on the same sites (`methods.png`) |
| `fragile` | the same site moved by a hair (`fragile.txt`) |
| `story` | one port, every choice, days 3 to 90 (`story.txt`) |
| `visits`, `visits --limit=480` | pairs of bots looking for the matter (`visits*.txt`) |
| `returns` | bots on the return visit (`returns.txt`) |
| `bench` | costs on this machine (`bench.txt`) |
| `export --per-class=2 --site=rough-1` | puts a port into the game (`content/place/frontier_port.json`) |

In the game, without a window: `mise exec -- cargo ts scenario_frontier` (the walker goes to eight
places on the ways). Pictures: `scripts/frontier-shots OUTDIR`.

## What came out

- **Reading the ground pays off on slopes, not on plains.** One drawn plan on a levelled plot holds on
  26 % of the sites (Hearth) and moves 280,000 m³ of earth. A street found by slope holds on 60 % at the
  first try and moves 2,000 m³. On plains all four do well.
- **A port that checks itself** and plans again up to 8 times holds on 82 to 87 % of the sites. Steep
  ground stays weak everywhere (25 to 62 %), shores on the small Hearth (42 %): choose another site there.
- **A site and a seed are not a port.** Moving the site by one nanometre gave the same plan on only 8 of
  28 sites. Keep the finished plan, not the seed.
- **The game had to dig.** Ways laid on top as boxes held the walker fast. `Edit::Ways` in `planet_core`
  cuts and fills them. With it the game's walker reached 77 of 80 places in ten ports; the other
  three hang at sharp forks.
- **Distance alone does not split a clue between two players.** Everything lies within about a minute's
  walk, and most bots find out everything alone. See `visits.txt`.
- **Costs are small.** About 0.1 s to plan a port, under 0.1 ms per night for 200 people, on an Intel
  i3-N305, one thread, dev build with this crate at opt-level 3. No statement about rendering.

## Known gaps

- Bots are not players. They say what can be noticed, not what is fun or understood.
- From one approach, most branches look alike: shed and tower lie outside the view. `returns.txt` counts
  only whether something big is up, not whether it is in sight.
- Trees and grass do not know the port and may stand on ways or in doors.
- A site can lie in polar night. Nothing checks the sun.
- No doors, interiors, trade or network. People pass through walls and each other.
