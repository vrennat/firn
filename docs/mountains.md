# Mountains

Alderhorn is home and hosts the public mountain. The native game also offers
Horseshoe under Visit. Each mountain has a stable ID (`alderhorn` or
`horseshoe`) for remembered drops, pins, logs and cached worlds. Start every
race ID with the mountain ID and a slash so best times stay separate.

Each mountain has three base files in `data/mountains`. The RON describes the
runs, the `.heights` file holds the starting ground and the `.map` file is
the relief in the menu. The Test Hill needs none of these.

## Horseshoe

Keel and Sounding leave The Crown together, split around a fin and meet
on The Perch. Walkaround avoids Keel's step. Keel and the start on
The Perch follow the west shore to West Dock. Sounding turns east at
the fork to East Dock. Keep Keel at 0, Sounding at 1 and The Perch at 2.
Append new starts to preserve the indices of saved pins.

Bowline, Anchor and East Rim leave The Crown toward the North Comb
and finish at East Dock. Bowline follows the rock rib to the right at
the first fork. Its points must progress south because the ground follows
the line as a function of z. Keep the three exits descending together
above the split. The ridge separates Anchor from Bowline. Both
docks have a direct lift to The Crown. The west line has 24 towers and
the east line has 28, each between two 26 m leads. Check their spacing
and the clearance under both cabin tracks on the settled snow after
changing a run or a pad.

Shore Pine (6) leaves West Dock and passes the lone pine on Long Spur.
Lakeside (7) starts at East Dock and crosses the old mill bench. Both
turn south through the same arch at Icehouse. Two shuttles climb back
to the docks, with 17 towers to the west and 16 to the east. The last
turns must clear the first two towers on each shore. Keep the green
line below 17 degrees over any 24 m of the route.

The Slab Lift crosses the west shoulder from West Dock to Crowbar.
Pry (8) curls round a wind scoop under the ridge. From East Dock the
Sugar Lift reaches Sugarhouse. Sugar Bush (9) banks through two bends
in Sap Creek. Both routes return to the dock they left.

The Twins uses a second survey in `data/mountains/twins.heights`. Starting
at (1400, 1800), each of 701 rows has 601 posts, 4 m apart west to east.
Each post is two little-endian u16s, elevation above 1500 m in 4 cm steps
and blend weight from 0 to 65535. Zero leaves a marked run untouched.
The generator for the base heights leaves this survey alone.

Each basin in `horseshoe/twins.rs` floods out from its seed up to its own
level. Both the lake (0) and the pond (1) start at 1820 m. Keep a dry
divide above Icehouse. On the islands and dry ground, `Terrain::water`
returns `None`. Elsewhere it gives the basin, level and depth in metres.
`World::snow_bed` always samples the bed. Keep the order of `Terrain::shore`
stable as it settles ties between safe places for a skier to stand.

The generator in `crates/firn-world/examples/heights/horseshoe.rs` shapes
the basin and chutes. The two-metre grid in `crates/firn-world/src/horseshoe.rs`
holds the lip and landing, the stopping shelf and the terminal pads.
Regenerate the heights first, copy the printed bounds into the RON and
build the map before running the checks. Keep the outlet at the south
edge on the same elevation scale (1624 to 3986 m). Changing either end
rounds the heights everywhere and can shift the snow bands on The Crown.

```sh
cargo run --locked -p firn-world --example heights -- horseshoe
cargo xtask world horseshoe
cargo test --locked -p firn-world --lib horseshoe
PLACE=horseshoe WEATHER=0 PACE=20 PUSH=1 cargo run --locked -p firn-world --example descents
cargo run --release --locked -p firn-app --bin firn-app -- --place horseshoe
```

## Alderhorn

Its `stations` list maps each boarding area to the runs it serves. A drop with
`itinerary: true` follows existing terrain. The `ways` join runs without adding
starts to the map. The height generator lives in
`crates/firn-world/examples/heights/alderhorn.rs`.

