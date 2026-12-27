# Race courses

A place can have race courses: gates down a groomed run, a clock and a best time.
Clatter Hill (`data/mountains/clatter.ron`) has two. Free skiing everywhere else
stays without any score.

## For a player

- Pick **Clatter Hill** and one of its two starts. The skier stands in the start
  gate. The hill gets you going, the clock starts at the wand.
- Ski between the two poles of every gate, red and blue in turn. The thick pole is
  the one to turn around, and the blue dye on the snow is a tidy way down.
- A gate counts when the middle between your feet passes between the poles, or up to
  0.25 m outside. So one ski on the wrong side of a pole is forgiven. In a real race
  that is a straddle and a miss.
- Poles bend over and spring back with a clack. Hitting one costs nothing.
- A missed gate is shown at once and adds 2 seconds. The run goes on.
- At two places on the way and at the finish you see how far you are behind (+) or
  ahead of (-) your best run, which is kept for the next time you play.
- A fall ends the run: the clock goes away until you restart.
- Hold restart to stand in the start gate again, with the clock ready.

A missed gate costs time and does not end the run, so that a run with one mistake is
still worth finishing. Two seconds is more than any gate saves: robots that skip one to
five gates on purpose are 1.5 to 9 s slower than those that make them all.

On a race hill the air is still and the snow is firm whatever the weather, so times can
be compared. The player's first run on Short Fuse was on the storm day, with 11 m/s of wind
mostly in his face. Played again, his own stick and R2 give 26 to 30 km/h in that wind
and 37 to 40 without it.

## What to expect

`--example course` first sends down a player: full stick from side to side, 0.2 to 0.3 s
late, go held 60% of the time, every turn misjudged by up to 0.4 m. 100 runs on each
course, measured on 2026-12-24:

| | Finish | Without a miss | Gates missed a run | Time, penalties included | At the gates |
| --- | --- | --- | --- | --- | --- |
| Short Fuse | 100 | 36 | 0.9 of 28 | 49.2 to 58.1 s, mean 52.3, standard deviation 2.0 | 43 to 59 km/h |
| Long Reach | 100 | 27 | 1.2 of 15 | 44.7 to 53.3 s, mean 47.7, standard deviation 2.0 | 48 to 69 km/h |

On Short Fuse the misses are spread over the whole course, at most one run in ten at any
gate. A player who leaves 0.4 m less room at every pole misses 1.6 gates a run and gains
nothing (mean 52.6 s). One who leaves 0.4 m more is 2.2 s slower (54.5 s).

Robots with a steady hand show what a good line is worth. On Short Fuse the closest one
takes 37.6 s, those with 0.4 to 0.8 m more room 40.1 to 42.1 s, and one that never pushes
47.3 s. Only 55 of 144 make every gate there. On Long Reach it is 36.4 s, and 45.3 s
without a push.

"Without a miss" goes by the easy rule for gates above.

## How far apart gates stand

Measured on 2026-12-24 with `--example weave`: a robot holds the stick left and right
in turn on wide firm snow. How far a skier gets across depends on the time for one
turn and hardly on the speed, the pitch, or whether go is held:

| Seconds a turn | 0.6 | 0.8 | 1.0 | 1.2 | 1.5 | 1.8 |
| --- | --- | --- | --- | --- | --- | --- |
| Metres across | 0.6 | 1.1 | 1.8 | 2.7 | 4.4 | 6.8 |

That is about twice as far as before one turn went into the next at once. The pitch sets
the speed: in turns of 1.2 to 1.5 s it is 9 m/s on 6°, 15 on 9°, 19 on 12° and 22 on 15°.

Real slalom gates stand about 8 to 13 m apart, under a second a turn. **Short Fuse** has
18.5 to 25 m from turn to turn, 31 at the delay gate, and a turn every 1.3 to 2 s, because
a person also needs a quarter of a second to react. With 30 gates at 17 to 24 m only 2 of
40 runs by the player above were clean. The course changes its rhythm with the hill: round
turns on 9.5°, quick ones and a hairpin on 7°, the steep pitch of 11.5° with rounder turns
and a delay gate, then 7.5° with a flush and two last quick gates. **Long Reach** is a giant slalom with 42
to 54 m and a turn every 2.3 to 3 s.

To set gates, take the speed there and give a turn about a fifth more time than the table
says for the metres across, with 0.6 m of room at each pole counted in. Then let the
player ski it.

## `courses`

A list in the place's file. Courses stand on the finished ground and never change it.

| Field | Meaning |
| --- | --- |
| `id` | Best times are kept under this and the place's id |
| `drop` | The drop whose line it follows, counted from 0 |
| `style` | `Slalom`: single poles. `Giant`: pairs of poles with a panel |
| `wand`, `first`, `last` | Metres from the start to the wand, on to the first gate, and from the last gate to the finish |
| `gate` | Metres between the two poles of a gate |
| `half` | Half the width of the run that gates may stand on, m |
| `penalty` | Seconds added for a missed gate |
| `splits` | Gate numbers after which the time is taken, in increasing order. Count from 1 and leave at least one gate after the last split |
| `set` | The figures, from the top |

| Figure | What it is |
| --- | --- |
| `Open(count, step, swing, drift)` | Gates across the hill: `step` metres down from turn to turn, `swing` metres across. `drift` moves the course to the left from gate to gate |
| `Flush(count, step, long, across)` | Gates in line with the hill, `long` metres from pole to pole. Two make a hairpin, three or more a flush. The upper pole stands `across` metres to the side the way leads to |
| `Delay(step, out)` | A gate on the same side as the one before, `out` metres from the middle |

Leave `across` at 2 or so. With 0 the two poles stand behind each other and look like one
from behind the skier. The way through is also narrower: with gates 15 m long the player
missed 27 of 80 hairpin gates at 0 and none at 2.

A change of `step` where the slope changes is a change of rhythm. A course that does
not fit its run, or a split at a gate that is not there, is named when the file is
read. When a gate moves, old best times no longer count. Restart goes to the start
gate; a pin set by the player still wins.

## Try it

```sh
cargo run --release -p firn-world --example course          # the player and the robots on each
GATES=1 COURSE=1 cargo run --release -p firn-world --example course # speed and room at every gate
PLACE=my.ron cargo run --release -p firn-world --example course     # a file, without building again
cargo run --release -p firn-world --example weave           # how tightly turns can follow
VIEW=chase cargo run --release -p firn-app -- --capture course-1 --mountain clatter --out DIR
```

The capture plays the whole game with a robot at the stick and takes pictures of the
start, the gates, a hit pole, the finish and the restart. `SKIP=11,2` lets it miss
two gates. `crates/firn-world/tests/all/course.rs` takes the boots through the gates
and past one on purpose to check the clock and penalty. Use the course example
to measure whether skiers can make the turns at speed.
