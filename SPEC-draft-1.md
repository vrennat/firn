# Firn: spec draft 1 (2026-12-23)

"Firn" (old, dense snow) is a working name.

A freeride skiing game in Rust, built around snow and ski physics, with a
GameCube/PS2-era look. It is a personal tech playground: quality over deadlines,
and the snow simulation is its own reward.

## Decisions (Playtest, 2026-12-23)

| Area | Decision |
| --- | --- |
| Core loop | Big-mountain freeride. No score: pick a line and ski it. |
| Snow priorities | Deep powder, and carving on groomers and ice |
| Feel | Honest physics with balance help |
| Controls | Gamepad first: one stick plus triggers |
| Look | GameCube/PS2: smooth terrain, bloom, sparkling snow |
| Terrain | Generated then sculpted; generator informed by real mountain data |
| Conditions | Weather builds a layered snowpack that differs by slope and aspect |
| Crashes | Ragdoll that craters the snow, can lose skis, quick restart |
| Platforms | Mac first; Steam, web and mobile are of interest |
| Prototype goal | Turning feels great |

Everything below is the agent's proposal and open to change.

## Biggest risk

Good turning feel is a research and tuning problem, and no amount of rendering
or simulation detail guarantees it. So the first milestones are about the ski
model, with instruments for tuning it, and almost no graphics.

## Snow

One snow model at two resolutions:

- **Mountain grid (about 2 m cells):** a column of layers per cell. Each layer
  has thickness, density, liquid water, temperature, grain type and bond
  strength. Weather writes here.
- **Contact tiles (about 5 cm cells) around the skier:** surface height,
  compaction and displaced snow. Tracks save back as compact deltas, so they
  persist.

Skis sample layer properties, so physics does not depend on the visual mesh.
Displaced snow moves into neighbouring cells and becomes skiable ground. Spray
is particles, mostly visual.

**Weather** runs before the run, not during it: storms deposit, wind strips and
loads, sun and temperature settle, melt and refreeze. A seed and a weather
history reproduce a day exactly on the same build and platform.

## Ski and skier

- Each ski is a flexing beam of about 12 to 16 segments with sidecut, camber
  and torsional stiffness.
- Each segment computes: sinking resistance (depends on density and speed),
  edge cutting and release, gliding friction with a meltwater film, and in
  powder, lift and plow drag that grow with speed.
- The skier is a few masses with legs that extend and absorb. A balance
  controller supplies the forgiveness, with one setting for how much it helps.
- Stick: steer and shift weight. Triggers: flex and extend.
- Physics runs at a fixed rate, starting at 500 Hz.

Carving should emerge from edge angle, sidecut and flex, with no scripted
turning. Force models start from published ski and snow mechanics, which we
still need to collect and check.

## Terrain

- Study public elevation data (USGS 3DEP, swisstopo, Copernicus) for slope,
  roughness, gully and cliff-band statistics. 30 m data is too coarse for
  ski features, so prefer 1 m lidar. Check each licence before use.
- The generator produces a mountain from those statistics. A later editor
  places lines, cliffs and features by hand.

## Rendering

Chunked terrain with distance-based detail, instanced trees and rocks, distant
billboards, cascaded shadows, bloom, a sparkle term in the snow shader, fog.
Only changed chunks are rebuilt.

## Architecture

Custom engine; no Bevy, no physics library.

| Crate | Job |
| --- | --- |
| `firn-sim` | Snow, weather, skis, skier. No rendering or OS access; runs headless. |
| `firn-terrain` | Generator and elevation-data tooling |
| `firn-render` | `wgpu` renderer |
| `firn-app` | `winit` window, `gilrs` input, tuning UI and force graphs |

Dependencies: `wgpu`, `winit`, `gilrs`, `glam`, plus `egui` for tuning tools.
Pinned lockfile and `cargo-deny` in CI. Recorded inputs replay through
`firn-sim` for regression tests.

**Portability:** the simulation runs on the CPU, with no dependence on GPU
compute, and CI builds for WebAssembly from the start. Proposed budget: under
4 ms of simulation per frame on the Mac at 60 fps, to leave headroom for slower
targets. Web and phone performance stay unproven until measured. Touch controls
are a later design.

## Milestones

| | Deliverable | Passes when |
| --- | --- | --- |
| M0 | Headless sim: one ski and a mass on a plane | Sliding speeds and friction match hand calculations |
| M1 | Groomed slope, gamepad, force graphs, live tuning | Turn radius tracks edge angle as sidecut predicts; vrennat wants another run |
| M2 | Powder: sink, float, plow | Float rises with speed; powder turns feel clearly different |
| M3 | Tracks, displaced snow, spray, first GameCube-style shading | Your own tracks can be seen and felt |
| M4 | Layered snowpack and weather | Two aspects of one slope ski differently |
| M5 | First generated mountain | A top-to-bottom run worth repeating |

The first prototype is M0 to M2.

## Out of scope for now

Avalanches and sluff (the layer data leaves room for them), scoring, tricks,
multiplayer, online features.

## Open questions

1. Real skiing experience to tune against: which days, skis and conditions?
2. Camera: chase, close third-person or first-person option?
3. Skier character, art direction and sound. Snow audio carries a lot of feel.
4. Ski choice (width, length, sidecut) as a player option?
5. Minimum phone and browser targets.
