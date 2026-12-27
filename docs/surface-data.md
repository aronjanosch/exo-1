# Surface data

What the ground is made of, passed to the renderer beside today's colours. Spike 15, part Q.
Source: `Planet::surface` in `crates/planet_core/src/surface.rs`. The look reads one part of it: with the piece `regions` the terrain shader draws each rock type's face on steep ground by the rock weights (commit `94a06748`: `terrain.wesl`, `terrain_vertex.wesl`, `terrain_material.rs`), for the graphics spike to take over.

## Where it is

| reader | where | size |
|---|---|---|
| near and far chunks | vertex attribute `ATTRIBUTE_SURFACE`, `Uint32x4` | 16 B per vertex |
| distance and impostor | `farmap::Loaded::surface`, `Rgba8Unorm` cube array, cube = word | 16 B per texel plus mips |
| river and lake water | vertex attribute `ATTRIBUTE_RIVER`, `Uint32x2`, on the inland water mesh | 8 B per vertex |
| CPU | `Planet::surface_at(dir)` | |

The far maps exist only with the terrain piece `farmap`. Bind `surface` in the material that reads it.

## Surface channels

Each word is four bytes, little endian; in the far maps one word is the r, g, b, a of one cube.

| word.byte | channel | range and unit | code | near = far |
|---|---|---|---|---|
| 0.0 to 0.3 | rock weight: sediment, granite, basalt, slate | 0..1, sum 1 | /255 | yes |
| 1.0 to 1.3 | cover: bare rock, scree or gravel, sand, soil or grass | 0..1, snow = 1 - sum | /255 | own scale |
| 2.0 | moisture | 0..1 | /255 | yes |
| 2.1 | temperature, -1..2 of the climate field | 0..1 | /255 | yes |
| 2.2 | wetness from water next to it (within 5 m of its height) | 0..1 | /255 | yes |
| 2.3 | convexity: 0 valley, 0.5 flat, 1 ridge | 0..1 | /255 | own scale |
| 3.0 | biome ids, low nibble first (lower id), high nibble second | 0..15 | flat | yes |
| 3.1 | share of the second biome | 0..1 | /255 | yes |
| 3.2 | height above water | 0..512 m | (code/255)² × 512 | yes |
| 3.3 | bed offset | -256..254 m | (code - 128) × 2 | yes |

- With the terrain piece `coasts`, sand and the biome `beach` follow the shore field (beach stretches only, as far inland as the beach is wide there, about 20 to 195 m with its dune, and at most 10 m over the sea) instead of height alone, and scree lies at a cliff's foot whatever the slope. There is no channel for wet sand or for the coast type.
- **near = far yes**: depends on the place alone; chunk, far map and `surface_at` give the same code, give or take one.
- **own scale**: depends on the slope or the neighbours, sampled at the mesh's or the texel's own spacing. A far texel (92 m at 30 km radius) is smoother than a chunk vertex (1.4 m), so steep detail is lost with distance.
- Precision: one code, so 1/255; height above water 0.01 m at the water and 4 m at 512 m; bed offset 2 m.
- Ids are never interpolated as numbers. Rock is weights. The biome pair is read flat (provoking vertex) or one texel (`textureGather`); the share interpolates. Where three biomes meet the share of one vertex can meet the pair of another.
- Slope is not sent: use the vertex normal or the far normal map. Cover turns to scree over 24° to 32° and to bare rock over 36° to 46°. Today's colours turn to rock from 12°.
- Height above water knows a lake or river only inside it and on its shore; elsewhere it counts from the sea.
- With the terrain piece `cinder`, on a planet with data for it, there is no water at all: height above water reads its maximum, wetness 0, and no shore sand or seabed biome, also below the level heights are measured from (the rift goes under it). Rock is sediment, with basalt in the walls of rift and basins; the bed offset is the rift's own (bends and fault blocks). The salt of its pans has no channel: it is in the ground colour only.
- Bed offset: draw bands by `height + offset`, height above the planet's base radius. Flat in granite and basalt, gentle in sediment, folded in slate, the badlands' own tilt and faults there. Today's slate grain in `terrain.wesl` does not use it.
- Vertex data does not morph between detail levels.

Names of the ids are in the planet's recipe: `rock_types`, and `name` in `biomes`.

## River and lake water

| word.byte | channel | range and unit | code |
|---|---|---|---|
| 0.0 to 0.2 | flow direction, planet frame | unit vector, 0 on lakes | signed byte / 127 |
| 0.3 | speed | 0..8 m/s | /255 × 8 |
| 1.0 | water depth | 0..25.5 m | × 0.1 |
| 1.1 | full width | 0..255 m, 0 on lakes | × 1 |
| 1.2 | distance from the bank | 0..63.75 m, 0 on lakes | × 0.25 |
| 1.3 | flags | 1 river, 2 rapid, 4 fall | bits |

Rapid: bed gradient over 0.04. Fall: over 0.2. Speed is Manning's rule on the bed gradient and depth, halved at the banks; the simulation does not use it.

## Looking at it

`--show-surface=<channel>` draws one channel flat on terrain and impostor: `rock`, `biome`, `moisture`, `temperature`, `wetness`, `convexity`, `height`, `bed`, `cover`, `bare`, `scree`, `sand`, `soil`, `snow`. The river data has no view.
