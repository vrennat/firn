# Terrain parks

## Big Air on Alderhorn

Choose **Big Air** at Village Square. Glide straight between the flags for
three jumps, or tuck for longer flights. For a first safety grab, let the
skis leave the first lip, pull the right stick down for about half a second
and release it. Restart from the top to lap the line, or follow the lanterns
right to the village.

The line shares Alderhorn's ground. Its groomed `entry` profile sets the
floor under the kickers and the pitch of the landings. The lips sit 100,
280 and 640 m from the start. Route sample zero is one metre out, so their
`at` values are 99, 279 and 639. After changing the profile, check
`alderhorn_big_air` for speed carried between jumps and regenerate the
mountain miniature.

## Standalone parks

A park is a place whose `ground` is `Lanes`. `data/mountains/park.ron` is one. The
other fields of the file are those of any place, see [mountains.md](mountains.md).

Lanes run side by side straight down the hill, from a flat shelf at the top (north)
to a bank at the bottom. Each lane is a list of parts, top to bottom. Nobody
writes down the shape of a jump: the builder lets two skiers down the lane, one who
glides with hands off and one in a tuck. It notes how fast they arrive, shapes the lip
for the first and the landing for both. So a steeper slope at the top changes every
jump below it.

After the last part the builder runs the lane out and then up a bank of 9 degrees, long
enough for the one in a tuck to come to rest without braking, if there is room. A lane
whose parts leave less than 35 m for the bank is refused. Nobody may cross the edge of
the map: that counts as a fall. So leave about 200 m below the last jump, and 300 m where
it lands steeply. Slopes after the last part are not needed.

## Why the landings are soft

What hurts is the speed into the snow, not the height of the jump. It is given as
a fall height: "as if stepping down this far onto the flat". A landing is a curve
on which every flight, short or long, comes down with the same fall height. Jumps
here promise 0.35 to 1 m. Skiers in the game began to fall from about 3 m on.

The usual skier, who glides, lands well past the top of the landing. The ground gets
firmer from there on, by the factor `late` for the one in a tuck, or a fifth
faster than the glide if that is more. It has to, because on ground that stays soft for
everyone, a little more speed carries very far.
It goes on until somebody in a tuck, a little faster still, has come down after a full
pop. No landing is steeper than 41 degrees.

A tuck is faster than a glide by a tenth on the small jumps and by up to a half on the
big ones, and flies up to three times as long. That is what limits the size of a jump: with too
much `air` or too low a `soft` the landing for the tuck gets so long and steep that it
no longer holds. Then the bench below tells of a fall. Less `air`, more `soft` or a
slower way in put it right. The biggest jumps promise about 0.6 m, to leave something for
tricks: the game softens a landing only for who is done turning.

## Try it

```sh
cargo run --release -p firn-world --example park            # skis every part 13 ways, about a minute
PLAN=1 cargo run --release -p firn-world --example park     # only sizes and speeds
LANE=2 ALL=1 cargo run --release -p firn-world --example park
PLACE=park,skyline cargo run --release -p firn-world --example jumps # every jump four ways
LANES=1 PLACE=park cargo run --release -p firn-world --example jumps # whole lanes, to a stop
PARK=my.ron cargo run --release -p firn-world --example park # a file, without building again
cargo run --release -p firn-app -- --capture park-2 --mountain park --out DIR
```

The bench tells the speed at the lip, time in the air, height over the snow,
distance, the fall height and the load of the landing, how far that is from the
best place to land, and falls. `SKI=powder` or `SKI=carver` changes the skis,
`WEATHER=0` to `3` the weather. The capture takes three pictures of every part from
the skier's camera: 35 m before it, at the lip and at the landing.
The jumps example comes in the way players do: gliding or in a tuck, with and without a
pop. `crates/firn-world/tests/all/jumps.rs` holds every jump of every place to that, on
boilerplate, the hardest snow. With `LANES=1` it skis each lane from the start and tells
how far before the edge of the map somebody stops who brakes, and who does not.

## `build`

Numbers for the whole park.

| Field | Meaning |
| --- | --- |
| `start` | Where every lane starts, m from the top edge |
| `push` | Speed at the start, m/s |
| `friction` | Of groomed snow and of the snow on natural lanes, for the glide |
| `press` | Most the snow presses back, in g on top of standing: on the way up to a lip, and in other bends |
| `slow` | Slowest skier a landing is made for, over the speed of the one who glides |
| `late` | How many times harder the one in a tuck lands |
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
| `air` | Seconds in the air for the one who glides. This sets the size |
| `soft` | Fall height of their landing, m |
| `width` | Half the width of the lip, m |
| `hollow` | How far the ground between lip and landing sinks, m. 0 is a table, more is a gap |
| `hip` | Landing that falls to one side, degrees: + to the skier's left |
| `spine` | Landing that falls away on both sides, degrees |
| `cliff: true` | Drops off the edge of the slope, without a way up to the lip. Pink dye and flags |
| `press: Some(g)` | A sharper takeoff than the rest of the park |

A step up is a high `lip` with little `air`, a step down a low `lip` with a lot.

## Marks and restart

Every lip has a flag on each side, a band of blue dye across the lip and lines up
both sides, a line along the top of the landing, a block on each side of the place
where a glide comes down, and lines from there to the end of the landing. A second pair
of flags stands beside the blocks, as from the lip the snow there is out of sight. They
come from the plan, so they move with the jumps. The dye keeps
the lip readable in a storm, when the snow around it has no shadows.

Holding restart takes a skier back to the run-in of the part they just tried, at the
speed they would have there. Parts that follow at once are taken together. Past the
last part it goes back to the top of the lane. A pin set by the player wins.
