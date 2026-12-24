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
still worth finishing. Two seconds is more than any gate saves: robots that skip one,
two or three gates on purpose are 1.5 to 5 s slower than those that make them all.

Ten runs of the same good robot, pushing all the way, whose line wanders by up to
0.35 m each time in other places: Short Fuse 45.13 to 56.57 s (mean 48.4, standard
deviation 3.7 s), four of ten without a miss. Long Reach 36.99 to 37.28 s (mean 37.1,
0.1 s), all clean. "Clean" goes by the easy
rule for gates above. Of 72 robots with different lines 38 are clean on Short Fuse and
39 on Long Reach. If the middle between the feet had to be 0.2 m inside the pole, it
would be 27 and 33, and the best clean runs a second slower: 45.3 instead of 44.5 s and
37.6 instead of 36.5 s. A robot that never pushes makes every gate, in 57.6 and 45.3 s.

## How far apart gates stand

Measured on 2026-12-24 with `--example weave`: a robot holds the stick left and right
in turn on wide firm snow. How far a skier gets across depends on the time for one
turn and hardly on the speed (7 to 26 m/s), the pitch, or whether go is held:

| Seconds a turn | 1.0 | 1.2 | 1.5 | 1.8 | 2.2 |
| --- | --- | --- | --- | --- | --- |
| Metres across | 0.9 | 1.3 | 2.4 | 4.3 | 8.2 |

Real slalom gates stand about 8 to 13 m apart, which is under a second a turn. This
skier gets less than a metre across in that time, so a real slalom cannot be skied
here. **Short Fuse** is a slalom in its figures and its poles, with 26 to 36 m from
turn to turn and a turn every 1.7 to 2.1 s. **Long Reach** is a giant slalom with 42
to 54 m and a turn every 1.9 to 2.6 s.

To set gates, take the speed there, and give a turn at least a tenth more time than
the table says for the metres across, plus 0.6 m of room at each pole.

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
| `splits` | Numbers of the gates after which the time is taken |
| `set` | The figures, from the top |

| Figure | What it is |
| --- | --- |
| `Open(count, step, swing, drift)` | Gates across the hill: `step` metres down from turn to turn, `swing` metres across. `drift` moves the course to the left from gate to gate |
| `Flush(count, step)` | Gates in line with the hill. Two make a hairpin, three or more a flush |
| `Delay(step, out)` | A gate on the same side as the one before, `out` metres from the middle |

A change of `step` where the slope changes is a change of rhythm. A course that does
not fit its run, or a split at a gate that is not there, is named when the file is
read. When a gate moves, old best times no longer count. Restart goes to the start
gate; a pin set by the player still wins.

## Try it

```sh
cargo run --release -p firn-world --example course          # 72 robots and ten good runs on each
GATES=1 COURSE=1 cargo run --release -p firn-world --example course # speed and room at every gate
PLACE=my.ron cargo run --release -p firn-world --example course     # a file, without building again
cargo run --release -p firn-world --example weave           # how tightly turns can follow
VIEW=chase cargo run --release -p firn-app -- --capture course-1 --mountain clatter --out DIR
```

The capture plays the whole game with a robot at the stick and takes pictures of the
start, the gates, a hit pole, the finish and the restart. `SKIP=11,2` lets it miss
two gates. `crates/firn-world/tests/course.rs` holds the courses to what is said here.
