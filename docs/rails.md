# Rails, boxes and logs

A rail is a few numbers in the mountain's file. From them come the line the skis slide
on, the heap of snow in front of it, its dye and what is drawn. Nothing is scored.

- Physics and play: `crates/firn-sim/src/grind/`
- Placing, snow and robots: `crates/firn-world/src/rails/`
- Drawing: `crates/firn-app/src/rails.rs`, the stance in `character/slide.rs`

## Playing

| Do this | What happens |
| --- | --- |
| Ski up the heap toward the rail | In the last moments the skier is eased sideways over it. Up to about 40 cm or 10° off is made up for |
| Nothing | Slide straight. On a thin bar one ski can carry the skier |
| Left stick sideways or A / D | Turn the skis. A stronger push turns faster. The load on the skis slows the start and stop |
| Let go | The skis finish slowing down and keep their angle |
| Hold hard to one side | Slide off that side while turning. A box gives you longer to turn |
| Left stick forward or back | Press the tips or tails. Across a thin rail, ease off as the skier leans to recover balance |
| Hold from the lip with a pop | The spin starts in the air and continues on the rail |
| Steer onto the feature without a pop | The first 0.3 s of contact line up the skis. After that a held stick turns them |
| Release Space or flick the right stick from down to up | Pop straight up, and back onto the rail if there is any left below. Load longer for a higher pop. The window runs from contact to 0.08 s after the end |
| The same with the left stick or A / D held to a side | Pop off to that side, and a spin goes on. Near the end the jump goes straight on and only the spin goes along |
| Slow down (S, Shift, left trigger) | Slow down |

A loaded ski resists sideways speed and drifts inward at up to 0.64 m/s on a
narrow rail and 0.13 m/s on a wide deck. The hold starts to ease after 0.25 s
at full stick on a narrow top or 0.56 s on a wide one. It fades over 0.18 s.
A gentler push takes longer. Up to three quarters of the stick only turns.

Each ankle responds to where the rail bears on that ski. A long press
uses up the hip movement that can bring the skier back over the rail.
A wide box leaves more room to shift pressure under the boots. Small
variations in effort come from the run seed and the tick of first contact.
The drawn skier follows the loads and joint moments.

A crouch keeps the skis on the rail while winding up a pop.
The left stick picks the side of the pop over a short while
after the flick, because two thumbs never move at once (`pick`): it counts if it is over
for 0.05 s and came over at the latest 0.12 s after the flick. Let go before the flick, or
up to 0.05 s after it, and the pop goes straight up. A pop near the end goes straight on
(`short`): it gets no sideways speed with less than 0.35 of a jump of rail left, about
0.25 s, and all of it with 0.6 of one, so a 270 out is not pushed off its line. Skis that
swing past straight on a thin rail have nothing to push off from. A pop asked for then
comes at once all the same: the hidden hand gives it the speed that the legs cannot, and
no more. So the skier is off the rail about 0.3 s after the flick, whatever the skis were
doing. A pop off the lip in which the skis brush the rail on the way up is still a jump
onto it, also from soft snow with the boots up to 0.3 m below it (`BELOW`): the tips lift
them over its end. A skier who has nearly stopped on a rail steps down by themselves, to
the side of the stick and to the left without it, and lands looking along the rail.

A stick held over the end carries the turn into the air. After a release the skis
keep their angle until the last 0.12 s on the rail, or until the end
if the skier popped onto it. They then line up for snow, forward or switch.

A spin off a rail is called after what was turned in the air, not on the rail: every half
turn of which they did about two thirds or more. A 270 out is a 180 by that.

Skis that are light in a turn or a hop cannot push off from a rail that bends away under
them. As much of that push as they lack is made up for, to the side only, so a held spin
gets round the bends of the S-rail at the speeds at which a skier who does nothing stays on
it. Above about 13 m/s the bend throws off both.

Help only ever acts across the way the skier goes, so a rail never adds speed:
`a_rail_never_pushes_along`. Skis against the side of a rail are stopped or pushed
off. Only a hit faster than 6 m/s (`trip`) is a fall. All numbers are in
`grind/tuning.rs`, what the left stick means is in `grind/turning.rs`.

Freight Yard has lines of them, and Juniper Park has low boxes to warm up on.

## Writing one

They go in the list `rails:` as `(at: (x, z), turn: 0, rail: (..))`, `turn` in degrees
with 0 south and 90 east:

```ron
(at: (2896, 4050), turn: 0, rail: (name: "Flat rail", style: Square, width: 0.1, height: 0.4, legs: [(long: 9)])),
```

Trees, rocks and strewn things keep 5 m away from the line of a rail, from 12 m before it
to 22 m behind it (`need` in `rails/mod.rs`), so there is room for a pop to either side.
What the mountain's file puts down by hand does not.

| Field | Meaning |
| --- | --- |
| `style` | `Tube`, `Square`, `Box`, `Wall`, `Log` or `Table`. It sets the look, the sound and the friction |
| `width`, `height` | Across the top, and of its start over the snow, m. Under 0.3 m, and on tubes and logs, the feet come closer together |
| `legs` | Pieces in order. `long` in metres, `up` degrees flatter than the snow (negative is steeper), `to` the same at the end for an arc, `turn` degrees to the left |
| `round` | Metres over which a corner is bent, 0.9 |
| `lip` | The heap: `run` 6.5 m long, `gap` 0.5 m before the rail, `kick` 5° up, `half` 1.3 m wide each side, `over` 0.05 m above the rail. Skis sink into soft snow: there it takes 0.15 to 0.3, or they run into the end of the rail |

What works: 25 to 40 m from one row to the next and 8 m between neighbours, and no
bend tighter than speed² / 5 m (24 m at 11 m/s). Give a curve 5 m of straight rail
to land on.

## Checking

```bash
cargo run --release -p firn-world --example rails
TURNS=1 cargo run --release -p firn-world --example rails
cargo test --locked -p firn-world --test all rails::
cargo run --release -p firn-app -- --capture rail-7-3 --out DIR
```

The first sends 51 robots at every rail with different speeds, offsets, angles and
keys. The second tries every way to turn, to pop and to steer onto a rail on every rail,
forward and in switch and to both sides, with thumbs up to 0.1 s apart, one line each.
Some rails have no jump before them: ride those too.
The third is a third of the first as a test. The picture shows one try from the player's
camera: rail 7, trick 3 (0 nothing, 1 tap, 2 pop, 3 pop to the side, 4 hold, 5 pop a spin
off to the side, 6 two taps, 7 spin in, 8 hold for 0.6 s, 9 pop a spin out over the end).
`SIDE=-1` is the same to the left, `SWITCH=1` comes in backward and `HOLD=0.4` holds that
long. `OVER=-0.1,0.2` pops with the stick over from 0.1 s before the flick to 0.2 s after
it, `LOAD=0.06` after so short a crouch, and `LATE=1` in the last metre. `STEER=0.2,0.1`
steers from 0.2 s before the rail until 0.1 s on it, `STEER=-0.03,0.4` from 0.03 s on it,
`FAR=0.55` with the stick that far over.
