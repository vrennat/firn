# Mountains and parks

Each place to ski is a file in `data/mountains`. Its name without `.ron` is the
place's id. The command line, settings, run logs and saved worlds use the id, so
do not change it later.

## Alderhorn

`alderhorn.ron` describes the home mountain. Its `stations` list maps each
boarding area to the runs it serves. A drop with `itinerary: true` follows
existing terrain. The `ways` join runs without adding starts to the map.
The two race courses use `through: true` so the descent continues past the
finish. The height generator lives in
`crates/firn-world/examples/heights/alderhorn.rs`.

## Add a place

1. Write `data/mountains/<id>.ron`. `firn.ron` is a complete example.
2. If the ground is a stored grid, write `data/mountains/<id>.heights` too.
3. Add `place!("<id>")` to `PLACES` in `crates/firn-world/src/mountain.rs`, or
   `place!("<id>", heights)` if there is a `.heights` file. The game lists places
   in this order. The first one stays first: old settings and run logs mean it.
4. Check it:

   ```sh
   cargo xtask world <id>                            # maps and views in evidence/<id>
   cargo test --locked -p firn-world --lib          # names any mistake in the file
   PLACE=<id> cargo run --release -p firn-world --example descents # and jumps, lines
   cargo run --release -p firn-app -- --capture drop-1 --mountain <id> --out DIR
   cargo run --release -p firn-app -- --capture over-south --mountain <id> --out DIR # all of it
   cargo run --release -p firn-app -- --capture line-1 --mountain <id> --out DIR # on the way down
   ```

   `cargo xtask world <id>` also writes `data/mountains/<id>.map`, the small
   model that the menu shows. Commit it. Run the command again when the shape has
   changed, or the tests will ask for it. `cargo xtask world all` does every place.

A world is built the first time somebody goes there, in 1 to 3 seconds, and saved
as `cache/<id>.bin`. It is built again when its files or the builder change.
Nobody has to raise a version or delete anything.

## Fields

Positions are metres east and south of the north-west corner. Heights are metres
above the sea. Unknown fields are errors.

| Field | Meaning |
| --- | --- |
| `name`, `about` | What the menu shows. `about` is one or two short sentences |
| `credit` | Who measured the ground, for real elevation data |
| `kind` | `Mountain` or `Park` |
| `size` | Length of each side of the square. A multiple of 32, from 320 to 4800 |
| `heights` | Lowest and highest ground |
| `seed` | Rock, forest and detail follow from this |
| `sun` | Degrees added to the compass bearing of the sun. 0 if left out |
| `trees` | `full` forest below one height, `none` above the other, `density` (1 is usual), and `south: Some((from, to))` where it thins out to the south |
| `ground` | `Ridge((..))`, `Stored((rain: 40, slides: 20))`, `Slope([(z, height), ..])` or `Lanes((..))`, see below |
| `relief` | `Some((detail, ridge, rock))`, how strong the invented detail is. Fitted to real mountains if left out |
| `drops` | Places to start with `name`, `note`, `at` and `line`. Optional fields include `facing` (bearing at the start), `on_piste`, `entry`, `run` and `itinerary`. |
| `ways` | Shaped ways without a start, as `(path, run)`: branches and shortcuts |
| `jumps` | Jumps beside the lines. `line` counts the drops from 0 |
| `bands` | Heights of layers of hard rock |
| `stamps` | Bowls, cliffs, rollers and so on, put on in order |
| `rails` | Rails, boxes and logs to slide on. See `docs/rails.md` |
| `shapes` | Pipes, quarterpipes, bowls and hips, see below |
| `laps` | `true` where lines are skied over and over: a restart goes to the top of the line one is on. Its last stretch is the way out, from where it goes back to the start one came from |
| `courses` | Race courses: gates and a clock on one of the drops. See `docs/courses.md` |
| `scenery` | Huts, crags, lifts, lone trees, birds, drifts. See `docs/scenery.md` |

Use `itinerary: true` to mark another way down the same snow. The map draws
the line and lifts can serve the start. It leaves the drifts, trees and other
obstacles in place along the entire line, including at both ends. Check the
start, finish and every turn. Leave out `entry`, `run` and `on_piste`.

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
`groomed: true` for a piste.

