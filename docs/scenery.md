# Scenery

What stands on the mountain besides its forest and loose rocks: huts, crags,
lifts, lone trees, birds, and shapes of the snow for light to fall on. It is a
field of `data/mountains/alderhorn.ron` and may be left out:

```ron
scenery: (
    drifts: 0.3,
    scatter: [
        (what: [(Birch, 1)], per_hectare: 80, size: (7, 13), slope: (0, 36), groups: (50, 0.6), off_line: (14, 90)),
    ],
    places: [
        (what: Refuge, at: By(3, 1035, -40), turn: -70),
        (what: Church, at: At(1500, 3130), turn: 190),
    ],
    rows: [(what: Lantern, line: 5, from: 70, to: 2960, every: 100, sides: [14.5, -14.5])],
    shapes: [Rib(By(0, 640, 28), 90, 9, 3.4, 8), Knoll(By(1, 900, -45), 15, 3), Creek(4, 1480, 2380, 25, 7, 3.2)],
    lifts: [(from: (2790, 3120), to: (2930, 150), towers: 18, height: 22)],
    flocks: [(at: By(2, 420, 34), height: 30, radius: 30, birds: 9)],
),
```

Mistakes in it are named when the file is loaded.

## Where

`At(x, z)` is metres east and south. `By(line, at, side)` is beside a drop: its
number from 0, metres down its line, and metres to the left (+) or right (-) of
it, as for jumps. `turn` turns the front of a thing to the right, in degrees, from
straight down the line, or from south for `At`.

## Fields

| Field | Meaning |
| --- | --- |
| `drifts` | Height in metres of wind drifts beside the lines. None if left out. On Boilerplate, higher ones trip a skier who stops hard at speed |
| `scatter` | Things strewn by rule, see below |
| `places` | One thing each: `what`, `at`, and optionally `turn`, `size` and `sink` (metres into the snow) |
| `rows` | The same thing every few metres beside a line. `sides` are taken in turn |
| `shapes` | `Junction(spot, radius)`, `Rib(spot, length, half width, height, turn)`, `Knoll(spot, radius, height)`, `Creek(line, from, to, side, half width, depth)` |
| `lifts` | Gondolas. `towers` between the two stations, `height` of the ropes at a tower. `cabins: (74, 9)` gives the default spacing and starting offset in metres along each cable. Stagger the offsets where lines meet. Set `from_station: WestDock` or `to_station: WestDock` for the long rising roof and two boarding decks. Use `EastDock` for the unequal twin peaks. Use `Icehouse` for the valley vault and `Sugarhouse` for the raised lantern. Use `Crowbar` for a drive with a separate `CrowbarHut` in `places`. Each end defaults to `Station`. |
| `flocks` | Birds that circle over a spot |

A `scatter` rule says what (with weights), how many `per_hectare` where they stand
thickest, their `size`, and where:

- `height` above the sea and `slope` in degrees;
- `shelter` from -1 (a crest the wind sweeps) to 1 (a hollow);
- `groups: (width, share)`: they stand in groups this wide that cover this share of
  the ground, with room to ski between them;
- `off_line: (nearest, farthest)` from the middle of a marked line.

## Things

`size` of trees, rock and ice is their height in metres. Built things and fallen
wood have their real size at `size` 1.

| Kind | Names |
| --- | --- |
| Trees | `Fir`, `Sapling`, `Dwarf`, `Snag` (dead), `OldPine`, `Birch`, `Bush`, `Straw` |
| Fallen | `Log` |
| Rock | `Crag`, `Fin` (a row of blades, twice as long as high), `Needle`, `Chalk` (pillars), `PerchRock` (a skiable slab rising toward local −x) |
| Ice and snow | `Icefall` (more than twice as wide as high), `Serac`, `Lumps` (broken crust) |
| Houses | `Hut`, `RimeHut`, `CrowbarHut`, `Refuge`, `Barn`, `Chalet`, `Church` |
| Marks | `Bell`, `Mast`, `Cairn`, `Cross`, `Sign`, `Pole`, `Lantern`, `PaperLantern` |
| Of a lift, placed by `lifts` | `Station`, `WestDock`, `EastDock`, `Icehouse`, `Sugarhouse`, `Crowbar`, `GondolaTower`, `Cabin`, `Chair` (on the lines to the parks) |

