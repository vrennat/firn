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
| Right stick sideways or ← / → during the approach in the air or on the rail | Twist continuously. Release to coast, push back to check the turn. Braking increases resistance. Carry the rotation off the end into the landing |
| Nothing | On a box the skis stay straight. On thin rails they go across by themselves, and straight again before the end |
| Tap left stick or A / D | On a box: skis across to that side, tap back to straighten. On a thin rail: a small jump that swaps sides |
| Hold left stick or A / D | Step off after 55% of the estimated slide time, clamped to 0.19–0.42 s |
| Release Space or flick the right stick from down to up | Pop off. Load longer for a higher pop. Steer to pick a side. The window runs from contact to 0.08 s after the end |
| Slow down (S, Shift, left trigger) | Slow down |

Help only ever acts across the way the skier goes, so a rail never adds speed:
`a_rail_never_pushes_along`. Skis against the side of a rail are stopped or pushed
off. Only a hit faster than 6 m/s (`trip`) is a fall. All numbers are in
`grind/tuning.rs` except the upper hold time in `skier/tuning.rs`.

Start on Sidecar in Switchyard for five boxes in a row. Third Rail links
six narrow rails, ending on the 29 m Marathon. For a transfer, try Freight.
The tests in `crates/firn-world/tests/all/sidetrack.rs` start at the actual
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
cargo test --locked -p firn-world --test all rails::
cargo run --release -p firn-app -- --capture rail-7-3 --mountain park --out DIR
```

The first sends 51 robots at every rail with different speeds, offsets, angles and
keys. The second is a third of them as a test. The picture shows one try from the
player's camera: rail 7, trick 3 (0 nothing, 1 turns, 2 pop, 3 pop left, 4 hold).
