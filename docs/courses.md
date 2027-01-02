# Race courses

On Alderhorn choose **Bobbin** for slalom or **Pendulum** for giant slalom.
Both courses let you ski through the finish and on to Village Square.

## For a player

- Pick a race start. The skier stands in the start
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

`cargo run --release -p firn-world --example course` tells what to expect. It first
sends down a player: full stick from side to side, 0.2 to 0.3 s late, go held 60% of
the time, every turn misjudged by up to 0.4 m. Robots with a steady hand then show
what a good line is worth.

## How far apart gates stand

Measured on 2026-12-24 with `--example weave`: a robot holds the stick left and right
in turn on wide firm snow. How far a skier gets across depends on the time for one
turn and hardly on the speed, the pitch, or whether go is held:

| Seconds a turn | 0.6 | 0.8 | 1.0 | 1.2 | 1.5 | 1.8 |
| --- | --- | --- | --- | --- | --- | --- |
| Metres across | 0.6 | 1.1 | 1.8 | 2.7 | 4.4 | 6.8 |

That is about twice as far as before one turn went into the next at once. The pitch sets
the speed: in turns of 1.2 to 1.5 s it is 9 m/s on 6°, 15 on 9°, 19 on 12° and 22 on 15°.

Real slalom gates stand about 8 to 13 m apart, under a second a turn. **Bobbin** has 19 to
25 m from turn to turn and 31 at the delay gate, because a person also needs a quarter of
a second to react. **Pendulum** is a giant slalom with 42 to 53 m.

To set gates, take the speed there and give a turn about a fifth more time than the table
says for the metres across, with 0.6 m of room at each pole counted in. Then let the
player ski it.

## `courses`

A list in `data/mountains/alderhorn.ron`. Courses stand on the finished ground and never change it.

| Field | Meaning |
| --- | --- |
| `id` | Best times are kept under this and the id of the mountain |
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
cargo run --release -p firn-world --example weave           # how tightly turns can follow
VIEW=chase cargo run --release -p firn-app -- --capture course-1 --out DIR
```

The capture plays the whole game with a robot at the stick and takes pictures of the
start, the gates, a hit pole, the finish and the restart. `SKIP=11,2` lets it miss
two gates. `crates/firn-world/tests/all/course.rs` takes the boots through the gates
and past one on purpose to check the clock and penalty. Use the course example
to measure whether skiers can make the turns at speed.
