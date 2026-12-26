# Terrain parks

A park is a place whose `ground` is `Lanes`. `data/mountains/park.ron` is one. The
other fields of the file are those of any place, see [mountains.md](mountains.md).

Lanes run side by side straight down the hill, from a flat shelf at the top (north)
to one bank at the bottom. Each lane is a list of parts, top to bottom. Nobody
writes down the shape of a jump: the builder lets a skier glide down the lane with
hands off, notes how fast they arrive, and shapes the lip and the landing for
that speed. So a steeper slope at the top changes every jump below it.

## Why the landings are soft

What hurts is the speed into the snow, not the height of the jump. It is given as
a fall height: "as if stepping down this far onto the flat". A landing is a curve
on which every flight, short or long, comes down with the same fall height. Jumps
here promise 0.35 to 1 m. Skiers in the game began to fall from about 3 m on.

The usual skier lands well past the top of the landing. From 20 % slower to 5 %
faster is just as soft. Faster than that the ground levels out little by little: it
gets firmer, up to 2.3 times the fall height at 35 % too fast. It has to, because on
ground that stays soft for everyone, a little more speed carries very far. No landing
is steeper than 41 degrees, so the end of the biggest ones is harder than that.

Who tucks all the way down the step line or the table line gets to the last jump half
as fast again as it is made for, flies past the landing and falls. A full tuck off
the big air is the limit: it holds, but lands like a fall of 3.3 m. Everywhere else a
full tuck lands clean.

## Try it

```sh
cargo run --release -p firn-world --example park            # skis every part 13 ways, about a minute
PLAN=1 cargo run --release -p firn-world --example park     # only sizes and speeds
LANE=2 ALL=1 cargo run --release -p firn-world --example park
PARK=my.ron cargo run --release -p firn-world --example park # a file, without building again
cargo run --release -p firn-app -- --capture park-2 --mountain park --out DIR
```

The bench tells the speed at the lip, time in the air, height over the snow,
distance, the fall height and the load of the landing, how far that is from the
best place to land, and falls. `SKI=powder` or `SKI=carver` changes the skis,
`WEATHER=0` to `3` the weather. The capture takes three pictures of every part from
the skier's camera: 35 m before it, at the lip and at the landing.
`crates/firn-world/tests/all/park.rs` checks one unassisted lap of the first
lane and the restart points. Use the park example to tune the other approaches.

## `build`

Numbers for the whole park.

| Field | Meaning |
| --- | --- |
| `start` | Where every lane starts, m from the top edge |
| `push` | Speed at the start, m/s |
| `friction` | Of groomed snow and of the snow on natural lanes, for the glide |
| `press` | Most the snow presses back, in g on top of standing: on the way up to a lip, and in other bends |
| `range` | Slowest and fastest skier a landing is soft for, and the fastest who still lands on it, over the usual speed |
| `late` | How many times harder the last of them lands |
| `steady` | Straight run to a lip: seconds, and at least this many metres |
| `step` | Drop just behind a lip, m |
| `shoulder` | How gently the sides of a takeoff fall away, m per m of height |

`ridge` is the height of the piled snow between lanes, `sides` how the open ground
beside the lanes rises (metres at 100 m).

## Lanes

`name`, `tagline`, `level` (`Green`, `Blue`, `Red`, `Black`), `x` (metres from the
west edge to the middle), `half` (half the width), `drop` (how much lower the foot
is), `natural: true` for ungroomed snow, and `parts`. Each lane becomes a drop in
the menu. Neighbours should lose height at about the same rate: the bench prints
the steepest bank between each two. Keep it below 64 degrees.

| Part | What it is |
| --- | --- |
| `Slope(deg, m)` | Plain slope. Negative goes up |
| `Jump((..))` | Everything with a lip and a landing, see below |
| `Rollers((name, count, pitch, beat, lift))` | Waves, `beat` seconds apart. `lift` 1 just takes the weight off the skis |
| `Turns((name, count, pitch, bank, sweep))` | Banked turns. The usual skier rides where the snow is `bank` degrees steep |
| `Hits((name, count, pitch, beat, side, width, soft))` | Small kickers left and right in a shallow gully |
| `Garden((name, pitch, length, rails: [..]))` | Firm, even snow with rails and boxes on it. See `docs/rails.md` |
| `Pipe((..))`, `Wall((..))` | A halfpipe and a quarterpipe, in `park/pipe.rs` |

A `Jump` has a `name` and:

| Field | Meaning |
| --- | --- |
| `lip` | Direction the lip throws, degrees above level |
| `air` | Seconds in the air for the usual skier. This sets the size |
| `soft` | Fall height of the landing, m |
| `width` | Half the width of the lip, m |
| `hollow` | How far the ground between lip and landing sinks, m. 0 is a table, more is a gap |
| `hip` | Landing that falls to one side, degrees: + to the skier's left |
| `spine` | Landing that falls away on both sides, degrees |
| `cliff: true` | Drops off the edge of the slope, without a way up to the lip. Pink dye and flags |
| `press: Some(g)` | A sharper takeoff than the rest of the park |

A step up is a high `lip` with little `air`, a step down a low `lip` with a lot.

## Marks and restart

Every lip has a flag on each side, a band of blue dye across the lip and lines up
both sides, a line along the top of the landing and a block on each side of the best
place to land. They come from the plan, so they move with the jumps. The dye keeps
the lip readable in a storm, when the snow around it has no shadows.

Holding restart takes a skier back to the run-in of the part they just tried, at the
speed they would have there. Parts that follow at once are taken together. Past the
last part it goes back to the top of the lane. A pin set by the player wins.