A new kind needs a line in `Model` with what is solid about it, the half length and
width of its foot (`foot`) and whether it `lies` (`crates/firn-world/src/scenery.rs`),
and a mesh in `crates/firn-app/src/models`. Let whatever stands on the ground start a
little below 0: only what is below 0 is drawn down to lower snow.
`firn-app --capture models --out DIR` draws all of them.

## What the builder takes care of

- Solid things strewn by rule keep 12.5 m from every line and out of the way of
  jumps. Around the start of a drop they keep 60 m, and only a third is left.
- Rows leave a gap at jumps. Towers are spaced evenly between station ramps.
  Where a run or jump blocks a site, the whole lift shares the change in spacing.
  Towers follow each run’s clearing unless the lift specifies a fixed
  `setback` in metres. The masts grow over rises to clear both cabin lanes.
- The forest leaves room around things and under ropes, and houses stand on level
  ground dug into the slope.
- Nothing hangs over a slope. What stands goes on down to the lowest snow under its
  foot, also where a skier hits it. What lies (`Log`, `Lumps`, `Dwarf`)
  is tilted with the slope.
- A `Junction` softens the lip where two banked runs meet. It keeps the general
  fall of the slope and fades back to the original banks at its radius. Jumps
  are shaped later and keep their full lip.
- Drifts and ribs keep their edges under new snow. They fade out on pistes and in
  the opening of a drop, and leave a quarter of their height in the middle of a run.

What you place by hand is up to you. `cargo test --locked -p firn-world --lib`
names whatever is solid within 12 m of a line or in the way of a jump, and every
place where a lift hangs low.

## What is solid

Each model needs a shape the skier can touch. The simulation checks the body
and both skis from tip to tail.

- `Model::solids` lists posts and balls for trunks, rocks and buildings. A slow
  approach pushes the skier back. Faster hits cause a fall. The loose stones
  at the foot of a fin share their positions with the mesh.
- `Terrain::contacts` reports capsules for smaller props, course fixtures and
  lifts. Boards, guy wires and other spans are solid between their
  supports. A fallen log has solid roots and yielding twigs. `Straw`, `Bush`,
  `Sapling` and `Dwarf` branches brush the skier and slow them down. A `Dwarf`
  at least 2 m tall also has a solid trunk. Trail poles and lip flags give a
  knock. Each piece of `Lumps` can trigger a crust crack.
- The course nets, start and finish structures, cables, chairs and cabins
  use the same geometry or placement for drawing and collisions. Gate poles
  have their own spring response in `course::poles`.

The tests of the mountain sample solids and small props all over it
and check that the skier can hit them where the map puts them.
`the_small_parts_of_the_mesh_have_contacts` checks the centres of individual
stones, clumps of snow and branches against the shapes on the mountain. It also
checks how closely their feet meet the snow.
`hit_spans_and_spires_but_leave_space_above_and_below` skis into exposed parts
and through the gaps around them.
The walk over the mountain also compares the visible trees to the solid ones.

## Looking at it

```sh
cargo run --release -p firn-world --example chart > chart.ppm   # from above
cargo run --release -p firn-world --example sights              # what a skier passes
cargo run --release -p firn-app -- --capture line-1 --out DIR
```

`line-1` takes a picture from the player's own camera every 200 m down the first
drop. With `--frames 30` it also writes how long a frame took at each place.
`sights` counts, every 10 m, what is within 30 m and 200 m of the line, the longest
stretch without anything near, and how much of the snow in view has no shape.
