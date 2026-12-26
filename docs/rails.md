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
| Hold it from the lip, with a pop | The spin starts in the air and goes on on the rail |
| Hold it from the lip, without one | That may only have been steering. The skis go across, and turn on once the stick has been over past 60% for 0.3 s on the rail |
| Hold right stick sideways or ← / → for 0.22 s | Step off to that side |
| Release Space or flick the right stick from down to up | Pop off. Load longer for a higher pop. Right stick or arrow clearly to a side as well: off to that side. The window runs from contact to 0.08 s after the end |
| Slow down (S, Shift, left trigger) | Slow down |

A stick that is still held at the end of the rail takes the turn on into the air, where
it counts as a spin. Let go in time, or the skis may come down across the way. Without the
stick a turn runs out into line, and a finished stance lines up before the end with the
nearer of forward and backward, from straight across with the way it last stood. A stick
that comes over less than about a third of a second before the end turns nothing: it may
already steer for the snow. After a 180 or a 540 the skier rides away in switch.

Help only ever acts across the way the skier goes, so a rail never adds speed:
`a_rail_never_pushes_along`. Skis against the side of a rail are stopped or pushed
off. Only a hit faster than 6 m/s (`trip`) is a fall. All numbers are in
`grind/tuning.rs`, what the left stick means is in `grind/turning.rs`.

Start on Sidecar in Switchyard for five boxes in a row. Third Rail links
six narrow rails, ending on the 29 m Marathon. For a transfer, try Freight.
The tests in `crates/firn-world/tests/switchyard.rs` start at the actual
drop points so each dismount sets up the approach to the next feature.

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

| Field | Meaning |
| --- | --- |
| `style` | `Tube`, `Square`, `Box`, `Wall`, `Log` or `Table`. It sets the look, the sound and the friction |
| `width`, `height` | Across the top, and of its start over the snow, m. Under 0.3 m, and on tubes and logs, skis go across |
| `legs` | Pieces in order. `long` in metres, `up` degrees flatter than the snow (negative is steeper), `to` the same at the end for an arc, `turn` degrees to the left |
| `round` | Metres over which a corner is bent, 0.9 |
| `lip` | The heap: `run` 6.5 m long, `gap` 0.5 m before the rail, `kick` 5° up, `half` 1.3 m wide each side, `over` 0.05 m above the rail |

What works: 25 to 40 m from one row to the next and 8 m between neighbours, and no
bend tighter than speed² / 5 m (24 m at 11 m/s). Give a curve 5 m of straight rail
to land on.

## Checking

```bash
cargo run --release -p firn-world --example rails
TURNS=1 cargo run --release -p firn-world --example rails
cargo test --release -p firn-world --test rails
cargo run --release -p firn-app -- --capture rail-7-3 --mountain park --out DIR
```

The first sends 51 robots at every rail with different speeds, offsets, angles and
keys. The second tries every way to turn on every rail, forward and in switch and to
both sides, one line each. The third is a third of the first as a test. The picture
shows one try from the player's camera: rail 7, trick 3 (0 nothing, 1 tap, 2 pop, 3 pop
to the side, 4 hold, 5 step off, 6 two taps, 7 spin in, 8 hold for 0.6 s). `SIDE=-1` is
the same to the left, `SWITCH=1` comes in backward and `HOLD=0.4` holds that long.