## Change it

1. Edit `data/mountains/alderhorn.ron`. For the large shape of the land, edit the
   height generator and run `cargo run --release -p firn-world --example heights`.
2. Look at it:

   ```sh
   cargo xtask world                                 # maps and views in evidence/alderhorn
   cargo test --locked -p firn-world --lib           # names any mistake in the file
   cargo run --release -p firn-world --example descents # and jumps, lines, flats
   cargo run --release -p firn-app -- --capture drop-1 --out DIR
   cargo run --release -p firn-app -- --capture over-south --out DIR # all of it
   cargo run --release -p firn-app -- --capture line-1 --out DIR # on the way down
   ```

`cargo xtask world` also writes `alderhorn.map`. Commit it. Run the command again
when the shape has changed, or the tests will ask for it.

The world is built the first time the game starts and saved as
`cache/alderhorn.bin`. It is built again when its files or the builder change.
Nobody has to raise a version or delete anything.

Tests that need ground which Alderhorn does not have write a small mountain of
their own and read it with `Mountain::parse`.

## Fields

Positions are metres east and south of the north-west corner. Heights are metres
above the sea. Unknown fields are errors.

| Field | Meaning |
| --- | --- |
| `name`, `about` | What the menu shows. `about` is one or two short sentences |
| `size` | Length of each side of the square, a multiple of 32 |
| `heights` | Lowest and highest ground |
| `seed` | Rock, forest and detail follow from this |
| `sun` | Degrees added to the compass bearing of the sun. 0 if left out |
| `trees` | `full` forest below one height, `none` above the other, `density` (1 is usual), and `south: Some((from, to))` where it thins out to the south |
| `relief` | `(detail, rock)`, how strong the invented detail is |
| `stations` | Meeting points with `name`, `at` and the drops they serve |
| `drops` | Places to start with `name`, `note`, `at` and `line`. Optional fields include `facing` (bearing at the start), `freestyle`, `entry`, `run` and `itinerary` |
| `ways` | Shaped ways without a start, as `(path, run)`: branches and shortcuts |
| `jumps` | Jumps beside the lines. `line` counts the drops from 0 |
| `stamps` | Cliffs, spines, rollers and so on, put on in order |
| `rails` | Rails, boxes and logs to slide on. See [rails.md](rails.md) |
| `shapes` | Pipes, quarterpipes, bowls and hips, see below |
| `courses` | Race courses: gates and a clock on one of the drops. See [courses.md](courses.md) |
| `scenery` | Huts, crags, lifts, lone trees, birds, drifts. See [scenery.md](scenery.md) |

Use `itinerary: true` to mark another way down the same snow. The map draws
the line and lifts can serve the start. It leaves the drifts, trees and other
obstacles in place along the entire line, including at both ends. Check the
start, finish and every turn. Leave out `entry` and `run`.

`line` lists the corners of the suggested way down after the start. Lines may run
in any direction. `entry` lays a graded, banked floor from the start:
half `width`, `bank` at the edge, and a `profile` of (distance along the first
bearing, height) from behind the start to the natural ground. `run` shapes a floor
along the rest of the line: half `width`, `bank`, `even` (steps shorter than this
are smoothed), `clear` (no trees, rocks or strewn scenery this far to each side),
`pitch: Some((8, 34))` (cut and fill the hill so that the line falls between these
degrees all the way, with its start and end where they were), `mouth: Some((46, 10,
340))` (a wider opening: half width and bank at the start, and after how many metres
it has narrowed to the rest; nothing stands within 1.6 half widths there) and
`groomed: true` for a piste. At a shared dock, `aprons: (36, 0)` leaves
the first 36 m to the station grade. The second number reserves space
at the finish. Both default to zero.

A skier who does not steer well yet needs room: give a steep start a mouth of 40 m or
more to each side, and point it where the ground falls. `--example mountain` counts
how often blind stick patterns fall.

## Ground