A skier who does not steer well yet needs room: give a steep start a mouth of 40 m or
more to each side, and point it where the ground falls. `--example mountain` with
`PLACE=<id>` counts how often blind stick patterns fall.

## Ground

- `Ridge` draws a ridge along the north side with one face down to a valley in the
  south, from a few curves. Only this kind takes the `Piste` stamp and `on_piste`.
- `Stored` starts from the grid in `<id>.heights`: raw little-endian `u16`, a
  square of posts, rows from north to south, no header. 0 stands for the first of
  `heights` and 65535 for the second. The game uses a post every 8 m, so
  `size / 8 + 1` posts to a side is best. Any other number is resampled. `rain`
  and `slides` are rounds of erosion, and 0 leaves the shape alone.
- `Lanes` is a terrain park: lanes of jumps side by side down a small hill, see
  [parks.md](parks.md). Every lane becomes a drop, so leave out `drops`, `ways`,
  `jumps`, `bands` and `stamps`.
- `Slope` is one even hillside, the same from west to east: heights at a few
  distances from the north edge, with a smooth curve through them. For parks.

All kinds but `Lanes` then get the same erosion, detail, stamps, entries, runs, ways and
jumps, in that order.

The land outside the square, the weather and the haze were made for a valley at
1642 m. They move up or down with the lower of `heights`, so any place has snow
in its valley.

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

The size of the superpipe follows the rules of the World Cup: walls of 22 feet
(6.7 m), 19 to 21 m from lip to lip, 18 degrees give or take one, more than 150 m to
ride and level decks of 8 m. Ours is 330 m long with decks of 12 m
([FIS, HP Venue Requirements](https://assets.fis-ski.com/f/252177/83cfe3584c/hp-venue-requirements.pdf)).
The steepness of the top of the wall is not in there. 82 degrees is our choice.

`cargo run --release -p firn-world --example walls` sends a robot with two keys down
every drop of `halfmoon` (or `PLACE=<id>`) and prints each time up a wall.
`--capture walls-1 --mountain halfmoon` films it, and with `COST=1` times every frame of
it. `--example laps` sends robots that
press late, sometimes too early and with go held a third of the time, and counts airs,
height, seconds between them and bails. `DROP`, `RIDES` and `SKI` choose, `SHOW=3`
prints every hit of one of them and `RUN=file.csv` skis the keys of a played run.

## In the menu

The list of mountains shows, for each place, its model with the lines on it, the
name, `kind`, top height, vertical, length, `about`, the names of the drops and the
`credit`. All of it comes from these files, so a new place needs no other work. The
model is turned so that the lines run towards the viewer.

A `.map` file holds 161 by 161 posts, rows from north to south. First come their
heights as little-endian `u16`, in steps of 0.1 m from 100 m below the lower of
`heights`. Then comes a byte for each: three bits for forest, three for rock and
two for groomed snow. That is 78 KB for a place of any size.

## What it costs

| | Mount Firn (3.2 km) |
| --- | --- |
| First visit, building the ground | 1.6 s |
| Later visits, reading it from `cache/` | 0.16 s |
| Laying the snow, every time | 0.3 s |
| Saved world | 13 MB |

Only one place is in memory at a time: 98 MB for Mount Firn. macOS keeps memory
that was freed for a while, so the process grows by about 13 MB with every change
of place or snow and levels off near 1 GB after a hundred.

## Keeping a place as it is

`cargo run --release -p firn-world --example checksum <id>` prints checksums of
the built world: ground, trails, skyline, trees and rocks, the snow of each
weather, rails and scenery, and where a fallen skier goes on. Run it before and
after a change to the builder. Recorded runs only replay on the ground they were
skied on.

macOS, Windows and Linux print the same numbers. That holds because `firn-world` and
`firn-sim` take `hypot`, `tan` and the like from `firn_sim::math` and never from the
C library of the system, where the last digit differs. Lint refuses those, see
`crates/firn-world/clippy.toml`.
