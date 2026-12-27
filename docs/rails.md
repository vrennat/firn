# Rails, boxes and logs

A rail is a few numbers in a place's file. From them come the line the skis slide
on, the heap of snow in front of it, its dye and what is drawn. Nothing is scored.

- Physics and play: `crates/firn-sim/src/grind/`
- Placing, snow and robots: `crates/firn-world/src/rails/`
- Drawing: `crates/firn-app/src/rails.rs`, the stance in `character/slide.rs`

## Playing

| Do this | What happens |
| --- | --- |
| Ski up the heap toward the rail | In the last moments the skier is eased sideways over it. Up to about 40 cm or 10° off is made up for |
| Nothing | On a box the skis stay straight. On thin rails they go across by themselves, and straight again before the end |
| Tap left stick or A / D | One stance on to that side: a quarter turn on a wide top, half a turn on a thin one. Every further tap adds one, a tap the other way takes one back |
| Hold left stick or A / D | The skis keep turning at an even rate, all the way round and on. Let go, and they run out into the next stance. Push the other way to brake and turn back |
| Hold it from the lip, with a pop | The spin starts in the air and goes on on the rail. It is timed so that the skis come down about across a thin one |
| Hold it from before the rail, without one, or push within 0.15 s after the first touch | That may only have been steering. The skis go across, and turn on once the stick has been over past 60% for 0.45 s on the rail. It makes no difference whether they come down on the rail or slide onto it straight from the snow |
| Release Space or flick the right stick from down to up | Pop straight up, and back onto the rail if there is any left below. Load longer for a higher pop. The window runs from contact to 0.08 s after the end |
| The same with the left stick or A / D held to a side | Pop off to that side, and a spin goes on. Near the end the jump goes straight on and only the spin goes along |
| Slow down (S, Shift, left trigger) | Slow down |

A pop is the only way off before the end. (Playtest, 2026-12-26, of stepping off with the
right stick: "feels kinda janky".) The left stick picks the side of it over a short while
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

A stick that is still held at the end of the rail takes the turn on into the air. Over
the last turn before the snow behind the rail it goes up to a third slower or a quarter
quicker (`rounds`), so that the skis come down about in line, equally far round to the
left and to the right. Let go on the way, it runs out into line for the snow, onward if
there is time for that. A new push of the stick turns on from there if the snow is still
0.45 s away, as after any jump (`needs`). Let go shortly before the end, a turn runs out
into line too, but only as the skis come down on the snow (`trails`): in line on a thin
rail they would slip off it. A finished stance lines up before the end with the nearer
of forward and backward, from straight across with the way it last stood. A stick that
comes over only in the last 0.16 s (`unwind`) turns nothing: it may already steer for
the snow. After a 180 or a 540 the skier rides away in switch.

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

Start on Sidecar in Sidetrack for five boxes in a row. Third Rail links
six narrow rails, ending on the 29 m Marathon. For a transfer, try Freight.
The tests in `crates/firn-world/tests/all/sidetrack.rs` check the last
line’s two airs and the bank at the end of lane three.

## Writing one

In a park, rails stand in a `Garden` part, `at` metres down it and `side` metres to
the skier's left:

```ron
Garden((name: "Rail Garden", pitch: 5.6, length: 262, rails: [
    (at: 18, side: 0, rail: (name: "Flat rail", style: Square, width: 0.1, height: 0.4, legs: [(long: 9)])),
]))
```

On any other place they go in the list `rails:` as `(at: (x, z), turn: 0, rail: (..))`,
`turn` in degrees with 0 south and 90 east.
Trees, rocks and strewn things keep 5 m away from the line of a rail, from 12 m before it
to 22 m behind it (`need` in `rails/mod.rs`), so there is room for a pop to either side.
What a place's file puts down by hand does not.

| Field | Meaning |
| --- | --- |
| `style` | `Tube`, `Square`, `Box`, `Wall`, `Log` or `Table`. It sets the look, the sound and the friction |
| `width`, `height` | Across the top, and of its start over the snow, m. Under 0.3 m, and on tubes and logs, skis go across |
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
cargo run --release -p firn-app -- --capture rail-7-3 --mountain park --out DIR
```

The first sends 51 robots at every rail with different speeds, offsets, angles and
keys. The second tries every way to turn, to pop and to steer onto a rail on every rail,
forward and in switch and to both sides, with thumbs up to 0.1 s apart, one line each.
Both ride the park, `PLACE=firn,paperwood` rides other places and `PLACE=all` every one
that has rails. Outside the parks many rails have no jump before them: ride those too.
The third is a third of the first as a test. The picture shows one try from the player's
camera: rail 7, trick 3 (0 nothing, 1 tap, 2 pop, 3 pop to the side, 4 hold, 5 pop a spin
off to the side, 6 two taps, 7 spin in, 8 hold for 0.6 s, 9 pop a spin out over the end).
`SIDE=-1` is the same to the left, `SWITCH=1` comes in backward and `HOLD=0.4` holds that
long. `OVER=-0.1,0.2` pops with the stick over from 0.1 s before the flick to 0.2 s after
it, `LOAD=0.06` after so short a crouch, and `LATE=1` in the last metre. `STEER=0.2,0.1`
steers from 0.2 s before the rail until 0.1 s on it, `STEER=-0.03,0.4` from 0.03 s on it,
`FAR=0.55` with the stick that far over.