`alderhorn.heights` is raw little-endian `u16`, a square of posts, rows from north
to south, no header. 0 stands for the first of `heights` and 65535 for the second.
There is a post every 8 m, so `size / 8 + 1` posts to a side. Detail, stamps, entries,
runs, ways, scenery shapes and jumps follow in that order. Then every hollow is filled
so that a slow skier is not caught in one. The beds of the pipes and the speed run
White Arrow are cut last.

The land outside the square, the weather and the haze were made for a valley at
1642 m. They move up or down with the lower of `heights`.

## Curved walls

The ground has a post every 2 m and one height for each place. A wall of 82 degrees
needs more, so pipes and bowls are not in the grid. Each entry of `shapes` is an exact
curve that lies over it (`crates/firn-sim/src/transition.rs`). Skis touch that curve
itself, with no steps at any scale. The builder grades the hill under and around a
shape, piles snow up to its decks and keeps trees away.

```ron
(
    name: "Superpipe",
    at: (200, 88, 1777.44),      // middle of the floor where it begins, with its height
    bearing: 180,                // the way down it
    pitch: 17,                   // of the floor, degrees
    form: Pipe(floor: 5.2, length: 190),
    wall: (height: 6.7, radius: 6.6, steep: 82, ease: 1.2, lip: 0.16),
    deck: 8,                     // level snow behind the lip
    ends: (18, 14),              // over this length the walls rise and sink away
),
```

| `form` | Shape |
| --- | --- |
| `Pipe(floor, length)` | Two walls with a flat between them. `wander: Some((side, wave))` lets it swing like a stream. `twin: Some(apart)` puts two side by side with a spine between |
| `Quarter(width, floor)` | One wall across the way |
| `Bowl(floor, open: (from, to))` | A round wall that is left open over some bearings. `floor` is the radius of the flat |
| `Hip(angle, length, nose)` | Two walls that meet at a corner |

`wall` is the section: the floor turns up over `radius` until it is `steep` and goes
straight on to `height` over the floor. `ease` is the length over which the bend
begins and ends, so that a skier feels it come. `lip` is the radius of the rounded
corner at the top: 0.16 m is a cut lip, 1.5 m and more is a natural bank. A wrong
size, such as a bend that ends above the lip, is named when the game starts.

The section of Spillway follows the rules of the World Cup: walls of 22 feet (6.7 m)
([FIS, HP Venue Requirements](https://assets.fis-ski.com/f/252177/83cfe3584c/hp-venue-requirements.pdf)).
The steepness of the top of the wall is not in there. 82 degrees is our choice.

`cargo run --release -p firn-world --example walls` sends a robot with two keys down
Spillway and prints each time up a wall. `--capture walls-9` films it, and with
`COST=1` times every frame of it. `--example laps` sends robots that press late,
sometimes too early and with go held a third of the time, and counts airs, height,
seconds between them and bails. `RIDES` and `SKI` choose, and `SHOW=3` prints every
hit of one of them.

## Big Air

Glide straight between the flags for three jumps, or tuck for longer flights.
The groomed `entry` profile sets the floor under the kickers and the pitch of the
landings. The lips sit 100, 280 and 640 m from the start. Route sample zero is one
metre out, so their `at` values are 99, 279 and 639. After changing the profile,
check `alderhorn_big_air` for speed carried between jumps and write the small model
again.

## In the menu

The map shows the small model with the lines on it, and the name, `about` and the
names of the drops from the file.

`alderhorn.map` holds 289 by 289 posts, rows from north to south. First come their
heights as little-endian `u16`, in steps of 0.05 m from 100 m below the lower of
`heights`. Then comes a `u16` for each with forest, rock, groomed snow, piste and
cliff.

## Keeping it as it is

`cargo run --release -p firn-world --example checksum` prints checksums of
the built world: ground, trails, trees and rocks, the snow of each
weather, rails and scenery, and where a fallen skier goes on. Run it before and
after a change to the builder.
