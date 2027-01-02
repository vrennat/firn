# How the game feels, in numbers

Firn has eighteen short reference rides. A scripted skier takes them the same way every time:
a straight tuck, linked carves, a hard stop, a park jump with a pop, a fall and so on. Each
ride is told in a few numbers a player would feel, such as how wide a turn is, how far a stop
takes or how long it takes to get up again.

`data/feel.ron` holds what those numbers are now and how far each may move. If a change makes
the whole game a little slower, floatier or harder, a ride leaves its range and says so:

```
linked carves: turn width 34.1 m, expected 29.2 to 33.7
```

## The commands

```sh
cargo xtask feel           # rides everything and prints the table, under a minute
cargo xtask feel --write   # makes what the game does now the expected feel
```

Run the first for any change to the physics or the controls. It is also one of the tests, so
`cargo xtask ci` runs it.

## When a number has moved

- **You did not mean to change how it skis.** The change did more than you thought. Find out
  why before it goes in.
- **You did mean to.** Run `cargo xtask feel --write` and put `data/feel.ron` into the same
  commit. The difference in that file then says what players will notice: "stopping distance"
  went from 49 to 45 m.

Do not widen a range by hand to get past it. The next `--write` would undo that anyway.

## The rides

| Ride | What it watches |
| --- | --- |
| straight tuck | How fast the game is |
| pushing off | Getting going on the flat |
| first turn | How long the skis take to answer the stick |
| linked carves, short turns | How wide and how hard the turns are |
| hard stop on a groomer, on ice | How far a stop takes |
| wedge | How well the brake alone holds the skier back |
| powder turns | Turning in deep snow |
| switch | Turning round, skiing backward and stopping there |
| hop | How strong a pop is by itself |
| park jump, spin with a grab | How high a pop goes, how fast a spin is, how hard the landing is |
| box, rail | Getting on, sliding and staying on |
| superpipe | Height over the wall, and the speed carried from wall to wall |
| bumps | How much the bumps throw the skier about |
| fall | How long a player is out of the game |

The jumps, rails, pipe, carves and tuck are on Alderhorn. The rest are on the Test Hill,
where the snow and the slope of each lane never change.

## Where the ranges come from

The skier holds the stick like a player, about a fifth of a second late and never quite the
same way. Each ride is skied eight times, up to 4% faster or slower, up to 40 cm to one side
and up to a twentieth of a second earlier or later on the stick. The number is the average of
the eight.

Its range is the larger of two things: the smallest change that somebody who knows the game
would notice, which is written beside each number in `crates/firn-world/src/feel/rides.rs`, and
twice the uncertainty of the average. A ride whose tries lie far apart gets a wider range.
`--write` skis all the tries again and works out every range anew. `spread` in the file says how
far the tries lay apart.

The rides do not show whether something looks right, and they say nothing about the camera,
the sound or the controls before the stick. For a change to those, play.
